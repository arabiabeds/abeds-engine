//! The type of a stored password hash.

use std::fmt;

use laravel::prelude::Newtype;

/// A stored password hash, which never shows up in a log line: `Debug` hides it, also inside the
/// rows that hold one. [`expose`](Self::expose) marks the places that read it.
#[derive(Clone, PartialEq, Eq, Newtype)]
pub struct PasswordHash(String);

impl PasswordHash {
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl From<String> for PasswordHash {
    fn from(hash: String) -> Self {
        Self(hash)
    }
}

impl fmt::Debug for PasswordHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[password hash]")
    }
}
