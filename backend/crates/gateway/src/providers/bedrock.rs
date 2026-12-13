//! Claude on Bedrock streams in AWS's binary event-stream format instead of SSE. Each message
//! holds one of Anthropic's stream events, base64-encoded in `{"bytes": …}`.

use base64::{Engine, engine::general_purpose::STANDARD};
use bytes::Bytes;
use futures_util::{Stream, StreamExt, stream};
use serde_json::{Value, json};

/// The Anthropic events (JSON text) in a Bedrock stream, as `sse::events` gives them for SSE.
/// Stops after an error.
pub fn events<S, E>(bytes: S) -> impl Stream<Item = Result<String, E>>
where
    S: Stream<Item = Result<Bytes, E>> + Unpin,
{
    stream::unfold(
        (bytes, Vec::new(), false),
        |(mut bytes, mut buf, mut done)| async move {
            loop {
                match next_payload(&mut buf) {
                    Some(Ok(payload)) => return Some((Ok(event(&payload)), (bytes, buf, done))),
                    Some(Err(())) => {
                        buf.clear();
                        done = true;
                        let e = error_event("Bedrock sent a malformed stream");
                        return Some((Ok(e), (bytes, buf, done)));
                    }
                    None if done => return None,
                    None => {}
                }
                match bytes.next().await {
                    Some(Ok(chunk)) => buf.extend_from_slice(&chunk),
                    Some(Err(e)) => return Some((Err(e), (bytes, buf, true))),
                    None => done = true,
                }
            }
        },
    )
}

/// The same stream as SSE, for callers of Anthropic's own API (`/v1/messages`)
pub fn to_sse<S, E>(bytes: S) -> impl Stream<Item = Result<Bytes, E>>
where
    S: Stream<Item = Result<Bytes, E>> + Unpin,
{
    events(bytes).map(|ev| {
        ev.map(|data| {
            let kind = serde_json::from_str::<Value>(&data)
                .ok()
                .and_then(|v| v["type"].as_str().map(str::to_string))
                .unwrap_or_default();
            Bytes::from(format!("event: {kind}\ndata: {data}\n\n"))
        })
    })
}

/// A model ID as one URL path segment (`us.anthropic.claude-…-v1:0`, or an ARN with slashes)
pub fn path_segment(id: &str) -> String {
    id.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The next whole message's payload, if it's all in. A message is: total length, headers
/// length (u32 big-endian each), a CRC, the headers, the payload, a CRC.
/// ponytail: CRCs aren't checked (TLS already protects the bytes), nor headers read.
fn next_payload(buf: &mut Vec<u8>) -> Option<Result<Vec<u8>, ()>> {
    if buf.len() < 12 {
        return None;
    }
    let u32_at = |i: usize| u32::from_be_bytes([buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]);
    let (total, headers) = (u32_at(0) as usize, u32_at(4) as usize);
    if total < 16 + headers {
        return Some(Err(()));
    }
    if buf.len() < total {
        return None;
    }
    let payload = buf[12 + headers..total - 4].to_vec();
    buf.drain(..total);
    Some(Ok(payload))
}

/// A chunk's Anthropic event; anything else is an exception (throttling, validation…)
fn event(payload: &[u8]) -> String {
    let v: Value = serde_json::from_slice(payload).unwrap_or_default();
    if let Some(b64) = v["bytes"].as_str()
        && let Ok(raw) = STANDARD.decode(b64)
        && let Ok(text) = String::from_utf8(raw)
    {
        return text;
    }
    error_event(v["message"].as_str().unwrap_or("Bedrock stream error"))
}

fn error_event(message: &str) -> String {
    json!({ "type": "error", "error": { "type": "api_error", "message": message } }).to_string()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// One event-stream message (zeroed CRCs, one header)
    pub(crate) fn frame(payload: &Value) -> Vec<u8> {
        let headers = b"\x0b:event-type\x07\x00\x05chunk";
        let payload = payload.to_string();
        let total = 12 + headers.len() + payload.len() + 4;
        let mut out = vec![];
        out.extend((total as u32).to_be_bytes());
        out.extend((headers.len() as u32).to_be_bytes());
        out.extend([0; 4]);
        out.extend(headers);
        out.extend(payload.as_bytes());
        out.extend([0; 4]);
        out
    }

    pub(crate) fn chunk(event: &Value) -> Value {
        json!({ "bytes": STANDARD.encode(event.to_string()), "p": "abc" })
    }

    async fn decode(parts: Vec<Vec<u8>>) -> Vec<String> {
        let parts: Vec<Result<Bytes, ()>> = parts.into_iter().map(|p| Ok(Bytes::from(p))).collect();
        events(stream::iter(parts))
            .map(Result::unwrap)
            .collect()
            .await
    }

    #[tokio::test]
    async fn decodes_anthropic_events_across_any_split() {
        let start =
            json!({ "type": "message_start", "message": { "usage": { "input_tokens": 3 } } });
        let stop = json!({ "type": "message_stop" });
        let raw = [frame(&chunk(&start)), frame(&chunk(&stop))].concat();
        let want = vec![start.to_string(), stop.to_string()];
        assert_eq!(decode(vec![raw.clone()]).await, want);
        for cut in 1..raw.len() {
            let (a, b) = raw.split_at(cut);
            assert_eq!(
                decode(vec![a.to_vec(), b.to_vec()]).await,
                want,
                "cut at {cut}"
            );
        }
    }

    #[tokio::test]
    async fn exceptions_and_garbage_become_error_events() {
        let got = decode(vec![frame(&json!({ "message": "Too many requests" }))]).await;
        let err: Value = serde_json::from_str(&got[0]).unwrap();
        assert_eq!(
            (err["type"].as_str(), err["error"]["message"].as_str()),
            (Some("error"), Some("Too many requests"))
        );

        let got = decode(vec![vec![0, 0, 0, 1, 0, 0, 0, 9, 0, 0, 0, 0]]).await;
        assert_eq!(got.len(), 1, "one error, then the stream stops");
        assert!(got[0].contains("malformed"));
    }

    #[tokio::test]
    async fn re_emits_sse_with_event_names() {
        let stop = json!({ "type": "message_stop" });
        let parts: Vec<Result<Bytes, ()>> = vec![Ok(Bytes::from(frame(&chunk(&stop))))];
        let out: Vec<Bytes> = to_sse(stream::iter(parts))
            .map(Result::unwrap)
            .collect()
            .await;
        assert_eq!(
            out.concat(),
            format!("event: message_stop\ndata: {stop}\n\n").as_bytes()
        );
    }

    #[test]
    fn model_ids_fit_in_a_path() {
        assert_eq!(
            path_segment("us.anthropic.claude-x-v1:0"),
            "us.anthropic.claude-x-v1%3A0"
        );
        assert_eq!(
            path_segment("arn:aws:bedrock:us-east-1:1:x/y"),
            "arn%3Aaws%3Abedrock%3Aus-east-1%3A1%3Ax%2Fy"
        );
    }
}
