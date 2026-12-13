//! Translates to and from Anthropic's Messages API, so callers only ever see OpenAI's format.

use chrono::Utc;
use reqwest::{Client, RequestBuilder};
use serde_json::{Map, Value, json};

use crate::error::LlmError;

pub(crate) const API_VERSION: &str = "2023-06-01";
/// Anthropic requires `max_tokens`; OpenAI callers often leave it out
const DEFAULT_MAX_TOKENS: u64 = 4096;

pub fn chat_request(
    http: &Client,
    base_url: &str,
    api_key: Option<&str>,
    model: &str,
    req: &Value,
) -> Result<RequestBuilder, LlmError> {
    let body = to_request(req, model)?;
    let builder = http
        .post(format!("{base_url}/messages"))
        .header("anthropic-version", API_VERSION)
        .json(&body);
    Ok(match api_key {
        Some(k) => builder.header("x-api-key", k),
        None => builder,
    })
}

pub fn to_request(req: &Value, model: &str) -> Result<Value, LlmError> {
    if req["n"].as_u64().is_some_and(|n| n > 1) {
        return Err(LlmError::invalid_request(
            "`n` above 1 is not supported for Anthropic models",
        ));
    }
    if req["response_format"]["type"]
        .as_str()
        .is_some_and(|t| t != "text")
    {
        return Err(LlmError::invalid_request(
            "`response_format` is not supported for Anthropic models",
        ));
    }

    let mut system = Vec::new();
    let mut messages = Vec::new();
    for m in req["messages"].as_array().into_iter().flatten() {
        match m["role"].as_str().unwrap_or_default() {
            "system" | "developer" => system.push(text_of(&m["content"])?),
            "user" => push(&mut messages, "user", content_blocks(&m["content"])?),
            "assistant" => {
                let mut blocks = content_blocks(&m["content"])?;
                for call in m["tool_calls"].as_array().into_iter().flatten() {
                    let args = call["function"]["arguments"].as_str().unwrap_or_default();
                    let input: Value = if args.trim().is_empty() {
                        json!({})
                    } else {
                        serde_json::from_str(args).map_err(|_| {
                            LlmError::invalid_request("Tool call `arguments` must be JSON")
                        })?
                    };
                    blocks.push(json!({
                        "type": "tool_use",
                        "id": call["id"],
                        "name": call["function"]["name"],
                        "input": input,
                    }));
                }
                push(&mut messages, "assistant", blocks);
            }
            // Tool results go back as the user's turn
            "tool" => push(
                &mut messages,
                "user",
                vec![json!({
                    "type": "tool_result",
                    "tool_use_id": m["tool_call_id"],
                    "content": text_of(&m["content"])?,
                })],
            ),
            other => {
                return Err(LlmError::invalid_request(format!(
                    "Unsupported message role `{other}`"
                )));
            }
        }
    }

    let mut out = Map::new();
    out.insert("model".into(), json!(model));
    out.insert("messages".into(), json!(messages));
    if !system.is_empty() {
        out.insert("system".into(), json!(system.join("\n\n")));
    }
    let max_tokens = req["max_completion_tokens"]
        .as_u64()
        .or(req["max_tokens"].as_u64())
        .unwrap_or(DEFAULT_MAX_TOKENS);
    out.insert("max_tokens".into(), json!(max_tokens));
    for k in ["temperature", "top_p", "stream"] {
        if !req[k].is_null() {
            out.insert(k.into(), req[k].clone());
        }
    }
    match &req["stop"] {
        Value::String(s) => {
            out.insert("stop_sequences".into(), json!([s]));
        }
        Value::Array(a) => {
            out.insert("stop_sequences".into(), json!(a));
        }
        _ => {}
    }
    if let Some(user) = req["user"].as_str() {
        out.insert("metadata".into(), json!({ "user_id": user }));
    }
    let tools = tools(&req["tools"])?;
    if !tools.is_empty() {
        out.insert("tools".into(), json!(tools));
        let choice = match &req["tool_choice"] {
            Value::String(s) if s == "required" => Some(json!({ "type": "any" })),
            Value::String(s) if s == "none" => Some(json!({ "type": "none" })),
            Value::String(s) if s == "auto" => Some(json!({ "type": "auto" })),
            Value::Object(o) => o
                .get("function")
                .and_then(|f| f["name"].as_str())
                .map(|name| json!({ "type": "tool", "name": name })),
            _ => None,
        };
        if let Some(choice) = choice {
            out.insert("tool_choice".into(), choice);
        }
    }
    Ok(Value::Object(out))
}

