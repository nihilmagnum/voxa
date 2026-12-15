use crate::application::{
    ApiKeys, CloudError, CloudProvider, ConnectionError, KeyAccount, KeySlot,
};
use futures_lite::future::BoxedLocal;
use gtk::gio;
use std::{
    io::Write,
    process::{Command, Stdio},
};

pub struct Keyring;

impl ApiKeys for Keyring {
    fn save(&self, account: KeyAccount, key: String) -> BoxedLocal<Result<(), ConnectionError>> {
        Box::pin(async move {
            gio::spawn_blocking(move || {
                if matches!(account, KeyAccount::Server(_)) {
                    super::cloud::Auth::bearer(&key).map_err(|_| ConnectionError::Access)?;
                }
                store(&account, &key).map_err(|_| ConnectionError::Credentials)
            })
            .await
            .unwrap_or(Err(ConnectionError::Credentials))
        })
    }

    fn remove(&self, account: KeyAccount) -> BoxedLocal<Result<(), ConnectionError>> {
        Box::pin(async move {
            gio::spawn_blocking(move || clear(&account))
                .await
                .unwrap_or(Err(CloudError::Keyring))
                .map_err(|_| ConnectionError::Removal)
        })
    }
}

fn secret_tool(action: &str, account: &KeyAccount) -> Command {
    let mut command = Command::new("/usr/bin/secret-tool");
    command.arg(action);
    if action == "store" {
        let label = match account {
            KeyAccount::Provider(provider) => provider.name(),
            KeyAccount::Server(server) => server.base_url.as_str(),
        };
        command.arg(format!("--label=Voxa · {label}"));
    }
    let id = match account {
        KeyAccount::Provider(CloudProvider::OpenAI) => "openai",
        KeyAccount::Provider(CloudProvider::Anthropic) => "anthropic",
        KeyAccount::Server(server) => match server.key_slot {
            KeySlot::Primary => "compatible",
            KeySlot::Alternate => "compatible-alternate",
        },
    };
    command.args(["application", "io.github.nihilmagnum.Voxa", "provider", id]);
    if let KeyAccount::Server(server) = account {
        command.args(["base-url", server.base_url.as_str()]);
    }
    command
}

pub(super) fn lookup(account: &KeyAccount) -> Result<Option<String>, CloudError> {
    let result = secret_tool("lookup", account)
        .output()
        .map_err(|_| CloudError::Keyring)?;
    if !result.status.success() {
        return if result.status.code() == Some(1) && result.stderr.is_empty() {
            Ok(None)
        } else {
            Err(CloudError::Keyring)
        };
    }
    let key = String::from_utf8(result.stdout).map_err(|_| CloudError::Keyring)?;
    Ok(Some(key.trim().to_owned()))
}

fn store(account: &KeyAccount, key: &str) -> Result<(), CloudError> {
    let mut child = secret_tool("store", account)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| CloudError::Keyring)?;
    let written = child.stdin.take().unwrap().write_all(key.as_bytes());
    let status = child.wait().map_err(|_| CloudError::Keyring)?;
    if written.is_err() || !status.success() {
        return Err(CloudError::Keyring);
    }
    Ok(())
}

fn clear(account: &KeyAccount) -> Result<(), CloudError> {
    let output = secret_tool("clear", account)
        .output()
        .map_err(|_| CloudError::Keyring)?;
    if !output.status.success() && lookup(account)?.is_some() {
        return Err(CloudError::Keyring);
    }
    Ok(())
}
