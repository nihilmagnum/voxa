use super::{Weights, catalog};
use crate::application::{ErrorRate, GgufId, LanguageCode, ModelError, SpeechInfo, SpeechLanguage};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{cmp::Reverse, collections::HashSet};

const SEARCH: &str = concat!(
    "https://huggingface.co/api/models?filter=transcribe.cpp&pipeline_tag=automatic-speech-recognition",
    "&sort=downloads&direction=-1&limit=1000&expand=gguf&expand=siblings&expand=downloads",
    "&expand=sha&expand=library_name&expand=cardData&expand=gated"
);

pub(super) fn source() -> catalog::Source<Release> {
    catalog::Source::new("speech.json", fetch, parse)
}

fn fetch() -> Option<Vec<u8>> {
    super::fetch_pages::<Value>(SEARCH)
}

#[derive(Deserialize)]
struct Repository {
    id: String,
    sha: String,
    gated: bool,
    library_name: String,
    downloads: u64,
    gguf: Gguf,
    siblings: Vec<HubFile>,
    #[serde(rename = "cardData")]
    card: Card,
}

#[derive(Deserialize)]
struct Gguf {
    architecture: String,
    #[serde(rename = "totalFileSize")]
    bytes: u64,
}

#[derive(Deserialize)]
struct HubFile {
    rfilename: String,
    lfs: Option<Lfs>,
}

#[derive(Deserialize)]
struct Lfs {
    size: u64,
    sha256: String,
}

#[derive(Deserialize)]
struct Card {
    language: Vec<String>,
    #[serde(default)]
    base_model: Value,
    #[serde(default)]
    transcribe_cpp: Value,
}

impl Card {
    fn languages(&self) -> Vec<SpeechLanguage> {
        self.language
            .iter()
            .filter_map(|code| LanguageCode::parse(code))
            .map(|code| SpeechLanguage {
                error_rate: self
                    .score("wer", &code)
                    .map(ErrorRate::Words)
                    .or_else(|| self.score("cer", &code).map(ErrorRate::Characters)),
                code,
            })
            .collect()
    }

    fn score(&self, metric: &str, language: &LanguageCode) -> Option<f64> {
        language.aliases().find_map(|code| {
            self.transcribe_cpp
                .get(format!("{metric}_fleurs_{code}"))?
                .get("q8_0")?
                .as_f64()
                .filter(|value| *value >= 0.)
        })
    }
}

#[derive(Serialize, Deserialize)]
pub(super) struct Metadata {
    pub revision: String,
    pub languages: Vec<SpeechLanguage>,
}

pub(super) struct Release {
    pub id: GgufId,
    downloads: u64,
    pub bytes: u64,
    pub metadata: Metadata,
    pub whisper_base: Option<String>,
}

impl Release {
    fn from_repository(repo: Repository) -> Option<Self> {
        if repo.gated
            || repo.sha.len() != 40
            || !repo.sha.bytes().all(|c| c.is_ascii_hexdigit())
            || repo.library_name != "transcribe.cpp"
            || repo.gguf.bytes == 0
            || !supports_dictation(&repo.gguf.architecture)
        {
            return None;
        }
        let mut files = repo
            .siblings
            .iter()
            .filter(|file| file.rfilename.ends_with("-F16.gguf"));
        let id = GgufId::from_hub(&repo.id, &files.next()?.rfilename)?;
        let languages = repo.card.languages();
        if files.next().is_some() || languages.is_empty() {
            return None;
        }
        let whisper_base = repo
            .card
            .base_model
            .as_str()
            .filter(|_| repo.gguf.architecture == "whisper")
            .and_then(|base| base.strip_prefix("openai/whisper-"))
            .map(|base| if base == "large" { "large-v1" } else { base })
            .map(str::to_owned);
        Some(Self {
            id,
            whisper_base,
            downloads: repo.downloads,
            metadata: Metadata {
                languages,
                revision: repo.sha,
            },
            bytes: repo.gguf.bytes,
        })
    }

    pub fn repository(&self) -> &str {
        self.id.repository().unwrap()
    }

    pub fn score_count(&self) -> usize {
        self.metadata
            .languages
            .iter()
            .filter(|l| l.error_rate.is_some())
            .count()
    }

