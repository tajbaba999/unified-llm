//! LLM provider types shared by the admin API and the gateway.


use serde::{
    Deserialize, Serialize
};
use utoipa::ToSchema;

//How the gateway talks with Provider
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema, sqlx::Type)]
#[sqlx(type_name = "provider_kind")]
pub enum ProviderKind{
    /// OpenAI's API, also offered by Gemini, Bedrock, Groq, OpenRouter, Ollama, vLLM…
    #[sqlx(rename = "openai_compatible")]
    #[serde(rename = "openai_compatible")]
    OpenAiCompatible,
    /// Anthropic's Messages API (the gateway translates to and from OpenAI's format)
    #[sqlx(rename = "anthropic")]
    #[serde(rename = "anthropic")]
    Anthropic,
}
