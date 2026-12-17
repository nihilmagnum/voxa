use super::catalog::{self, Source};
use crate::application::{
    Model, ModelCatalog, ModelError, ModelId, SpeechModel, SpeechWeights, WhisperId,
};
use gtk::glib::{self, Checksum, ChecksumType};
use rustix::fs::{AtFlags, CWD, Mode, OFlags, linkat, open};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{Read, Write},
    os::fd::AsRawFd,
    path::PathBuf,
    time::Duration,
};

#[derive(Deserialize, Serialize)]
struct HubFile {
    path: String,
    size: u64,
    lfs: Option<Lfs>,
    #[serde(rename = "lastCommit")]
    last_commit: Option<Commit>,
}

#[derive(Deserialize, Serialize)]
struct Commit {
    date: String,
}

#[derive(Deserialize, Serialize)]
struct Lfs {
    oid: String,
}

struct Weights {
    bytes: u64,
    sha256: String,
}

struct WhisperFile {
    id: WhisperId,
    weights: Weights,
    updated_at: Option<i64>,
}

const GIGAAM_FILE: &str = "gigaam-v4-e2e-rnnt-F16.gguf";
const GIGAAM_REPO: &str = "handy-computer/gigaam-v4-e2e-rnnt-gguf";
const GIGAAM_REVISION: &str = "442d9ac7b0e71f6db48ad8021600a51bf48509c8";

fn gigaam() -> Weights {
    Weights {
        bytes: 478_906_688,
        sha256: "2316a5ed089c77567ad0efcb2a334d8af5ab043188f877d47d77b39464ecb39e".into(),
    }
}

pub(super) const SILERO_BYTES: u64 = 885_098;
const SILERO_FILE: &str = "ggml-silero-v6.2.0.bin";

fn silero() -> Weights {
    Weights {
        bytes: SILERO_BYTES,
        sha256: "2aa269b785eeb53a82983a20501ddf7c1d9c48e33ab63a41391ac6c9f7fb6987".into(),
    }
}

fn source() -> Source<WhisperFile> {
    Source::new("whisper.json", fetch, parse)
}

fn fetch() -> Option<Vec<u8>> {
    const TREE: &str = "https://huggingface.co/api/models/ggerganov/whisper.cpp/tree/main?";
    let client = catalog::client();
    let mut url = format!("{TREE}expand=true");
    let mut remaining = catalog::MAX_BYTES;
    let mut files = Vec::new();
    // С датами Hugging Face выдаёт до 50 файлов на страницу, включая служебные.
    loop {
        let mut response = client.get(&url).call().ok()?;
        let bytes = response
            .body_mut()
            .with_config()
            .limit(remaining)
            .read_to_vec()
            .ok()?;
        remaining = remaining.checked_sub(bytes.len() as u64)?;
        let page: Vec<HubFile> = serde_json::from_slice(&bytes).ok()?;
        if page.is_empty() {
            return None;
        }
        files.extend(page);
        let Some(link) = response.headers().get("link") else {
            break;
        };
        let next = link
            .to_str()
            .ok()?
            .strip_prefix('<')?
            .strip_suffix(">; rel=\"next\"")?;
        if !next.starts_with(TREE) || next == url {
            return None;
        }
        url = next.to_owned();
    }
    serde_json::to_vec(&files).ok()
}

fn whisper_id(filename: &str) -> Option<WhisperId> {
    let id = filename.strip_prefix("ggml-")?.strip_suffix(".bin")?;
    WhisperId::parse(id)
}

fn parse(data: &[u8]) -> Option<Vec<WhisperFile>> {
    let files: Vec<HubFile> = serde_json::from_slice(data).ok()?;
    let mut weights = Vec::new();
    for file in files {
        let Some(id) = whisper_id(&file.path) else {
            continue;
        };
        let sha256 = file.lfs?.oid;
        if file.size == 0 || sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        weights.push(WhisperFile {
            id,
            weights: Weights {
                bytes: file.size,
                sha256: sha256.to_ascii_lowercase(),
            },
            updated_at: file
                .last_commit
                .and_then(|commit| catalog::timestamp(&commit.date)),
        });
    }
    Some(weights)
}

fn directory() -> PathBuf {
    glib::user_data_dir().join("voxa")
}

fn whisper_filename(id: &WhisperId) -> String {
    format!("ggml-{}.bin", id.as_str())
}

