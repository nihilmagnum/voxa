use crate::application::{DEFAULT_EDITOR, Model, ModelError, ModelId};
use serde::Deserialize;
use std::{
    io::{BufRead, BufReader},
    time::Duration,
};

struct Qwen {
    tag: &'static str,
    bytes: u64,
}

const CATALOG: &[Qwen] = &[
    Qwen {
        tag: "qwen3.5:0.8b",
        bytes: 1_322_069_277,
    },
    Qwen {
        tag: "qwen3.5:2b",
        bytes: 2_683_396_812,
    },
    Qwen {
        tag: "qwen3.5:4b",
        bytes: 3_324_173_934,
    },
    Qwen {
        tag: DEFAULT_EDITOR,
        bytes: 6_550_825_550,
    },
];

#[derive(Deserialize)]
struct Tags {
    models: Vec<Tag>,
}

#[derive(Deserialize)]
struct Tag {
    name: String,
    size: u64,
    #[serde(flatten)]
    details: Details,
}

#[derive(Deserialize)]
pub(super) struct Details {
    remote_host: Option<String>,
    remote_model: Option<String>,
    #[serde(default)]
    capabilities: Vec<String>,
}

impl Details {
    fn local(&self) -> bool {
        self.remote_host.is_none() && self.remote_model.is_none()
    }

    fn can_edit(&self) -> bool {
        self.local() && self.supports("completion")
    }

    pub fn supports(&self, capability: &str) -> bool {
        self.capabilities.iter().any(|item| item == capability)
    }
}

pub(super) fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .timeout_connect(Some(Duration::from_secs(3)))
        .timeout_per_read(Some(Duration::from_secs(180)))
        .build()
        .new_agent()
}

pub(super) fn editor(agent: &ureq::Agent, model: &str) -> Option<Details> {
    if model.ends_with(":cloud") || model.ends_with("-cloud") {
        return None;
    }
    let details: Details = agent
        .post("http://127.0.0.1:11434/api/show")
        .config()
        .timeout_global(Some(Duration::from_secs(5)))
        .build()
        .send_json(serde_json::json!({"model": model}))
        .ok()?
        .body_mut()
        .read_json()
        .ok()?;
    details.can_edit().then_some(details)
}

pub(super) fn list() -> Result<Vec<Model>, ModelError> {
    let agent = agent();
    let tags: Tags = agent
        .get("http://127.0.0.1:11434/api/tags")
        .config()
        .timeout_global(Some(Duration::from_secs(5)))
        .build()
        .call()
        .and_then(|mut response| response.body_mut().read_json())
        .map_err(|_| ModelError::Ollama)?;
    let mut models = Vec::new();
    for tag in &tags.models {
        if tag.details.local() && editor(&agent, &tag.name).is_some() {
            models.push(Model {
                id: ModelId::Editor(tag.name.clone()),
                bytes: tag.size,
                installed: true,
            });
        }
    }
    for qwen in CATALOG {
        if !tags.models.iter().any(|tag| tag.name == qwen.tag) {
            models.push(Model {
                id: ModelId::Editor(qwen.tag.into()),
                bytes: qwen.bytes,
                installed: false,
            });
        }
    }
    Ok(models)
}

#[derive(Deserialize)]
struct PullUpdate {
    status: String,
    #[serde(default)]
    completed: u64,
    #[serde(default)]
    total: u64,
}

fn read_pull(
    stream: impl BufRead,
    mut progress: impl FnMut(u64, u64) -> Result<(), ModelError>,
) -> Result<(), ModelError> {
    for line in stream.lines() {
        let line = line.map_err(|_| ModelError::Download)?;
        let update: PullUpdate = serde_json::from_str(&line).map_err(|_| ModelError::Download)?;
        progress(update.completed, update.total)?;
        if update.status == "success" {
            return Ok(());
        }
    }
    Err(ModelError::Download)
}

pub(super) fn pull(
    model: &str,
    progress: impl FnMut(u64, u64) -> Result<(), ModelError>,
) -> Result<(), ModelError> {
    if !CATALOG.iter().any(|qwen| qwen.tag == model) {
        return Err(ModelError::Download);
    }
    let mut response = agent()
        .post("http://127.0.0.1:11434/api/pull")
        .send_json(serde_json::json!({"model": model, "stream": true}))
        .map_err(|_| ModelError::Download)?;
    read_pull(BufReader::new(response.body_mut().as_reader()), progress)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_local_text_models_can_edit() {
        let eligible = |json: &str| serde_json::from_str::<Details>(json).unwrap().can_edit();
        assert!(eligible(r#"{"capabilities":["vision","completion"]}"#));
        assert!(!eligible(r#"{"capabilities":["embedding"]}"#));
        assert!(!eligible(
            r#"{"capabilities":["completion"],"remote_host":"https://example.org"}"#
        ));
    }

    #[test]
    fn a_completed_layer_does_not_finish_the_pull() {
        let layer = r#"{"status":"pulling layer","completed":10,"total":10}"#;
        assert!(read_pull(layer.as_bytes(), |_, _| Ok(())).is_err());
        let reply = format!("{layer}\n{{\"status\":\"success\"}}\n");
        read_pull(reply.as_bytes(), |_, _| Ok(())).unwrap();
    }
}
