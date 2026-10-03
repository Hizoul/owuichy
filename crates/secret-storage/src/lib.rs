use keyring::{Entry, Error as KeyringError};
use std::fmt;
use thiserror::Error;
use uuid::Uuid;
use zeroize::Zeroizing;

const SERVICE_NAME: &str = "org.omarchy.owui";

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct CredentialId(pub Uuid);

impl CredentialId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
}

impl Default for CredentialId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for CredentialId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        std::fmt::Display::fmt(&self.0, formatter)
    }
}

pub struct SecretValue(Zeroizing<String>);

impl SecretValue {
    pub fn new(value: impl Into<String>) -> Self {
        Self(Zeroizing::new(value.into()))
    }

    pub fn expose_secret(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Debug for SecretValue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SecretValue([REDACTED])")
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct KeyringSecretStore;

impl KeyringSecretStore {
    pub fn store(&self, id: CredentialId, secret: &SecretValue) -> Result<(), SecretStorageError> {
        self.entry(id)?.set_password(secret.expose_secret())?;
        Ok(())
    }

    pub fn retrieve(&self, id: CredentialId) -> Result<Option<SecretValue>, SecretStorageError> {
        match self.entry(id)?.get_password() {
            Ok(value) => Ok(Some(SecretValue::new(value))),
            Err(KeyringError::NoEntry) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    pub fn delete(&self, id: CredentialId) -> Result<(), SecretStorageError> {
        match self.entry(id)?.delete_credential() {
            Ok(()) | Err(KeyringError::NoEntry) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    fn entry(&self, id: CredentialId) -> Result<Entry, SecretStorageError> {
        Ok(Entry::new(SERVICE_NAME, &id.to_string())?)
    }
}

#[derive(Debug, Error)]
pub enum SecretStorageError {
    #[error(transparent)]
    Keyring(#[from] KeyringError),
}
