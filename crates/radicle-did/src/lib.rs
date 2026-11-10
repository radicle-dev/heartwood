#![no_std]

//! Decentralized Identifier ([`Did`]) representation for the Radicle protocol,
//! using the `did:key` method over Ed25519 [`PublicKey`]s:
//!
//! ```text
//! did:key:MULTIBASE(base58-btc, MULTICODEC(public-key-type, raw-public-key-bytes))
//! ```
//!
//! # Feature Flags
//!
//! The only default feature is `std`.
//!
//! ## `std`
//!
//! Enabled by default, since most dependents use the standard library.
//! Enables `std` support in dependencies such as `thiserror` and `radicle-crypto`.
//!
//! ## `serde`
//!
//! [`Serialize`]: ::serde::ser::Serialize
//! [`Deserialize`]: ::serde::de::Deserialize
//!
//! Provides implementations of [`Serialize`] and [`Deserialize`].
//!
//! ## `schemars`
//!
//! [`JsonSchema`]: ::schemars::JsonSchema
//!
//! Provides an implementation of [`JsonSchema`].
//!
//! ## `qcheck`
//!
//! [`qcheck::Arbitrary`]: ::qcheck::Arbitrary
//!
//! Provides an implementation of [`qcheck::Arbitrary`].

extern crate alloc;

use alloc::borrow::ToOwned as _;
use alloc::format;
use alloc::string::{String, ToString as _};
use core::fmt;
use core::ops::Deref;
use core::str::FromStr;

use radicle_crypto::{PublicKey, PublicKeyError};
use thiserror::Error;

/// Prefix for `did:key:` Decentralized Identifiers.
pub const DID_PREFIX: &str = "did:key:";

#[derive(Error, Debug)]
pub enum DidError {
    #[error("invalid did: {0}")]
    Did(String),
    #[error("invalid public key: {0}")]
    PublicKey(#[from] PublicKeyError),
}

#[derive(PartialEq, Eq, PartialOrd, Ord, Hash, Clone, Copy)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(into = "String", try_from = "String")
)]
#[cfg_attr(
    feature = "schemars",
    derive(schemars::JsonSchema),
    schemars(
        description = "A Decentralized Identifier (DID) using the did:key method for an Ed25519 public key.",
        extend("examples" = [
            "did:key:z6MknSLrJoTcukLrE435hVNQT4JUhbvWLX4kUzqkEStBU8Vi",
            "did:key:z6MkrLMMsiPWUcNPHcRajuMi9mDfYckSoJyPwwnknocNYPm7",
        ]),
    )
)]
pub struct Did(PublicKey);

impl Did {
    /// Encode the identifier using the DID `key` method:
    ///
    /// `did:key:MULTIBASE(base58-btc, MULTICODEC(public-key-type, raw-public-key-bytes))`
    #[must_use]
    pub fn encode(&self) -> String {
        format!("{DID_PREFIX}{}", self.0.to_human())
    }

    pub fn decode(input: &str) -> Result<Self, DidError> {
        let key = input
            .strip_prefix(DID_PREFIX)
            .ok_or_else(|| DidError::Did(input.to_owned()))?;

        PublicKey::from_str(key).map(Did).map_err(DidError::from)
    }

    #[must_use]
    pub fn as_key(&self) -> &PublicKey {
        self.deref()
    }
}

impl From<&PublicKey> for Did {
    fn from(key: &PublicKey) -> Self {
        Self(*key)
    }
}

impl From<PublicKey> for Did {
    fn from(key: PublicKey) -> Self {
        (&key).into()
    }
}

impl From<Did> for PublicKey {
    fn from(Did(key): Did) -> Self {
        key
    }
}

impl From<Did> for String {
    fn from(other: Did) -> Self {
        other.encode()
    }
}

impl FromStr for Did {
    type Err = DidError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::decode(s)
    }
}

impl TryFrom<String> for Did {
    type Error = DidError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::decode(&value)
    }
}

impl fmt::Display for Did {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.encode())
    }
}

impl fmt::Debug for Did {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Did({:?})", self.to_string())
    }
}

impl Deref for Did {
    type Target = PublicKey;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[cfg(feature = "qcheck")]
impl qcheck::Arbitrary for Did {
    fn arbitrary(g: &mut qcheck::Gen) -> Self {
        Self::from(PublicKey::arbitrary(g))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod test {
    use super::*;

    #[test]
    fn did_encode_decode() {
        let input = "did:key:z6MkhaXgBZDvotDkL5257faiztiGiC2QtKLGpbnnEGta2doK";
        let Did(key) = Did::decode(input).unwrap();

        assert_eq!(Did::from(key).encode(), input);
    }

    #[test]
    fn did_vectors() {
        Did::decode("did:key:z6MkiTBz1ymuepAQ4HEHYSF1H8quG5GLVVQR3djdX3mDooWp").unwrap();
        Did::decode("did:key:z6MkjchhfUsD6mmvni8mCdXHw216Xrm9bQe2mBH1P5RDjVJG").unwrap();
        Did::decode("did:key:z6MknGc3ocHs3zdPiJbnaaqDi58NGb4pk1Sp9WxWufuXSdxf").unwrap();
        assert!(Did::decode("not-a-did").is_err());
    }

    #[cfg(feature = "serde")]
    #[test]
    fn did_serde_roundtrip() {
        let input = "did:key:z6MkhaXgBZDvotDkL5257faiztiGiC2QtKLGpbnnEGta2doK";
        let did = Did::decode(input).unwrap();
        let json = serde_json::to_string(&did).unwrap();
        assert_eq!(json, format!("{input:?}"));
        let decoded: Did = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, did);
    }
}