    pub fn is_legacy_install(&self, name: &str) -> bool {
        // До появления каталога Voxa устанавливала в корень только эту ревизию GigaAM.
        name == "gigaam-v4-e2e-rnnt-F16.gguf"
            && self.id.filename() == name
            && self.repository() == "handy-computer/gigaam-v4-e2e-rnnt-gguf"
            && self.metadata.revision == "442d9ac7b0e71f6db48ad8021600a51bf48509c8"
    }

    pub fn info(&self, rank: usize) -> SpeechInfo {
        SpeechInfo {
            repository: self.repository().to_owned(),
            benchmark_repository: None,
            rank: Some(rank),
            languages: self.metadata.languages.clone(),
        }
    }

    pub fn install(
        &self,
        progress: impl FnMut(u64, u64) -> Result<(), ModelError>,
    ) -> Result<(), ModelError> {
        // Поиск не возвращает SHA-256 отдельных файлов. Запрашиваем его для той же ревизии.
        let repo = self.repository();
        let revision = &self.metadata.revision;
        let url =
            format!("https://huggingface.co/api/models/{repo}/revision/{revision}?blobs=true");
        let data = catalog::client()
            .get(url)
            .call()
            .and_then(|mut response| {
                response
                    .body_mut()
                    .with_config()
                    .limit(catalog::MAX_BYTES)
                    .read_to_vec()
            })
            .map_err(|_| ModelError::Download)?;
        let weights = self.weights(&data).ok_or(ModelError::Checksum)?;
        let path = super::gguf_path(&self.id);
        let metadata = serde_json::to_vec(&self.metadata).map_err(|_| ModelError::Storage)?;
        let source = super::fetch_model(repo, revision, self.id.filename())?;
        weights.install(source, &path, Some(&metadata), progress)
    }

    fn weights(&self, data: &[u8]) -> Option<Weights> {
        #[derive(Deserialize)]
        struct Revision {
            sha: String,
            siblings: Vec<HubFile>,
        }
        let repo: Revision = serde_json::from_slice(data).ok()?;
        if repo.sha != self.metadata.revision {
            return None;
        }
        let file = repo
            .siblings
            .into_iter()
            .find(|f| f.rfilename == self.id.filename())?
            .lfs?;
        Weights::new(file.size, file.sha256)
    }
}

// Архитектуры transcribe.cpp с распознаванием целой записи без обязательного выбора языка.
fn supports_dictation(architecture: &str) -> bool {
    matches!(
        architecture,
        "gigaam"
            | "parakeet"
            | "qwen3_asr"
            | "cohere_v2"
            | "voxtral"
            | "voxtral_realtime"
            | "canary_qwen"
            | "funasr_nano"
            | "sensevoice"
            | "granite_speech"
            | "granite_speech_nar"
            | "granite_speech5_ctc"
            | "medasr"
            | "moonshine"
            | "moonshine_streaming"
            | "whisper"
    )
}

fn parse(data: &[u8]) -> Option<Vec<Release>> {
    let repos: Vec<Value> = serde_json::from_slice(data).ok()?;
    let mut releases: Vec<_> = repos
        .into_iter()
        .filter_map(|row| serde_json::from_value(row).ok())
        .filter_map(Release::from_repository)
        .collect();
    releases.sort_by_key(|r| Reverse(r.downloads));
    let mut seen = HashSet::new();
    releases.retain(|r| seen.insert(r.id.clone()));
    Some(releases)
}

#[cfg(test)]
fn release(repository: &str, downloads: u64) -> Release {
    Release {
        id: GgufId::from_hub(repository, "model-F16.gguf").unwrap(),
        downloads,
        metadata: Metadata {
            revision: "b".repeat(40),
            languages: vec![SpeechLanguage {
                code: LanguageCode::parse("en").unwrap(),
                error_rate: None,
            }],
        },
        bytes: 42,
        whisper_base: None,
    }
}

