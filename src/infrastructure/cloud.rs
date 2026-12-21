pub mod compatible;

use super::{credentials, editor::EditRequest};
use crate::application::{ApiBase, CloudError, CloudProvider, KeyAccount::Provider};
use serde::{Deserialize, Serialize};
use std::{cmp::Reverse, time::Duration};
use ureq::{Agent, RequestBuilder, http::HeaderValue};

impl From<ureq::Error> for CloudError {
    fn from(error: ureq::Error) -> Self {
        match error {
            ureq::Error::StatusCode(401 | 403) => Self::Access,
            ureq::Error::StatusCode(429) => Self::Limit,
            ureq::Error::Timeout(_) => Self::Timeout,
            _ => Self::Unavailable,
        }
    }
}

pub(super) fn models(
    provider: CloudProvider,
    key: Option<String>,
) -> Result<Option<Vec<String>>, CloudError> {
    let key = match key {
        Some(key) => key,
        None => match credentials::lookup(&Provider(provider), None)? {
            Some(key) => key,
            None => return Ok(None),
        },
    };
    provider_client(provider, &key)?.models().map(Some)
}

pub(super) fn revise(
    provider: CloudProvider,
    model: &str,
    edit: &EditRequest<'_>,
) -> Result<String, CloudError> {
    let key =
        credentials::lookup(&Provider(provider), Some(edit.deadline))?.ok_or(CloudError::Access)?;
    provider_client(provider, &key)?.edit(model, edit)
}

fn edited_text(result: Option<String>) -> Result<String, CloudError> {
    result
        .as_deref()
        .map(str::trim)
        .map(str::to_owned)
        .ok_or(CloudError::Unavailable)
}

struct Client {
    agent: Agent,
    auth: Auth,
}

pub(super) enum Auth {
    Bearer(HeaderValue),
    Anthropic(HeaderValue),
    Anonymous,
}

impl Auth {
    pub(super) fn bearer(key: &str) -> Result<Self, CloudError> {
        let mut header =
            HeaderValue::from_str(&format!("Bearer {key}")).map_err(|_| CloudError::Access)?;
        header.set_sensitive(true);
        Ok(Self::Bearer(header))
    }
}

trait ProviderClient {
    fn models(&self) -> Result<Vec<String>, CloudError>;
    fn edit(&self, model: &str, edit: &EditRequest<'_>) -> Result<String, CloudError>;
}

fn provider_client(
    provider: CloudProvider,
    key: &str,
) -> Result<Box<dyn ProviderClient>, CloudError> {
    if key.is_empty() || key.bytes().any(|b| !b.is_ascii_graphic()) {
        return Err(CloudError::Access);
    }
    match provider {
        CloudProvider::OpenAI => Ok(Box::new(OpenAi::new(key)?)),
        CloudProvider::Anthropic => Ok(Box::new(Claude::new(key)?)),
    }
}

struct OpenAi(Client);

impl OpenAi {
    fn new(key: &str) -> Result<Self, CloudError> {
        if key.starts_with("sk-ant-") {
            return Err(CloudError::Access);
        }
        Ok(Self(Client::with_auth(Auth::bearer(key)?, None)))
    }

    fn supports_editing(id: &str) -> bool {
        let gpt = id.starts_with("gpt-") || id.starts_with("chatgpt-");
        let reasoning = id
            .strip_prefix('o')
            .is_some_and(|s| s.starts_with(|c: char| c.is_ascii_digit()));
        (gpt || reasoning)
            && ![
                "audio",
                "image",
                "transcribe",
                "realtime",
                "tts",
                "instruct",
                "search",
                "deep-research",
                "codex",
                "computer-use",
            ]
            .iter()
            .any(|kind| id.contains(kind))
    }
}

impl ProviderClient for OpenAi {
    fn models(&self) -> Result<Vec<String>, CloudError> {
        let mut models = self
            .0
            .models("https://api.openai.com/v1/models", Self::supports_editing)?;
        models.sort_by_key(|m| Reverse(m.created));
        Ok(models.into_iter().map(|m| m.id).collect())
    }

    fn edit(&self, model: &str, edit: &EditRequest<'_>) -> Result<String, CloudError> {
        let request = ResponsesRequest {
            model,
            instructions: edit.instructions,
            input: edit.text,
            store: false,
        };
        let reply: Response = self.0.post(
            "https://api.openai.com/v1/responses",
            &request,
            edit.remaining(),
        )?;
        edited_text(reply.text())
    }
}

struct Claude(Client);

impl Claude {
    fn new(key: &str) -> Result<Self, CloudError> {
        if key.starts_with("sk-proj-") {
            return Err(CloudError::Access);
        }
        let mut header = HeaderValue::from_str(key).map_err(|_| CloudError::Access)?;
        header.set_sensitive(true);
        Ok(Self(Client::with_auth(Auth::Anthropic(header), None)))
    }
}

impl ProviderClient for Claude {
    fn models(&self) -> Result<Vec<String>, CloudError> {
        let models = self
            .0
            .models("https://api.anthropic.com/v1/models?limit=1000", |id| {
                id.starts_with("claude-")
            })?;
        Ok(models.into_iter().map(|m| m.id).collect())
    }

    fn edit(&self, model: &str, edit: &EditRequest<'_>) -> Result<String, CloudError> {
        let request = MessagesRequest {
            model,
            system: edit.instructions,
            messages: [Message {
                role: "user",
                content: edit.text,
            }],
            max_tokens: 4096,
        };
        let reply: ClaudeMessage = self.0.post(
            "https://api.anthropic.com/v1/messages",
            &request,
            edit.remaining(),
        )?;
        edited_text(reply.text())
    }
}

impl Client {
    fn with_auth(auth: Auth, base: Option<&ApiBase>) -> Self {
        let mut config = Agent::config_builder()
            .https_only(base.is_none_or(ApiBase::is_https))
            .max_redirects(0)
            .timeout_global(Some(Duration::from_secs(15)));
        if base.is_some_and(ApiBase::is_loopback) {
            config = config.proxy(None);
        }
        Self {
            agent: config.build().new_agent(),
            auth,
        }
    }

