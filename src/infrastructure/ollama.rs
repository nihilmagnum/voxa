use super::catalog::{self, Source};
use crate::application::{CatalogState, Model, ModelCatalog, ModelError, ModelId};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashSet},
    io::{BufRead, BufReader},
    time::Duration,
};

fn source() -> Source<Model> {
    Source::new("ollama.json", fetch, parse)
}

fn fetch() -> Option<Vec<u8>> {
    catalog::client()
        .get("https://ollama.kinduff.com/api/models")
        .call()
        .ok()?
        .body_mut()
        .with_config()
        .limit(catalog::MAX_BYTES)
        .read_to_vec()
        .ok()
}

#[derive(Deserialize)]
struct Library {
    models: Vec<Family>,
    count: usize,
    stale: bool,
}

#[derive(Deserialize)]
struct Family {
    name: String,
    description: String,
    cloud: bool,
    capabilities: Vec<String>,
    updated_at: Option<String>,
    #[serde(default)]
    sizes: Vec<String>,
    size_bytes: BTreeMap<String, u64>,
}

fn valid_component(name: &str) -> bool {
    name.len() <= 128
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        && !name.to_ascii_lowercase().ends_with("cloud")
}

impl Family {
    fn suitable(&self) -> bool {
        valid_component(&self.name)
            && !self
                .capabilities
                .iter()
                .any(|c| matches!(c.as_str(), "embedding" | "decision"))
            && !self.name.contains("guard")
            && !self.name.starts_with("shield")
            && !self.name.ends_with("-ocr")
            && !self
                .description
                .to_ascii_lowercase()
                .contains("text-to-speech")
    }
}

fn parse(data: &[u8]) -> Option<Vec<Model>> {
    let library: Library = serde_json::from_slice(data).ok()?;
    if library.stale || library.count != library.models.len() {
        return None;
    }
    let mut models = Vec::new();
    let mut names = HashSet::new();
    for family in library.models.into_iter().filter(Family::suitable) {
        let family_updated_at = family.updated_at.as_deref().and_then(catalog::timestamp);
        let mut variants = family.size_bytes;
        if variants.get("latest").is_some_and(|size| {
            variants
                .iter()
                .any(|(tag, bytes)| tag != "latest" && bytes == size)
        }) {
            variants.remove("latest");
        }
        let mut variants: Vec<_> = variants.into_iter().collect();
        variants.sort_by_key(|(tag, _)| {
            family
                .sizes
                .iter()
                .position(|size| size == tag)
                .unwrap_or(usize::MAX)
        });
        for (tag, bytes) in variants {
            // У облачного семейства могут быть локальные варианты с явным размером.
            if bytes == 0
                || !valid_component(&tag)
                || (family.cloud && !family.sizes.contains(&tag))
            {
                continue;
            }
            let name = format!("{}:{tag}", family.name);
            if names.insert(name.clone()) {
                models.push(Model {
                    id: ModelId::Editor(name),
                    bytes,
                    installed: false,
                    speech_info: None,
                    family_updated_at,
                });
            }
        }
    }
    Some(models)
}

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

pub(super) const SHOW_TIMEOUT: Duration = Duration::from_secs(5);

pub(super) fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .timeout_connect(Some(Duration::from_secs(3)))
        .build()
        .new_agent()
}

pub(super) fn editor(agent: &ureq::Agent, model: &str, timeout: Duration) -> Option<Details> {
    if model.ends_with(":cloud") || model.ends_with("-cloud") {
        return None;
    }
    let details: Details = agent
        .post("http://127.0.0.1:11434/api/show")
        .config()
        .timeout_global(Some(timeout))
        .build()
        .send_json(serde_json::json!({"model": model}))
        .ok()?
        .body_mut()
        .read_json()
        .ok()?;
    details.can_edit().then_some(details)
}

fn family_name(model: &Model) -> &str {
    let id = model.name();
    id.split_once(':').map_or(id, |(family, _)| family)
}

pub(super) fn list(preview: &dyn Fn(Vec<Model>)) -> ModelCatalog {
    let agent = agent();
    let tags = agent
        .get("http://127.0.0.1:11434/api/tags")
        .config()
        .timeout_global(Some(Duration::from_secs(5)))
        .build()
        .call()
        .and_then(|mut response| response.body_mut().read_json::<Tags>());
    let Ok(tags) = tags else {
        let mut catalog = source().list(preview, <[Model]>::to_vec);
        catalog.state = CatalogState::OllamaUnavailable;
        return catalog;
    };
    let mut models = Vec::new();
    for tag in &tags.models {
        if tag.details.local() && editor(&agent, &tag.name, SHOW_TIMEOUT).is_some() {
            models.push(Model {
                id: ModelId::Editor(tag.name.clone()),
                bytes: tag.size,
                installed: true,
                speech_info: None,
                family_updated_at: None,
            });
        }
    }
    source().list(preview, |library| {
        let mut available = models.clone();
        for model in &mut available {
            model.family_updated_at = library
                .iter()
                .find(|entry| family_name(entry) == family_name(model))
                .and_then(|entry| entry.family_updated_at);
        }
        available.extend(
            library
                .iter()
                .filter(|model| !tags.models.iter().any(|tag| tag.name == model.name()))
                .cloned(),
        );
        available
    })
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
    if !source().cached().iter().any(|entry| entry.name() == model) {
        return Err(ModelError::Download);
    }
    let mut response = agent()
        .post("http://127.0.0.1:11434/api/pull")
        .config()
        .timeout_per_read(Some(Duration::from_secs(180)))
        .build()
        .send_json(serde_json::json!({"model": model, "stream": true}))
        .map_err(|_| ModelError::Download)?;
    read_pull(BufReader::new(response.body_mut().as_reader()), progress)?;
    editor(&agent(), model, SHOW_TIMEOUT).ok_or(ModelError::Incompatible)?;
    Ok(())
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

#[test]
fn the_library_exposes_unique_local_text_variants_only() {
    let family = |name, cloud, capabilities: Vec<&str>| {
        serde_json::json!({
            "name": name, "cloud": cloud, "description": "", "capabilities": capabilities,
            "updated_at":"2025-01-01T00:00:00Z", "sizes":["2b", "12b"],
            "size_bytes": {"latest": 6, "2b": 2, "12b": 6, "invalid/tag": 10, "7b-cloud": 7}
        })
    };
    let models = [
        family("editor", false, vec!["thinking"]),
        family("mixed", true, vec!["thinking"]),
        serde_json::json!({"name":"remote", "cloud":true, "description":"", "capabilities":[],
            "size_bytes":{"latest":10, "7b-cloud":7}}),
        family("encoder", false, vec!["embedding"]),
        family("classifier", false, vec!["decision"]),
        family("example.org/user/model", false, vec![]),
        serde_json::json!({"name":"chat", "cloud":false, "description":"", "capabilities":[],
            "updated_at":"2025-03-01T00:00:00Z", "size_bytes":{"latest":10}}),
    ];
    let response = serde_json::json!({"stale":false,"count": models.len(), "models": models});
    let mut catalog = ModelCatalog {
        models: parse(&serde_json::to_vec(&response).unwrap()).unwrap(),
        state: crate::application::CatalogState::Ready,
    };
    catalog.sort_for_selection(Some("editor:2b"));
    assert_eq!(
        catalog.models.iter().map(Model::name).collect::<Vec<_>>(),
        [
            "chat:latest",
            "editor:2b",
            "editor:12b",
            "mixed:2b",
            "mixed:12b"
        ]
    );
}