#[test]
fn default_list_includes_the_top_thirty_and_installed_models() {
    let releases: Vec<_> = (1..=32)
        .map(|rank| release(&format!("models/model-{rank}"), 100 - rank))
        .collect();
    let mut installed = super::merge(&[], &[], &releases[31..]).pop().unwrap();
    installed.installed = true;
    let models = super::merge(&[installed], &[], &releases);
    assert_eq!(models.len(), 32);
    assert_eq!(models.iter().filter(|m| m.shown_by_default()).count(), 31);
    let hidden = models.iter().find(|m| !m.shown_by_default()).unwrap();
    assert_eq!(hidden.name(), "models/model-31/model-F16.gguf");
}

#[test]
fn installed_scores_survive_a_change_of_publisher_ranking_and_revision() {
    let root = std::env::temp_dir().join(gtk::glib::uuid_string_random().as_str());
    let releases = [release("second/repo", 10), release("first/repo", 1)];
    let id = &releases[1].id;
    let path = root.join("gguf").join(id.as_str());
    let metadata = Metadata {
        revision: "a".repeat(40),
        languages: vec![SpeechLanguage {
            code: LanguageCode::parse("uk").unwrap(),
            error_rate: Some(ErrorRate::Words(18.76)),
        }],
    };
    let audio_model = b"abc";
    let weights = Weights::new(
        3,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into(),
    )
    .unwrap();
    weights
        .install(
            &audio_model[..],
            &path,
            Some(&serde_json::to_vec(&metadata).unwrap()),
            |_, _| Ok(()),
        )
        .unwrap();
    let local = super::installed(&root);
    std::fs::remove_dir_all(root).unwrap();

    let models = super::merge(&local, &[], &releases);
    assert_eq!(models.len(), 2);
    let saved = models.iter().find(|m| m.installed()).unwrap();
    assert_eq!(saved.name(), id.as_str());
    let info = saved.speech_info.as_ref().unwrap();
    assert_eq!(info.rank, Some(2));
    assert_eq!(info.languages[0].error_rate, Some(ErrorRate::Words(18.76)));
}

#[test]
fn ranked_releases_keep_one_compatible_file_per_repository_and_its_language_scores() {
    use serde_json::json;
    let item = |repo: &str, file: &str, architecture: &str, downloads: u64| {
        json!({
            "id": repo, "sha": "a".repeat(40), "gated": false,
            "library_name": "transcribe.cpp", "downloads": downloads,
            "gguf": {"architecture": architecture, "totalFileSize": 128},
            "siblings": [{"rfilename": file}],
            "cardData": {
                "language": ["es", "ja", "fr", "jw"],
                "transcribe_cpp": {
                    "wer_fleurs_es": {"q8_0": 3.25},
                    "cer_fleurs_ja": {"q8_0": 7.5},
                    "wer_fleurs_fr": {"f32": 2.0},
                    "wer_fleurs_jv": {"q8_0": 64.72}
                }
            }
        })
    };
    let data = json!([
        item("one/first", "a-F16.gguf", "parakeet", 10),
        item("one/old", "b-F16.gguf", "gigaam", 3),
        item("two/second", "b-F16.gguf", "gigaam", 42),
        item("two/future", "c-F16.gguf", "unknown", 120),
        item("two/bad", "../outside-F16.gguf", "parakeet", 80),
        {"id":"three/unrelated"}
    ]);
    let releases = parse(&serde_json::to_vec(&data).unwrap()).unwrap();
    assert_eq!(releases.len(), 3);
    let release = &releases[0];
    assert_eq!(release.repository(), "two/second");
    let languages = &release.metadata.languages;
    assert_eq!(languages[0].error_rate, Some(ErrorRate::Words(3.25)));
    assert_eq!(languages[1].error_rate, Some(ErrorRate::Characters(7.5)));
    assert_eq!(languages[2].error_rate, None);
    assert_eq!(languages[3].error_rate, Some(ErrorRate::Words(64.72)));
    let mut details = json!({
        "sha": release.metadata.revision,
        "siblings": [{"rfilename": "b-F16.gguf", "lfs": {"size": 123, "sha256": "b".repeat(64)}}]
    });
    assert_eq!(
        release
            .weights(&serde_json::to_vec(&details).unwrap())
            .unwrap()
            .bytes,
        123
    );
    details["sha"] = json!("c".repeat(40));
    assert!(
        release
            .weights(&serde_json::to_vec(&details).unwrap())
            .is_none()
    );
}
