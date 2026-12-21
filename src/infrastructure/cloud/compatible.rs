use super::{Auth, Client, CloudError, EditRequest, Message, credentials, edited_text};
use crate::application::{ApiBase, CompatibleEditor, KeyAccount, ServerModelId};
use serde::{Deserialize, Serialize};
use std::{cmp::Reverse, time::Instant};

pub struct Connection {
    base_url: ApiBase,
    key: Key,
}

enum Key {
    Anonymous,
    Saved(KeyAccount),
    New(String),
}

impl Connection {
    pub fn new(base_url: ApiBase, key: &str, saved: Option<&CompatibleEditor>) -> Self {
        let key = match key.trim() {
            "" => CompatibleEditor::key_for(saved, &base_url)
                .map_or(Key::Anonymous, |key| Key::Saved(KeyAccount::Server(key))),
            key => Key::New(key.to_owned()),
        };
        Self { base_url, key }
    }

    pub fn models(&self) -> Result<Vec<ServerModelId>, CloudError> {
        let mut models = self
            .client(None)?
            .model_page(&self.url("models"), None)?
            .data;
        models.sort_by_key(|model| Reverse(model.created));
        let models: Vec<_> = models
            .into_iter()
            .filter_map(|model| ServerModelId::parse(&model.id))
            .collect();
        if models.is_empty() {
            return Err(CloudError::NoModels);
        }
        Ok(models)
    }

    fn client(&self, deadline: Option<Instant>) -> Result<Client, CloudError> {
        let auth = match &self.key {
            Key::Anonymous => Auth::Anonymous,
            Key::New(key) => Auth::bearer(key)?,
            Key::Saved(account) => {
                let key = credentials::lookup(account, deadline)?.ok_or(CloudError::Access)?;
                Auth::bearer(&key)?
            }
        };
        Ok(Client::with_auth(auth, Some(&self.base_url)))
    }

    fn url(&self, path: &str) -> String {
        format!("{}/{path}", self.base_url.as_str())
    }

    fn edit(&self, model: &str, edit: &EditRequest<'_>) -> Result<String, CloudError> {
        let request = ChatRequest {
            model,
            messages: [
                Message {
                    role: "system",
                    content: edit.instructions,
                },
                Message {
                    role: "user",
                    content: edit.text,
                },
            ],
            stream: false,
        };
        let reply: ChatReply = self.client(Some(edit.deadline))?.post(
            &self.url("chat/completions"),
            &request,
            edit.remaining(),
        )?;
        edited_text(reply.text())
    }
}

pub(in crate::infrastructure) fn revise(
    server: &CompatibleEditor,
    edit: &EditRequest<'_>,
) -> Result<String, CloudError> {
    Connection::new(server.base_url.clone(), "", Some(server)).edit(server.model.as_str(), edit)
}

#[derive(Serialize)]
struct ChatRequest<'a> {
    model: &'a str,
    messages: [Message<'a>; 2],
    stream: bool,
}

#[derive(Deserialize)]
struct ChatReply {
    choices: Vec<Choice>,
}

impl ChatReply {
    fn text(self) -> Option<String> {
        let choice = self.choices.into_iter().next()?;
        if choice.finish_reason != "stop"
            || choice.message.role != "assistant"
            || choice.message.refusal.is_some()
        {
            return None;
        }
        choice.message.content
    }
}

#[derive(Deserialize)]
struct Choice {
    finish_reason: String,
    message: AssistantMessage,
}

#[derive(Deserialize)]
struct AssistantMessage {
    role: String,
    content: Option<String>,
    refusal: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_key_only_applies_to_the_same_base_url() {
        let server = CompatibleEditor {
            base_url: ApiBase::try_from("https://example.org/one/v1".to_owned()).unwrap(),
            model: ServerModelId::parse("vendor/model").unwrap(),
            has_key: true,
            key_slot: crate::application::KeySlot::Primary,
        };
        let connect = |base: &str| {
            Connection::new(
                ApiBase::try_from(base.to_owned()).unwrap(),
                "",
                Some(&server),
            )
        };
        assert!(matches!(
            connect("https://example.org/one/v1/").key,
            Key::Saved(_)
        ));
        assert!(matches!(
            connect("https://example.org/two/v1").key,
            Key::Anonymous
        ));
        assert!(matches!(
            connect("http://example.org/one/v1").key,
            Key::Anonymous
        ));
    }

    #[test]
    fn only_a_complete_chat_reply_can_replace_the_transcript() {
        let response = |reason| {
            serde_json::from_value::<ChatReply>(serde_json::json!({
                "choices": [{"finish_reason":reason,
                             "message":{"role":"assistant","content":"Привет!", "reasoning":"internal"}}]
            })).unwrap().text()
        };
        assert_eq!(response("stop").as_deref(), Some("Привет!"));
        assert!(response("length").is_none());
    }
}
