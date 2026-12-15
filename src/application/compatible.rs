use serde::{Deserialize, Serialize};
use url::{Host, Url};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ApiBase(Url);

impl TryFrom<String> for ApiBase {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let value = value.trim();
        let invalid = "Invalid API base URL";
        let mut url = Url::parse(value).map_err(|_| invalid)?;
        if !matches!(url.scheme(), "http" | "https")
            || !value[url.scheme().len()..].starts_with("://")
            || value.contains('\\')
            || value.chars().any(|c| c.is_whitespace() || c.is_control())
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(invalid);
        }
        if url.path().len() > 1 && url.path().ends_with('/') {
            let path = url.path().trim_end_matches('/').to_owned();
            url.set_path(&path);
        }
        Ok(Self(url))
    }
}

impl From<ApiBase> for String {
    fn from(base: ApiBase) -> Self {
        base.as_str().to_owned()
    }
}

impl ApiBase {
    pub fn as_str(&self) -> &str {
        self.0.as_str().trim_end_matches('/')
    }

    pub fn is_https(&self) -> bool {
        self.0.scheme() == "https"
    }

    pub(crate) fn is_loopback(&self) -> bool {
        match self.0.host() {
            Some(Host::Domain(host)) => {
                let host = host.trim_end_matches('.');
                host == "localhost" || host.ends_with(".localhost")
            }
            Some(Host::Ipv4(ip)) => ip.is_loopback(),
            Some(Host::Ipv6(ip)) => {
                ip.is_loopback() || ip.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
            }
            None => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct ServerModelId(String);

impl TryFrom<String> for ServerModelId {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value).ok_or("Missing model ID")
    }
}

impl ServerModelId {
    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim();
        (!value.is_empty()).then(|| Self(value.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompatibleEditor {
    pub base_url: ApiBase,
    pub model: ServerModelId,
    pub has_key: bool,
    #[serde(default, skip_serializing_if = "KeySlot::is_primary")]
    pub(crate) key_slot: KeySlot,
}

// Ключ активной модели должен оставаться доступным до сохранения настроек.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum KeySlot {
    #[default]
    Primary,
    Alternate,
}

impl KeySlot {
    fn is_primary(&self) -> bool {
        *self == Self::Primary
    }

    fn other(self) -> Self {
        match self {
            Self::Primary => Self::Alternate,
            Self::Alternate => Self::Primary,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerKey {
    pub(crate) base_url: ApiBase,
    pub(crate) key_slot: KeySlot,
}

impl CompatibleEditor {
    pub(super) fn select(
        base_url: ApiBase,
        model: ServerModelId,
        new_key: bool,
        saved: Option<&Self>,
    ) -> Self {
        let current = Self::key_for(saved, &base_url);
        let key_slot = match &current {
            Some(server) if new_key => server.key_slot.other(),
            Some(server) => server.key_slot,
            None => KeySlot::Primary,
        };
        Self {
            base_url,
            model,
            has_key: new_key || current.is_some(),
            key_slot,
        }
    }

    pub(crate) fn key_for(saved: Option<&Self>, base: &ApiBase) -> Option<ServerKey> {
        saved
            .filter(|server| server.base_url == *base)
            .and_then(Self::key)
    }

    pub(crate) fn key(&self) -> Option<ServerKey> {
        self.has_key.then(|| ServerKey {
            base_url: self.base_url.clone(),
            key_slot: self.key_slot,
        })
    }
}

#[test]
fn server_model_ids_cannot_be_blank_in_saved_settings() {
    assert!(serde_json::from_str::<ServerModelId>(r#""   ""#).is_err());
}

#[test]
fn loopback_addresses_bypass_proxies() {
    for host in ["localhost.", "127.1", "[::1]", "[::ffff:127.0.0.1]"] {
        let base = ApiBase::try_from(format!("http://{host}:11434/v1")).unwrap();
        assert!(base.is_loopback());
    }
    let remote = ApiBase::try_from("https://localhost.example.org/v1".to_owned()).unwrap();
    assert!(!remote.is_loopback());
}

#[test]
fn server_settings_cannot_embed_credentials_or_query_parameters() {
    for url in [
        "https://user:password@example.org/v1",
        "https://example.org/v1?key=value",
        "file:///tmp/models",
    ] {
        assert!(ApiBase::try_from(url.to_owned()).is_err());
    }
}
