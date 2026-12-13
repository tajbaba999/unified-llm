use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema, sqlx::Type)]
#[sqlx(type_name = "provider_kind")]
pub enum ProviderKind {
    /// OpenAI's API, also offered by Azure OpenAI, Gemini, Groq, OpenRouter, Ollama, vLLM…
    #[sqlx(rename = "openai_compatible")]
    #[serde(rename = "openai_compatible")]
    OpenAiCompatible,
    /// Anthropic's Messages API (the gateway translates to and from OpenAI's format)
    #[sqlx(rename = "anthropic")]
    #[serde(rename = "anthropic")]
    Anthropic,
    /// Amazon Bedrock with a Bedrock API key: Claude through its own API, other models
    /// through Bedrock's OpenAI-compatible one
    #[sqlx(rename = "bedrock")]
    #[serde(rename = "bedrock")]
    Bedrock,
    /// Google Vertex AI with a service-account key (JSON): Claude through its own API, Gemini
    /// and others through Vertex's OpenAI-compatible one
    #[sqlx(rename = "vertex")]
    #[serde(rename = "vertex")]
    Vertex,
}
