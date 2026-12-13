//! Splits a Server-Sent Events byte stream into events. Chunks can end mid-line or
//! mid-character, so bytes are buffered until a whole line is in.

use std::collections::VecDeque;

use bytes::Bytes;
use futures_util::{Stream, StreamExt, stream};

/// Each item is one event's `data` (multi-line data joined with `\n`). Stops after an error.
pub fn events<S, E>(bytes: S) -> impl Stream<Item = Result<String, E>>
where
    S: Stream<Item = Result<Bytes, E>> + Unpin,
{
    stream::unfold(
        (bytes, Parser::default(), false),
        |(mut bytes, mut parser, mut done)| async move {
            loop {
                if let Some(data) = parser.ready.pop_front() {
                    return Some((Ok(data), (bytes, parser, done)));
                }
                if done {
                    return None;
                }
                match bytes.next().await {
                    Some(Ok(chunk)) => parser.feed(&chunk),
                    Some(Err(e)) => return Some((Err(e), (bytes, parser, true))),
                    None => {
                        parser.finish();
                        done = true;
                    }
                }
            }
        },
    )
}

/// Passes `bytes` through untouched, calling `on_event` with each event's `data` on the way.
/// ponytail: a last event with no closing blank line isn't seen; providers always send one.
pub fn tap<S, E>(bytes: S, mut on_event: impl FnMut(&str)) -> impl Stream<Item = Result<Bytes, E>>
where
    S: Stream<Item = Result<Bytes, E>>,
{
    let mut parser = Parser::default();
    bytes.map(move |chunk| {
        if let Ok(c) = &chunk {
            parser.feed(c);
            parser.ready.drain(..).for_each(|data| on_event(&data));
        }
        chunk
    })
}

#[derive(Default)]
struct Parser {
    buf: Vec<u8>,
    data: Vec<String>,
    ready: VecDeque<String>,
}

impl Parser {
    fn feed(&mut self, chunk: &[u8]) {
        self.buf.extend_from_slice(chunk);
        while let Some(i) = self.buf.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.buf.drain(..=i).collect();
            self.line(&String::from_utf8_lossy(&line));
        }
    }

    fn line(&mut self, line: &str) {
        let line = line.trim_end_matches(['\n', '\r']);
        if line.is_empty() {
            // A blank line ends the event
            if !self.data.is_empty() {
                self.ready.push_back(self.data.join("\n"));
                self.data.clear();
            }
        } else if let Some(value) = line.strip_prefix("data:") {
            self.data
                .push(value.strip_prefix(' ').unwrap_or(value).to_string());
        }
        // Other fields aren't needed: the JSON in `data` carries the event type
    }

    /// The stream ended: keep a last event that had no closing blank line
    fn finish(&mut self) {
        let rest = std::mem::take(&mut self.buf);
        self.line(&String::from_utf8_lossy(&rest));
        self.line("");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn collect(chunks: &[&[u8]]) -> Vec<String> {
        let chunks: Vec<Result<Bytes, ()>> = chunks
            .iter()
            .map(|c| Ok(Bytes::copy_from_slice(c)))
            .collect();
        events(stream::iter(chunks))
            .map(Result::unwrap)
            .collect()
            .await
    }

    #[tokio::test]
    async fn splits_events_across_any_chunk_boundary() {
        let raw = "event: a\ndata: {\"x\":1}\n\n: ping\r\ndata: line1\r\ndata: line2\r\n\r\ndata: héllo\n\n";
        let want = vec!["{\"x\":1}", "line1\nline2", "héllo"];
        // Whole, and cut at every byte (including inside the 2-byte `é`)
        assert_eq!(collect(&[raw.as_bytes()]).await, want);
        for cut in 1..raw.len() {
            let (a, b) = raw.as_bytes().split_at(cut);
            assert_eq!(collect(&[a, b]).await, want, "cut at {cut}");
        }
    }

    #[tokio::test]
    async fn tap_passes_bytes_through_and_sees_events() {
        let chunks: Vec<Result<Bytes, ()>> =
            ["event: a\ndata: {\"n\"", ":1}\n\nevent: b\ndata: 2\n\n"]
                .iter()
                .map(|c| Ok(Bytes::from_static(c.as_bytes())))
                .collect();
        let mut seen = vec![];
        let out: Vec<Bytes> = tap(stream::iter(chunks), |d| seen.push(d.to_string()))
            .map(Result::unwrap)
            .collect()
            .await;
        assert_eq!(
            out.concat(),
            b"event: a\ndata: {\"n\":1}\n\nevent: b\ndata: 2\n\n"
        );
        assert_eq!(seen, ["{\"n\":1}", "2"]);
    }

    #[tokio::test]
    async fn keeps_a_last_event_without_blank_line() {
        assert_eq!(collect(&[b"data: [DONE]"]).await, vec!["[DONE]"]);
    }

    #[tokio::test]
    async fn stops_after_an_error() {
        let chunks = vec![
            Ok(Bytes::from_static(b"data: 1\n\n")),
            Err("boom"),
            Ok(Bytes::from_static(b"data: 2\n\n")),
        ];
        let got: Vec<_> = events(stream::iter(chunks)).collect().await;
        assert_eq!(got, vec![Ok("1".to_string()), Err("boom")]);
    }
}
