mod hub;

use super::catalog::{self, Source};
use crate::application::{
    GgufId, LanguageCode, Model, ModelCatalog, ModelError, ModelId, SpeechInfo, SpeechLanguage,
    SpeechModel, SpeechWeights, WhisperId,
};
use gtk::glib::{self, Checksum, ChecksumType};
use rustix::fs::{AtFlags, CWD, Mode, OFlags, linkat, open};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    fs::{self, File},
    io::{Read, Write},
    os::fd::AsRawFd,
    path::{Path, PathBuf},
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
    fetch_pages::<HubFile>(&format!(
        "https://huggingface.co/api/models/{WHISPER_REPOSITORY}/tree/main?expand=true"
    ))
}

fn fetch_pages<T: DeserializeOwned + Serialize>(first: &str) -> Option<Vec<u8>> {
    let endpoint = first.split_once('?')?.0;
    let client = catalog::client();
    let mut url = first.to_owned();
    let mut remaining = catalog::MAX_BYTES;
    let mut entries = Vec::new();
    loop {
        let mut response = client.get(&url).call().ok()?;
        let bytes = response
            .body_mut()
            .with_config()
            .limit(remaining)
            .read_to_vec()
            .ok()?;
        remaining = remaining.checked_sub(bytes.len() as u64)?;
        let page: Vec<T> = serde_json::from_slice(&bytes).ok()?;
        if page.is_empty() {
            return None;
        }
        entries.extend(page);
        let Some(link) = response.headers().get("link") else {
            break;
        };
        let next = link
            .to_str()
            .ok()?
            .strip_prefix('<')?
            .strip_suffix(">; rel=\"next\"")?;
        if next.split_once('?')?.0 != endpoint || next == url {
            return None;
        }
        url = next.to_owned();
    }
    serde_json::to_vec(&entries).ok()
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
        weights.push(WhisperFile {
            id,
            weights: Weights::new(file.size, file.lfs?.oid)?,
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

fn gguf_path(id: &GgufId) -> PathBuf {
    if id.repository().is_some() {
        directory().join("gguf").join(id.as_str())
    } else {
        directory().join(id.filename())
    }
}

const WHISPER_REPOSITORY: &str = "ggerganov/whisper.cpp";

fn whisper_filename(id: &WhisperId) -> String {
    format!("ggml-{}.bin", id.as_str())
}

impl Weights {
    fn new(bytes: u64, sha256: String) -> Option<Self> {
        if bytes == 0 || sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        Some(Self {
            bytes,
            sha256: sha256.to_ascii_lowercase(),
        })
    }

    fn install(
        &self,
        source: impl Read,
        path: &Path,
        metadata: Option<&[u8]>,
        mut progress: impl FnMut(u64, u64) -> Result<(), ModelError>,
    ) -> Result<(), ModelError> {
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
        // Модель появляется в каталоге в момент публикации файла весов.
        if let Some(metadata) = metadata {
            if path.try_exists().map_err(|_| ModelError::Storage)? {
                return Err(ModelError::Storage);
            }
            glib::file_set_contents(path.with_extension("json"), metadata)
                .map_err(|_| ModelError::Storage)?;
        }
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
    let installed_path = |path: PathBuf| {
        if !path.is_file() {
            return None;
        }
        path.into_os_string().into_string().ok()
    };
    match model {
        SpeechModel::Gguf(id) => installed_path(gguf_path(id)).map(SpeechWeights::Gguf),
        SpeechModel::Whisper(id) => {
            installed_path(directory().join(whisper_filename(id))).map(SpeechWeights::Whisper)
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

fn entries(path: impl AsRef<Path>) -> impl Iterator<Item = fs::DirEntry> {
    fs::read_dir(path).into_iter().flatten().flatten()
}

fn subdirectories(path: impl AsRef<Path>) -> impl Iterator<Item = PathBuf> {
    entries(path)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
}

fn installed(root: &Path) -> Vec<Model> {
    let gguf = root.join("gguf");
    let mut models = Vec::new();
    for entry in entries(root) {
        let name = entry.file_name();
        let Some(filename) = name.to_str() else {
            continue;
        };
        let speech = whisper_id(filename)
            .map(SpeechModel::Whisper)
            .or_else(|| GgufId::parse(filename).map(SpeechModel::Gguf));
        if let Some(model) = speech.and_then(|id| local_model(id, &entry.path())) {
            models.push(model);
        }
    }
    let files = subdirectories(&gguf)
        .flat_map(subdirectories)
        .flat_map(entries);
    models.extend(files.filter_map(|entry| {
        let path = entry.path();
        let id = GgufId::parse(path.strip_prefix(&gguf).ok()?.to_str()?)?;
        local_model(SpeechModel::Gguf(id), &path)
    }));
    models
}

fn local_model(speech: SpeechModel, path: &Path) -> Option<Model> {
    let file = path.metadata().ok().filter(|file| file.is_file())?;
    let speech_info = match &speech {
        SpeechModel::Gguf(id) => id.repository().map(|repo| {
            let metadata = fs::read(path.with_extension("json"))
                .ok()
                .and_then(|bytes| serde_json::from_slice::<hub::Metadata>(&bytes).ok());
            SpeechInfo {
                repository: repo.into(),
                benchmark_repository: None,
                rank: None,
                languages: metadata.map(|m| m.languages).unwrap_or_default(),
            }
        }),
        SpeechModel::Whisper(_) => None,
    };
    Some(Model {
        id: ModelId::Speech(speech),
        bytes: file.len(),
        installed: true,
        family_updated_at: None,
        speech_info,
    })
}

pub(super) fn list(preview: &dyn Fn(Vec<Model>)) -> ModelCatalog {
    let local = installed(&directory());
    let whisper = source();
    let hub = hub::source();
    let mut files = whisper.snapshot();
    let mut releases = hub.snapshot();
    if !files.fresh || !releases.fresh {
        preview(merge(&local, &files.entries, &releases.entries));
        std::thread::scope(|scope| {
            scope.spawn(|| files.refresh());
            releases.refresh();
        });
    }
    let state = catalog::state(
        files.fresh && releases.fresh,
        files.entries.is_empty() && releases.entries.is_empty(),
    );
    ModelCatalog {
        models: merge(&local, &files.entries, &releases.entries),
        state,
    }
}

fn merge(local: &[Model], weights: &[WhisperFile], releases: &[hub::Release]) -> Vec<Model> {
    let mut models = local.to_vec();
    for w in weights {
        if !local.iter().any(|m| m.name() == w.id.as_str()) {
            models.push(Model {
                id: ModelId::Speech(SpeechModel::Whisper(w.id.clone())),
                bytes: w.weights.bytes,
                installed: false,
                family_updated_at: None,
                speech_info: None,
            });
        }
    }
    for model in &mut models {
        let ModelId::Speech(SpeechModel::Whisper(whisper)) = &model.id else {
            continue;
        };
        let id = whisper.as_str();
        let base = id.split_once("-q").map_or(id, |(base, _)| base);
        model.speech_info = Some(whisper_info(base, releases));
        model.family_updated_at = weights
            .iter()
            .find(|w| w.id.as_str() == base)
            .or_else(|| weights.iter().find(|w| w.id.as_str() == id))
            .and_then(|w| w.updated_at);
    }
    for (index, release) in releases.iter().enumerate() {
        let rank = index + 1;
        if let Some(model) = models[..local.len()]
            .iter_mut()
            .find(|m| m.name() == release.id.as_str() || release.is_legacy_install(m.name()))
        {
            if let Some(info) = &mut model.speech_info {
                info.rank = Some(rank);
            } else {
                model.speech_info = Some(release.info(rank));
            }
            continue;
        }
        models.push(Model {
            id: ModelId::Speech(SpeechModel::Gguf(release.id.clone())),
            bytes: release.bytes,
            installed: false,
            family_updated_at: None,
            speech_info: Some(release.info(rank)),
        });
    }
    models.sort_by(|a, b| a.name().cmp(b.name()));
    models
}

fn whisper_info(base: &str, releases: &[hub::Release]) -> SpeechInfo {
    let reference = releases
        .iter()
        .filter(|r| r.whisper_base.as_deref() == Some(base))
        .min_by_key(|r| std::cmp::Reverse(r.score_count()));
    let languages = (0..=whisper_rs::get_lang_max_id())
        .filter_map(whisper_rs::get_lang_str)
        .filter(|code| *code != "yue" || base.starts_with("large-v3"))
        .filter_map(LanguageCode::parse)
        .map(|code| SpeechLanguage {
            error_rate: reference.and_then(|r| {
                r.metadata
                    .languages
                    .iter()
                    .find(|lang| lang.code == code)?
                    .error_rate
            }),
            code,
        })
        .collect();
    SpeechInfo {
        repository: WHISPER_REPOSITORY.into(),
        benchmark_repository: reference.map(|r| r.repository().to_owned()),
        rank: None,
        languages,
    }
}

pub(super) fn download(
    model: &SpeechModel,
    progress: impl FnMut(u64, u64) -> Result<(), ModelError>,
) -> Result<(), ModelError> {
    match model {
        SpeechModel::Gguf(id) => hub::source()
            .cached()
            .into_iter()
            .find(|r| &r.id == id)
            .ok_or(ModelError::Download)?
            .install(progress),
        SpeechModel::Whisper(id) => {
            let file = source()
                .cached()
                .into_iter()
                .find(|file| &file.id == id)
                .ok_or(ModelError::Download)?;
            let filename = whisper_filename(id);
            let source = fetch_model(WHISPER_REPOSITORY, "main", &filename)?;
            file.weights
                .install(source, &directory().join(&filename), None, progress)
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
        models: merge(&[], &weights, &[]),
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