impl Weights {
    fn install(
        &self,
        repo: &str,
        revision: &str,
        filename: &str,
        mut progress: impl FnMut(u64, u64) -> Result<(), ModelError>,
    ) -> Result<(), ModelError> {
        let source = fetch_model(repo, revision, filename)?;
        let path = directory().join(filename);
        let directory = path.parent().unwrap();
        fs::create_dir_all(directory).map_err(|_| ModelError::Storage)?;
        // Безымянный файл исчезнет и при выходе из приложения во время загрузки.
        let fd = open(
            directory,
            OFlags::TMPFILE | OFlags::WRONLY | OFlags::CLOEXEC,
            Mode::RUSR | Mode::WUSR,
        )
        .map_err(|_| ModelError::Storage)?;
        let mut file = File::from(fd);
        self.copy_verified(source, &mut file, &mut progress)?;
        file.sync_all().map_err(|_| ModelError::Storage)?;
        progress(self.bytes, self.bytes)?;
        let source = format!("/proc/self/fd/{}", file.as_raw_fd());
        linkat(CWD, source, CWD, path, AtFlags::SYMLINK_FOLLOW).map_err(|_| ModelError::Storage)
    }

    fn copy_verified(
        &self,
        mut source: impl Read,
        mut output: impl Write,
        mut progress: impl FnMut(u64, u64) -> Result<(), ModelError>,
    ) -> Result<(), ModelError> {
        let mut hash = Checksum::new(ChecksumType::Sha256).unwrap();
        let mut written = 0;
        let mut buffer = [0; 65536];
        loop {
            let count = source.read(&mut buffer).map_err(|_| ModelError::Download)?;
            if count == 0 {
                break;
            }
            written += count as u64;
            if written > self.bytes {
                return Err(ModelError::Checksum);
            }
            output
                .write_all(&buffer[..count])
                .map_err(|_| ModelError::Storage)?;
            hash.update(&buffer[..count]);
            progress(written, self.bytes)?;
        }
        if written != self.bytes || hash.string().as_deref() != Some(self.sha256.as_str()) {
            return Err(ModelError::Checksum);
        }
        Ok(())
    }
}

pub(super) fn weights(model: &SpeechModel) -> Option<SpeechWeights> {
    let installed_path = |filename: &str| {
        let path = directory().join(filename);
        if !path.is_file() {
            return None;
        }
        path.into_os_string().into_string().ok()
    };
    match model {
        SpeechModel::GigaAmV4 => installed_path(GIGAAM_FILE).map(SpeechWeights::GigaAm),
        SpeechModel::Whisper(id) => {
            installed_path(&whisper_filename(id)).map(SpeechWeights::Whisper)
        }
    }
}

pub(super) fn vad_path() -> Option<String> {
    let weights = silero();
    let path = directory().join(SILERO_FILE);
    if path.metadata().ok()?.len() != weights.bytes {
        return None;
    }
    weights
        .copy_verified(File::open(&path).ok()?, std::io::sink(), |_, _| Ok(()))
        .ok()?;
    path.into_os_string().into_string().ok()
}

fn installed() -> Vec<Model> {
    let Ok(files) = fs::read_dir(directory()) else {
        return Vec::new();
    };
    files
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let id = whisper_id(name.to_str()?)?;
            let metadata = entry.path().metadata().ok()?;
            metadata.is_file().then_some(Model {
                id: ModelId::Speech(SpeechModel::Whisper(id)),
                bytes: metadata.len(),
                installed: true,
                family_updated_at: None,
            })
        })
        .collect()
}

pub(super) fn list(preview: &dyn Fn(Vec<Model>)) -> ModelCatalog {
    let local = installed();
    let gigaam = Model {
        id: ModelId::Speech(SpeechModel::GigaAmV4),
        bytes: gigaam().bytes,
        installed: weights(&SpeechModel::GigaAmV4).is_some(),
        family_updated_at: catalog::timestamp("2026-12-02T08:32:45Z"),
    };
    source().list(preview, |weights| {
        let mut models = merge(&local, weights);
        models.push(gigaam.clone());
        models
    })
}

