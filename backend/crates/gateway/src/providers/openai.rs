//! OpenAI-compatible providers: requests already are in our format, so only the model
//! name changes (`openai/gpt-4o-mini` → `gpt-4o-mini`).

use reqwest::{Client, RequestBuilder};
use serde_json::{Value, json};

pub fn chat_request(
    http: &Client,
    base_url: &str,
    api_key: Option<&str>,
    model: &str,
    req: &Value,
) -> RequestBuilder {
    let mut body = req.clone();
    body["model"] = json!(model);
    let builder = http
        .post(format!("{base_url}/chat/completions"))
        .json(&body);
    // Local servers usually take no key
    match api_key {
        Some(k) => builder.bearer_auth(k),
        None => builder,
    }
}

pub fn embeddings_request(
    http: &Client,
    base_url: &str,
    api_key: Option<&str>,
    model: &str,
    req: &Value,
) -> RequestBuilder {
    let mut body = req.clone();
    body["model"] = json!(model);
    let builder = http.post(format!("{base_url}/embeddings")).json(&body);
    match api_key {
        Some(k) => builder.bearer_auth(k),
        None => builder,
    }
}
