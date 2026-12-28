//! Sealed supplier state and stored secrets: AES-256-GCM in the Go service's byte layout.
//!
//! Both services read each other's rows while they run side by side, so the layout is fixed:
//! `nonce (12) || ciphertext || tag (16)`, no associated data. Stored secrets keep the nonce in its
//! own column.
//!
//! The layout outlives a deploy: cancelling a booking can mean opening a state sealed long before.
//! Another layout or a lost key makes every stored value unreadable.

use aes_gcm::aead::{Aead as _, Generate as _};
use aes_gcm::{Aes256Gcm, KeyInit as _, Nonce};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

const NONCE_LEN: usize = 12;

/// Why a value could not be sealed or opened. No message carries the key or the value.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum SealError {
    #[error("the sealing key must be 32 bytes in base64")]
    Key,
    #[error("the sealed value is shorter than its nonce")]
    TooShort,
    #[error("the value was not sealed with this key, or it was changed")]
    Open,
}

/// The key shared by both services (`SUPPLIER_CREDENTIALS_KEY`). It covers supplier secrets, issued
/// partner keys and the bodies of the session log.
#[derive(Clone)]
pub struct Sealer(Aes256Gcm);

impl Sealer {
    /// Takes exactly 32 bytes in padded base64. Space around the text is dropped.
    pub fn new(base64_key: &str) -> Result<Self, SealError> {
        let key = STANDARD.decode(base64_key.trim()).map_err(|_| SealError::Key)?;
        Aes256Gcm::new_from_slice(&key).map(Self).map_err(|_| SealError::Key)
    }

    #[must_use]
    pub fn seal(&self, plain: &[u8]) -> Vec<u8> {
        let (nonce, ciphertext) = self.seal_parts(plain);
        [nonce.as_slice(), &ciphertext].concat()
    }

    /// The reverse of [`seal`](Self::seal). A changed byte is an error, never another text.
    pub fn open(&self, sealed: &[u8]) -> Result<Vec<u8>, SealError> {
        let (nonce, ciphertext) = sealed.split_at_checked(NONCE_LEN).ok_or(SealError::TooShort)?;
        self.open_parts(nonce, ciphertext)
    }

    /// Seals with the nonce kept apart, as the secret tables store it.
    ///
    /// Every call draws a new random nonce. GCM is broken for both values once two of them share a
    /// nonce under one key.
    #[must_use]
    pub fn seal_parts(&self, plain: &[u8]) -> (Vec<u8>, Vec<u8>) {
        let nonce = Nonce::generate();
        let ciphertext = self
            .0
            .encrypt(&nonce, plain)
            .expect("supplier state is far below the cipher's 64 GiB limit");
        (nonce.to_vec(), ciphertext)
    }

    pub fn open_parts(&self, nonce: &[u8], ciphertext: &[u8]) -> Result<Vec<u8>, SealError> {
        let nonce = Nonce::try_from(nonce).map_err(|_| SealError::TooShort)?;
        self.0.decrypt(&nonce, ciphertext).map_err(|_| SealError::Open)
    }
}