pub fn from_response(model: &str, body: &Value) -> Value {
    let mut text = String::new();
    let mut tool_calls = Vec::new();
    for block in body["content"].as_array().into_iter().flatten() {
        match block["type"].as_str() {
            Some("text") => text.push_str(block["text"].as_str().unwrap_or_default()),
            Some("tool_use") => tool_calls.push(json!({
                "id": block["id"],
                "type": "function",
                "function": { "name": block["name"], "arguments": block["input"].to_string() },
            })),
            _ => {} // thinking and other block types have no OpenAI equivalent
        }
    }
    let content = if text.is_empty() && !tool_calls.is_empty() {
        Value::Null
    } else {
        json!(text)
    };
    let mut message = json!({ "role": "assistant", "content": content });
    if !tool_calls.is_empty() {
        message["tool_calls"] = json!(tool_calls);
    }
    let u = &body["usage"];
    json!({
        "id": body["id"],
        "object": "chat.completion",
        "created": Utc::now().timestamp(),
        "model": model,
        "choices": [{
            "index": 0,
            "message": message,
            "finish_reason": finish_reason(&body["stop_reason"]),
        }],
        "usage": usage(input_tokens(u), u["output_tokens"].as_u64().unwrap_or(0)),
    })
}

pub struct StreamConverter {
    id: String,
    model: String,
    created: i64,
    include_usage: bool,
    /// Anthropic's block index of each tool call, in order; the position is OpenAI's tool index
    tool_blocks: Vec<u64>,
    prompt_tokens: u64,
    completion_tokens: u64,
}

impl StreamConverter {
    pub fn new(model: &str, include_usage: bool) -> Self {
        Self {
            id: String::new(),
            model: model.to_string(),
            created: Utc::now().timestamp(),
            include_usage,
            tool_blocks: Vec::new(),
            prompt_tokens: 0,
            completion_tokens: 0,
        }
    }

    /// Prompt and completion tokens seen so far (final totals once the stream ends),
    /// for spend tracking even when the client didn't ask for usage in the output.
    pub fn usage_tokens(&self) -> (u64, u64) {
        (self.prompt_tokens, self.completion_tokens)
    }

    pub fn convert(&mut self, data: &str) -> Vec<Value> {
        let Ok(ev) = serde_json::from_str::<Value>(data) else {
            tracing::warn!("skipping an Anthropic stream event that isn't JSON");
            return vec![];
        };
        match ev["type"].as_str().unwrap_or_default() {
            "message_start" => {
                let m = &ev["message"];
                self.id = m["id"].as_str().unwrap_or_default().to_string();
                self.prompt_tokens = input_tokens(&m["usage"]);
                self.completion_tokens = m["usage"]["output_tokens"].as_u64().unwrap_or(0);
                vec![self.chunk(json!({ "role": "assistant", "content": "" }), Value::Null)]
            }
            "content_block_start" if ev["content_block"]["type"] == "tool_use" => {
                let index = self.tool_blocks.len();
                self.tool_blocks
                    .push(ev["index"].as_u64().unwrap_or_default());
                let b = &ev["content_block"];
                vec![self.chunk(
                    json!({ "tool_calls": [{
                        "index": index,
                        "id": b["id"],
                        "type": "function",
                        "function": { "name": b["name"], "arguments": "" },
                    }] }),
                    Value::Null,
                )]
            }
            "content_block_delta" => {
                let d = &ev["delta"];
                match d["type"].as_str() {
                    Some("text_delta") => {
                        vec![self.chunk(json!({ "content": d["text"] }), Value::Null)]
                    }
                    Some("input_json_delta") => {
                        let block = ev["index"].as_u64().unwrap_or_default();
                        let Some(index) = self.tool_blocks.iter().position(|&b| b == block) else {
                            return vec![];
                        };
                        vec![self.chunk(
                            json!({ "tool_calls": [{
                                "index": index,
                                "function": { "arguments": d["partial_json"] },
                            }] }),
                            Value::Null,
                        )]
                    }
                    _ => vec![],
                }
            }
            "message_delta" => {
                // These counts are running totals
                let u = &ev["usage"];
                if let Some(n) = u["output_tokens"].as_u64() {
                    self.completion_tokens = n;
                }
                if input_tokens(u) > 0 {
                    self.prompt_tokens = input_tokens(u);
                }
                vec![self.chunk(json!({}), finish_reason(&ev["delta"]["stop_reason"]))]
            }
            "message_stop" if self.include_usage => {
                let mut last = self.chunk(json!({}), Value::Null);
                last["choices"] = json!([]);
                last["usage"] = usage(self.prompt_tokens, self.completion_tokens);
                vec![last]
            }
            "error" => vec![json!({ "error": {
                "message": ev["error"]["message"],
                "type": ev["error"]["type"],
            } })],
            _ => vec![],
        }
    }

