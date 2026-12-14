use crate::application::{Model, ModelError, ModelId};
use gtk::glib::{self, Checksum, ChecksumType};
use rustix::fs::{AtFlags, CWD, Mode, OFlags, linkat, open};
use std::{
    fs::{self, File},
    io::{Read, Write},
    os::fd::AsRawFd,
    path::PathBuf,
    time::Duration,
};

struct Weights {
    id: &'static str,
    bytes: u64,
    sha256: &'static str,
}

const CATALOG: &[Weights] = &[
    Weights {
        id: "tiny",
        bytes: 77_691_713,
        sha256: "be07e048e1e599ad46341c8d2a135645097a538221678b7acdd1b1919c6e1b21",
    },
    Weights {
        id: "base",
        bytes: 147_951_465,
        sha256: "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe",
    },
    Weights {
        id: "small",
        bytes: 487_601_967,
        sha256: "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b",
    },
    Weights {
        id: "medium",
        bytes: 1_533_763_059,
        sha256: "6c14d5adee5f86394037b4e4e8b59f1673b6cee10e3cf0b11bbdbee79c156208",
    },
    Weights {
        id: "large-v3-turbo",
        bytes: 1_624_555_275,
        sha256: "1fc70f774d38eb169993ac391eea357ef47c88757ef72ee5943879b7e8e2bc69",
    },
    Weights {
        id: "large-v3",
        bytes: 3_095_033_483,
        sha256: "64d182b440b98d5203c4f9bd541544d84c605196c4f7b845dfa11fb23594d1e2",
    },
];

impl Weights {
    fn filename(&self) -> String {
        format!("ggml-{}.bin", self.id)
    }

    fn path(&self) -> PathBuf {
        glib::user_data_dir().join("voxa").join(self.filename())
    }

    fn install(
        &self,
        mut source: impl Read,
        mut progress: impl FnMut(u64, u64) -> Result<(), ModelError>,
    ) -> Result<(), ModelError> {
        let path = self.path();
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
            file.write_all(&buffer[..count])
                .map_err(|_| ModelError::Storage)?;
            hash.update(&buffer[..count]);
            progress(written, self.bytes)?;
        }
        if written != self.bytes || hash.string().as_deref() != Some(self.sha256) {
            return Err(ModelError::Checksum);
        }
        file.sync_all().map_err(|_| ModelError::Storage)?;
        progress(written, self.bytes)?;
        let source = format!("/proc/self/fd/{}", file.as_raw_fd());
        linkat(CWD, source, CWD, path, AtFlags::SYMLINK_FOLLOW).map_err(|_| ModelError::Storage)
    }
}

pub(super) fn known(id: &str) -> bool {
    CATALOG.iter().any(|weights| weights.id == id)
}

pub(super) fn path(id: &str) -> Option<String> {
    let weights = CATALOG.iter().find(|weights| weights.id == id)?;
    let path = weights.path();
    if !path.is_file() {
        return None;
    }
    path.into_os_string().into_string().ok()
}

pub(super) fn list() -> Vec<Model> {
    CATALOG
        .iter()
        .map(|weights| Model {
            id: ModelId::Whisper(weights.id),
            bytes: weights.bytes,
            installed: weights.path().is_file(),
        })
        .collect()
}

pub(super) fn download(
    id: &str,
    progress: impl FnMut(u64, u64) -> Result<(), ModelError>,
) -> Result<(), ModelError> {
    let weights = CATALOG
        .iter()
        .find(|weights| weights.id == id)
        .ok_or(ModelError::Download)?;
    let url = format!(
        "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/{}",
        weights.filename()
    );
    let mut response = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_per_read(Some(Duration::from_secs(60)))
        .build()
        .new_agent()
        .get(url)
        .call()
        .map_err(|_| ModelError::Download)?;
    weights.install(response.body_mut().as_reader(), progress)
}