    fn authenticate<B>(&self, request: RequestBuilder<B>) -> RequestBuilder<B> {
        match &self.auth {
            Auth::Anonymous => request,
            Auth::Bearer(key) => request.header("Authorization", key.clone()),
            Auth::Anthropic(key) => request
                .header("x-api-key", key.clone())
                .header("anthropic-version", "2023-06-01"),
        }
    }

    fn models(&self, url: &str, accepts: impl Fn(&str) -> bool) -> Result<Vec<Model>, CloudError> {
        let mut models = Vec::new();
        let mut cursor = None::<String>;
        loop {
            let page = self.model_page(url, cursor.as_deref())?;
            models.extend(page.data.into_iter().filter(|model| accepts(&model.id)));
            if !page.has_more {
                break;
            }
            if page.last_id.is_none() || page.last_id == cursor {
                return Err(CloudError::Unavailable);
            }
            cursor = page.last_id;
        }
        if models.is_empty() {
            return Err(CloudError::NoModels);
        }
        Ok(models)
    }

    fn model_page(&self, url: &str, after: Option<&str>) -> Result<ModelsPage, CloudError> {
        let mut request = self.authenticate(self.agent.get(url));
        if let Some(after) = after {
            request = request.query("after_id", after);
        }
        let mut response = request.call()?;
        if !response.status().is_success() {
            return Err(CloudError::Unavailable);
        }
        Ok(response.body_mut().read_json()?)
    }

    fn post<T: serde::de::DeserializeOwned>(
        &self,
        url: &str,
        body: &impl Serialize,
        timeout: Duration,
    ) -> Result<T, CloudError> {
        let mut reply = self
            .authenticate(self.agent.post(url))
            .config()
            .timeout_global(Some(timeout))
            .build()
            .send_json(body)?;
        if !reply.status().is_success() {
            return Err(CloudError::Unavailable);
        }
        Ok(reply.body_mut().read_json()?)
    }
}

#[derive(Deserialize)]
struct ModelsPage {
    data: Vec<Model>,
    #[serde(default)]
    has_more: bool,
    last_id: Option<String>,
}

#[derive(Deserialize)]
struct Model {
    id: String,
    created: Option<i64>,
}

#[derive(Serialize)]
struct ResponsesRequest<'a> {
    model: &'a str,
    instructions: &'a str,
    input: &'a str,
    store: bool,
}

#[derive(Deserialize)]
struct Response {
    status: String,
    output: Vec<Output>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Output {
    Message {
        role: String,
        status: String,
        content: Vec<Block>,
    },
    Reasoning,
}

impl Response {
    fn text(self) -> Option<String> {
        if self.status != "completed" {
            return None;
        }
        let mut parts = Vec::new();
        for output in self.output {
            if let Output::Message {
                role,
                status,
                content,
            } = output
            {
                if role != "assistant" || status != "completed" {
                    return None;
                }
                parts.extend(content);
            }
        }
        join_text(parts)
    }
}

#[derive(Serialize)]
struct MessagesRequest<'a> {
    model: &'a str,
    system: &'a str,
    messages: [Message<'a>; 1],
    max_tokens: u32,
}

#[derive(Serialize)]
struct Message<'a> {
    role: &'a str,
    content: &'a str,
}

#[derive(Deserialize)]
struct ClaudeMessage {
    stop_reason: String,
    content: Vec<Block>,
}

impl ClaudeMessage {
    fn text(self) -> Option<String> {
        if self.stop_reason != "end_turn" {
            return None;
        }
        join_text(self.content)
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Block {
    #[serde(alias = "output_text")]
    Text {
        text: String,
    },
    Thinking,
    RedactedThinking,
    #[serde(other)]
    Unsupported,
}

fn join_text(content: Vec<Block>) -> Option<String> {
    let mut parts = Vec::new();
    for block in content {
        match block {
            Block::Text { text } => parts.push(text),
            Block::Thinking | Block::RedactedThinking => (),
            Block::Unsupported => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openai_uses_only_completed_assistant_text() {
        let reply: Response = serde_json::from_str(
            r#"{
          "status": "completed", "output": [
            {"type":"reasoning","summary":[]},
            {"type":"message","status":"completed","role":"assistant",
              "content":[{"type":"output_text","text":"Привет!"}]}
          ]
        }"#,
        )
        .unwrap();
        assert_eq!(reply.text().as_deref(), Some("Привет!"));
        let refused: Response = serde_json::from_str(
            r#"{
          "status":"completed","output":[
            {"type":"message","role":"assistant","status":"completed",
              "content":[{"type":"refusal","refusal":"No"}]}
          ]
        }"#,
        )
        .unwrap();
        assert!(refused.text().is_none());
    }

    #[test]
    fn claude_rejects_truncation_and_omits_thinking() {
        let message = |stop| {
            serde_json::from_str::<ClaudeMessage>(&format!(
                r#"{{
          "stop_reason":"{stop}","content":[
            {{"type":"thinking","thinking":"internal"}},
            {{"type":"text","text":"Hello!"}}
          ]
        }}"#
            ))
            .unwrap()
        };
        assert_eq!(message("end_turn").text().as_deref(), Some("Hello!"));
        assert!(message("max_tokens").text().is_none());
    }
}