fn merge(local: &[Model], weights: &[WhisperFile]) -> Vec<Model> {
    let mut models = local.to_vec();
    for w in weights {
        if !local.iter().any(|m| m.name() == w.id.as_str()) {
            models.push(Model {
                id: ModelId::Speech(SpeechModel::Whisper(w.id.clone())),
                bytes: w.weights.bytes,
                installed: false,
                family_updated_at: None,
            });
        }
    }
    // Поздняя публикация сжатого файла не меняет возраст базовой модели.
    for model in &mut models {
        let id = model.name();
        let base = id.split_once("-q").map_or(id, |(base, _)| base);
        model.family_updated_at = weights
            .iter()
            .find(|w| w.id.as_str() == base)
            .or_else(|| weights.iter().find(|w| w.id.as_str() == id))
            .and_then(|w| w.updated_at);
    }
    models.sort_by(|a, b| a.name().cmp(b.name()));
    models
}

pub(super) fn download(
    model: &SpeechModel,
    progress: impl FnMut(u64, u64) -> Result<(), ModelError>,
) -> Result<(), ModelError> {
    match model {
        SpeechModel::GigaAmV4 => {
            gigaam().install(GIGAAM_REPO, GIGAAM_REVISION, GIGAAM_FILE, progress)
        }
        SpeechModel::Whisper(id) => {
            let file = source()
                .cached()
                .into_iter()
                .find(|file| &file.id == id)
                .ok_or(ModelError::Download)?;
            file.weights.install(
                "ggerganov/whisper.cpp",
                "main",
                &whisper_filename(id),
                progress,
            )
        }
    }
}

pub(super) fn download_vad(
    progress: impl FnMut(u64, u64) -> Result<(), ModelError>,
) -> Result<(), ModelError> {
    let weights = silero();
    let source = fetch_model("ggml-org/whisper-vad", "main", SILERO_FILE)?;
    let mut bytes = Vec::with_capacity(weights.bytes as usize);
    weights.copy_verified(source, &mut bytes, progress)?;
    let dir = directory();
    fs::create_dir_all(&dir).map_err(|_| ModelError::Storage)?;
    glib::file_set_contents(dir.join(SILERO_FILE), &bytes).map_err(|_| ModelError::Storage)
}

fn fetch_model(repo: &str, revision: &str, filename: &str) -> Result<impl Read, ModelError> {
    let url = format!("https://huggingface.co/{repo}/resolve/{revision}/{filename}");
    let response = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_per_read(Some(Duration::from_secs(60)))
        .build()
        .new_agent()
        .get(url)
        .call()
        .map_err(|_| ModelError::Download)?;
    Ok(response.into_body().into_reader())
}

#[test]
fn a_new_quantization_keeps_the_age_of_its_base_model() {
    let file = |id: &str, bytes: u64, date: &str| {
        serde_json::json!({
            "path": format!("ggml-{id}.bin"), "size": bytes, "lfs": {"oid": "a".repeat(64)},
            "lastCommit": {"date": date}
        })
    };
    let data = [
        file("base", 10, "2023-03-22T08:04:17Z"),
        file("base-q8_0", 5, "2024-10-29T17:49:50Z"),
        file("large-v3-turbo", 100, "2024-10-01T11:52:20Z"),
    ];
    let weights = parse(&serde_json::to_vec(&data).unwrap()).unwrap();
    let mut catalog = ModelCatalog {
        models: merge(&[], &weights),
        state: crate::application::CatalogState::Ready,
    };
    catalog.sort_for_selection(Some("base"));
    assert_eq!(
        catalog.models.iter().map(Model::name).collect::<Vec<_>>(),
        ["large-v3-turbo", "base", "base-q8_0"]
    );
}

#[test]
fn only_multilingual_weights_with_an_integrity_check_are_offered() {
    let digest = "a".repeat(64);
    let response = serde_json::json!([
        {"path": "ggml-future-q5_1.bin", "size": 20, "lfs": {"oid": digest}},
        {"path": "ggml-future.en-q5_1.bin", "size": 16, "lfs": {"oid": digest}},
        {"path": SILERO_FILE, "size": silero().bytes, "lfs": {"oid": silero().sha256}},
        {"path": "ggml-gigaam-v4-e2e-rnnt.bin", "size": 20, "lfs": {"oid": digest}},
        {"path": "ggml-test/../../model.bin", "size": 5, "lfs": {"oid": digest}},
        {"path": "ggml-test-encoder.mlmodelc.zip", "size": 50}
    ]);
    let weights = parse(&serde_json::to_vec(&response).unwrap()).unwrap();
    assert_eq!(weights.len(), 1);
    assert_eq!(weights[0].id.as_str(), "future-q5_1");
    assert_eq!(weights[0].weights.sha256, digest);
    assert!(parse(br#"[{"path":"ggml-model.bin","size":20,"lfs":{"oid":"bad"}}]"#).is_none());
}
