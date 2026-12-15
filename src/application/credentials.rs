use super::{CloudProvider, ServerKey};
use futures_lite::future::BoxedLocal;

pub enum KeyAccount {
    Server(ServerKey),
    Provider(CloudProvider),
}

#[derive(Debug, PartialEq, Eq)]
pub enum ConnectionError {
    Access,
    Credentials,
    Settings,
    Removal,
    Superseded,
}

pub trait ApiKeys {
    fn save(&self, account: KeyAccount, key: String) -> BoxedLocal<Result<(), ConnectionError>>;
    fn remove(&self, account: KeyAccount) -> BoxedLocal<Result<(), ConnectionError>>;
}