    fn chunk(&self, delta: Value, finish_reason: Value) -> Value {
        json!({
            "id": self.id,
            "object": "chat.completion.chunk",
            "created": self.created,
            "model": self.model,
            "choices": [{ "index": 0, "delta": delta, "finish_reason": finish_reason }],
        })
    }
}

/// Appends to the last message when it has the same role: Anthropic wants turns to alternate
fn push(messages: &mut Vec<Value>, role: &str, blocks: Vec<Value>) {
    if blocks.is_empty() {
        return;
    }
    if let Some(last) = messages.last_mut()
        && last["role"] == role
        && let Some(content) = last["content"].as_array_mut()
    {
        content.extend(blocks);
        return;
    }
    messages.push(json!({ "role": role, "content": blocks }));
}

fn content_blocks(content: &Value) -> Result<Vec<Value>, LlmError> {
    match content {
        Value::Null => Ok(vec![]),
        Value::String(s) if s.is_empty() => Ok(vec![]),
        Value::String(s) => Ok(vec![json!({ "type": "text", "text": s })]),
        Value::Array(parts) => {
            let mut blocks = Vec::new();
            for part in parts {
                match part["type"].as_str() {
                    Some("text") => {
                        let text = part["text"].as_str().unwrap_or_default();
                        if !text.is_empty() {
                            blocks.push(json!({ "type": "text", "text": text }));
                        }
                    }
                    Some("image_url") => blocks.push(image_block(
                        part["image_url"]["url"].as_str().unwrap_or_default(),
                    )?),
                    other => {
                        return Err(LlmError::invalid_request(format!(
                            "Content part `{}` is not supported for Anthropic models",
                            other.unwrap_or("?")
                        )));
                    }
                }
            }
            Ok(blocks)
        }
        _ => Err(LlmError::invalid_request(
            "Message `content` must be a string or an array of parts",
        )),
    }
}

/// System and tool messages: Anthropic takes text only
fn text_of(content: &Value) -> Result<String, LlmError> {
    content_blocks(content)?
        .iter()
        .map(|b| {
            b["text"].as_str().map(str::to_string).ok_or_else(|| {
                LlmError::invalid_request("System and tool messages may only contain text")
            })
        })
        .collect::<Result<Vec<_>, _>>()
        .map(|texts| texts.join("\n"))
}

fn image_block(url: &str) -> Result<Value, LlmError> {
    let Some(rest) = url.strip_prefix("data:") else {
        return Ok(json!({ "type": "image", "source": { "type": "url", "url": url } }));
    };
    // data:image/png;base64,AAAA…
    let (meta, data) = rest
        .split_once(',')
        .and_then(|(meta, data)| Some((meta.strip_suffix(";base64")?, data)))
        .ok_or_else(|| LlmError::invalid_request("Image data URLs must be base64"))?;
    Ok(json!({
        "type": "image",
        "source": { "type": "base64", "media_type": meta, "data": data },
    }))
}

