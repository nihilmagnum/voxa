use crate::application::{
    ApiKeys, CloudError, CloudProvider, ConnectionError, KeyAccount, KeySlot,
};
use futures_lite::future::BoxedLocal;
use gtk::{gio, glib};
use std::{
    io::Write,
    iter,
    process::{Command, Stdio},
    time::Instant,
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

pub(super) fn lookup(
    account: &KeyAccount,
    deadline: Option<Instant>,
) -> Result<Option<String>, CloudError> {
    let command = secret_tool("lookup", account);
    let args: Vec<_> = iter::once(command.get_program())
        .chain(command.get_args())
        .collect();
    let process = gio::Subprocess::newv(
        &args,
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_PIPE,
    )
    .map_err(|_| CloudError::Keyring)?;
    let (stdout, stderr) = match deadline {
        Some(deadline) => glib::MainContext::new().block_on(async {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let mut output = process.communicate_utf8_future(None);
            match glib::future_with_timeout(remaining, &mut output).await {
                Ok(result) => Ok(result),
                Err(_) => {
                    process.force_exit();
                    let _ = output.await;
                    Err(CloudError::Timeout)
                }
            }
        })?,
        None => process.communicate_utf8(None, gio::Cancellable::NONE),
    }
    .map_err(|_| CloudError::Keyring)?;
    if !process.is_successful() {
        return if process.has_exited()
            && process.exit_status() == 1
            && stderr.is_none_or(|s| s.is_empty())
        {
            Ok(None)
        } else {
            Err(CloudError::Keyring)
        };
    }
    let key = stdout.ok_or(CloudError::Keyring)?;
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
    if !output.status.success() && lookup(account, None)?.is_some() {
        return Err(CloudError::Keyring);
    }
    Ok(())
}
