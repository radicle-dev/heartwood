#![no_std]

//! Versioned JSON payloads for identity documents and collaborative objects.
//!
//! A payload is encoded as its data, with an optional top-level `meta` field
//! on JSON objects. [`Payload`] omits default metadata when serializing. Trying to
//! attach non-default metadata to any other JSON value is an error.
//!
//! Store [`RawPayload`] when the JSON structure must survive a round trip.
//! For example, `{"meta":{"version":0}}` decodes to the same [`Payload`] as
//! `{}`, but the two [`RawPayload`] values remain distinct.
//!
//! Readers can inspect [`Meta`] before decoding the data into an application
//! type. The enclosing document decides which payloads and versions it supports.
//!
//! ```
//! use radicle_payload::Payload;
//! use serde_json::json;
//!
//! let payload: Payload = serde_json::from_value(json!({
//!     "meta": { "version": 1, "mandatory": true },
//!     "name": "example"
//! }))?;
//! assert_eq!(payload.meta.version, 1);
//! assert!(payload.meta.mandatory);
//! assert_eq!(payload.data, json!({ "name": "example" }));
//! # Ok::<(), serde_json::Error>(())
//! ```

extern crate alloc;

mod raw;

pub use raw::{RawPayload, deserialize_map};

use alloc::borrow::ToOwned as _;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::IntoDeserializer, ser};
use serde_json::Value;
use serde_untagged::UntaggedEnumVisitor;

/// Instructions for interpreting a payload. Omitted fields take their defaults.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Meta {
    /// Version of this payload's format, independent of the enclosing document.
    /// Unversioned payloads have version zero.
    pub version: u32,
    /// If true, readers must reject the enclosing document or operation if
    /// they cannot process this payload at the specified version.
    pub mandatory: bool,
}

/// Data and its metadata. The top-level key `meta` is reserved for [`Meta`].
///
/// Use `Payload` for arbitrary JSON or `Payload<T>` for a known type.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Payload<T = Value> {
    /// Processing instructions for this payload.
    pub meta: Meta,
    /// The payload value with the top-level `meta` field removed.
    pub data: T,
}

/// A read-only check for one payload format. The enclosing document
/// supplies the context, for example its delegates.
pub struct Validator<E, C = ()> {
    pub id: &'static str,
    pub version: u32,
    pub validate: fn(&Payload, &C) -> Result<(), E>,
}

/// Why a payload could not be accepted.
#[derive(Debug, thiserror::Error)]
pub enum ValidationError<E> {
    #[error("unsupported mandatory payload version {0}")]
    Unsupported(u32),
    #[error(transparent)]
    Invalid(E),
}

impl Payload {
    /// Validate a supported payload even when it is optional. Unknown
    /// identifiers and versions are only accepted for optional payloads.
    pub fn validate<E, C>(
        &self,
        id: &str,
        validators: &[Validator<E, C>],
        context: &C,
    ) -> Result<(), ValidationError<E>> {
        match validators
            .iter()
            .find(|v| v.id == id && v.version == self.meta.version)
        {
            Some(v) => (v.validate)(self, context).map_err(ValidationError::Invalid),
            None if self.meta.mandatory => Err(ValidationError::Unsupported(self.meta.version)),
            None => Ok(()),
        }
    }
}

impl<T> From<T> for Payload<T> {
    fn from(data: T) -> Self {
        Self {
            meta: Meta::default(),
            data,
        }
    }
}

impl<T: Serialize> Serialize for Payload<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut data = serde_json::to_value(&self.data).map_err(ser::Error::custom)?;
        if let Value::Object(fields) = &data
            && fields.contains_key("meta")
        {
            return Err(ser::Error::custom(
                "payload data contains reserved key 'meta'",
            ));
        }
        if self.meta != Meta::default() {
            let fields = data.as_object_mut().ok_or_else(|| {
                ser::Error::custom("only JSON objects can carry payload metadata")
            })?;
            let meta = serde_json::to_value(self.meta).map_err(ser::Error::custom)?;
            fields.insert("meta".to_owned(), meta);
        }
        data.serialize(serializer)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Payload<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // Decode metadata directly so duplicate fields are detected before
        // they can be collapsed into a JSON map.
        #[derive(Deserialize)]
        struct Object<T> {
            #[serde(default, deserialize_with = "deserialize_meta")]
            meta: Meta,
            #[serde(flatten)]
            data: T,
        }

        fn deserialize_meta<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Meta, D::Error> {
            UntaggedEnumVisitor::new()
                .map(|map| map.deserialize())
                .deserialize(deserializer)
        }

        UntaggedEnumVisitor::new()
            .map(|map| {
                let Object { meta, data } = map.deserialize()?;
                Ok(Self { meta, data })
            })
            .seq(|seq| seq.deserialize::<T>().map(Self::from))
            .unit(|| T::deserialize(().into_deserializer()).map(Self::from))
            .bool(|v| T::deserialize(v.into_deserializer()).map(Self::from))
            .i64(|v| T::deserialize(v.into_deserializer()).map(Self::from))
            .u64(|v| T::deserialize(v.into_deserializer()).map(Self::from))
            .f64(|v| T::deserialize(v.into_deserializer()).map(Self::from))
            .string(|v| T::deserialize(v.into_deserializer()).map(Self::from))
            .deserialize(deserializer)
    }
}

#[cfg(test)]
mod tests;