fn tools(tools: &Value) -> Result<Vec<Value>, LlmError> {
    tools
        .as_array()
        .into_iter()
        .flatten()
        .map(|t| {
            if t["type"] != "function" {
                return Err(LlmError::invalid_request(
                    "Only `function` tools are supported for Anthropic models",
                ));
            }
            let f = &t["function"];
            let schema = if f["parameters"].is_null() {
                json!({ "type": "object", "properties": {} })
            } else {
                f["parameters"].clone()
            };
            let mut tool = json!({ "name": f["name"], "input_schema": schema });
            if let Some(d) = f["description"].as_str() {
                tool["description"] = json!(d);
            }
            Ok(tool)
        })
        .collect()
}

fn finish_reason(stop_reason: &Value) -> Value {
    match stop_reason.as_str() {
        None => Value::Null,
        Some("max_tokens") => json!("length"),
        Some("tool_use") => json!("tool_calls"),
        Some("refusal") => json!("content_filter"),
        Some(_) => json!("stop"), // end_turn, stop_sequence, pause_turn
    }
}

/// Anthropic counts cached input separately; OpenAI's `prompt_tokens` includes it
fn input_tokens(u: &Value) -> u64 {
    [
        "input_tokens",
        "cache_creation_input_tokens",
        "cache_read_input_tokens",
    ]
    .iter()
    .map(|k| u[k].as_u64().unwrap_or(0))
    .sum()
}

fn usage(prompt: u64, completion: u64) -> Value {
    json!({
        "prompt_tokens": prompt,
        "completion_tokens": completion,
        "total_tokens": prompt + completion,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_translation() {
        let req = json!({
            "model": "anthropic/claude",
            "messages": [
                { "role": "system", "content": "Be brief." },
                { "role": "developer", "content": [{ "type": "text", "text": "Use metric." }] },
                { "role": "user", "content": [
                    { "type": "text", "text": "What's this?" },
                    { "type": "image_url", "image_url": { "url": "data:image/png;base64,AAAA" } },
                    { "type": "image_url", "image_url": { "url": "https://x.test/a.png" } },
                ] },
                { "role": "assistant", "content": null, "tool_calls": [
                    { "id": "call_1", "type": "function", "function": { "name": "weather", "arguments": "{\"city\":\"Hyd\"}" } },
                    { "id": "call_2", "type": "function", "function": { "name": "time", "arguments": "" } },
                ] },
                { "role": "tool", "tool_call_id": "call_1", "content": "31C" },
                { "role": "tool", "tool_call_id": "call_2", "content": "noon" },
            ],
            "max_completion_tokens": 100,
            "max_tokens": 5,
            "temperature": 0.2,
            "stop": "END",
            "stream": true,
            "tools": [{ "type": "function", "function": { "name": "weather", "description": "Weather", "parameters": { "type": "object" } } }],
            "tool_choice": "required",
        });
        let out = to_request(&req, "claude-x").unwrap();
        assert_eq!(out["model"], "claude-x");
        assert_eq!(out["system"], "Be brief.\n\nUse metric.");
        assert_eq!(out["max_tokens"], 100);
        assert_eq!(out["temperature"], 0.2);
        assert_eq!(out["stream"], true);
        assert_eq!(out["stop_sequences"], json!(["END"]));
        assert_eq!(out["tool_choice"], json!({ "type": "any" }));
        assert_eq!(
            out["tools"],
            json!([{ "name": "weather", "description": "Weather", "input_schema": { "type": "object" } }])
        );

        let msgs = out["messages"].as_array().unwrap();
        assert_eq!(msgs.len(), 3, "both tool results merge into one user turn");
        assert_eq!(
            msgs[0]["content"][1]["source"],
            json!({ "type": "base64", "media_type": "image/png", "data": "AAAA" })
        );
        assert_eq!(msgs[0]["content"][2]["source"]["type"], "url");
        assert_eq!(msgs[1]["content"][0]["input"], json!({ "city": "Hyd" }));
        assert_eq!(msgs[1]["content"][1]["input"], json!({}));
        assert_eq!(msgs[2]["role"], "user");
        assert_eq!(msgs[2]["content"][1]["tool_use_id"], "call_2");
    }

    #[test]
    fn request_defaults_and_rejections() {
        let out = to_request(
            &json!({ "messages": [{ "role": "user", "content": "hi" }] }),
            "m",
        )
        .unwrap();
        assert_eq!(out["max_tokens"], DEFAULT_MAX_TOKENS);
        assert!(out.get("system").is_none() && out.get("tools").is_none());

        let bad = |extra: Value| {
            let mut req = json!({ "messages": [{ "role": "user", "content": "hi" }] });
            req.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            to_request(&req, "m").unwrap_err().status
        };
        assert_eq!(bad(json!({ "n": 2 })), 400);
        assert_eq!(
            bad(json!({ "response_format": { "type": "json_object" } })),
            400
        );
        assert_eq!(
            bad(json!({ "messages": [{ "role": "function", "content": "x" }] })),
            400
        );
    }

    #[test]
    fn response_translation() {
        let body = json!({
            "id": "msg_1",
            "content": [
                { "type": "thinking", "thinking": "hmm" },
                { "type": "text", "text": "Checking." },
                { "type": "tool_use", "id": "toolu_1", "name": "weather", "input": { "city": "Hyd" } },
            ],
            "stop_reason": "tool_use",
            "usage": { "input_tokens": 10, "cache_read_input_tokens": 90, "output_tokens": 5 },
        });
        let out = from_response("anthropic/claude", &body);
        assert_eq!(out["object"], "chat.completion");
        assert_eq!(out["model"], "anthropic/claude");
        let choice = &out["choices"][0];
        assert_eq!(choice["finish_reason"], "tool_calls");
        assert_eq!(choice["message"]["content"], "Checking.");
        assert_eq!(
            choice["message"]["tool_calls"][0]["function"]["arguments"],
            "{\"city\":\"Hyd\"}"
        );
        assert_eq!(
            out["usage"],
            json!({ "prompt_tokens": 100, "completion_tokens": 5, "total_tokens": 105 })
        );

        let only_tool = json!({ "content": [{ "type": "tool_use", "id": "t", "name": "f", "input": {} }], "stop_reason": "tool_use" });
        assert!(from_response("m", &only_tool)["choices"][0]["message"]["content"].is_null());
    }

    #[test]
    fn stream_translation() {
        let mut c = StreamConverter::new("anthropic/claude", true);
        let events = [
            json!({ "type": "message_start", "message": { "id": "msg_1", "usage": { "input_tokens": 12, "output_tokens": 1 } } }),
            json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }),
            json!({ "type": "ping" }),
            json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": "Hi" } }),
            json!({ "type": "content_block_stop", "index": 0 }),
            json!({ "type": "content_block_start", "index": 1, "content_block": { "type": "tool_use", "id": "toolu_1", "name": "weather", "input": {} } }),
            json!({ "type": "content_block_delta", "index": 1, "delta": { "type": "input_json_delta", "partial_json": "{\"city\":" } }),
            json!({ "type": "message_delta", "delta": { "stop_reason": "tool_use" }, "usage": { "output_tokens": 7 } }),
            json!({ "type": "message_stop" }),
        ];
        let chunks: Vec<Value> = events
            .iter()
            .flat_map(|e| c.convert(&e.to_string()))
            .collect();

        assert_eq!(chunks.len(), 6);
        assert!(
            chunks
                .iter()
                .all(|ch| ch["id"] == "msg_1" && ch["model"] == "anthropic/claude")
        );
        assert_eq!(chunks[0]["choices"][0]["delta"]["role"], "assistant");
        assert_eq!(chunks[1]["choices"][0]["delta"]["content"], "Hi");
        let tool = &chunks[2]["choices"][0]["delta"]["tool_calls"][0];
        assert_eq!(
            (tool["index"].as_u64(), &tool["id"]),
            (Some(0), &json!("toolu_1"))
        );
        assert_eq!(
            chunks[3]["choices"][0]["delta"]["tool_calls"][0]["function"]["arguments"],
            "{\"city\":"
        );
        assert_eq!(chunks[4]["choices"][0]["finish_reason"], "tool_calls");
        assert_eq!(chunks[5]["choices"], json!([]));
        assert_eq!(
            chunks[5]["usage"],
            json!({ "prompt_tokens": 12, "completion_tokens": 7, "total_tokens": 19 })
        );

        assert!(c.convert("not json").is_empty());
        let err = c.convert(
            r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#,
        );
        assert_eq!(err[0]["error"]["message"], "Overloaded");
    }
}
