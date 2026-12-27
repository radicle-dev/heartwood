use alloc::{collections::BTreeMap, format, string::String};
use core::{fmt, ops::Deref};

use serde::{Deserialize, Deserializer, Serialize, de, de::MapAccess as _};
use serde_json::Value;
use serde_untagged::UntaggedEnumVisitor;

use super::Payload;

/// A payload as a JSON value, retaining explicit defaults, omitted metadata
/// fields and unknown application data. Use this when re-encoding a signed
/// document. Whitespace and other details of the original bytes are lost.
///
/// [`Self::decode`] produces a separate [`Payload`] with defaults applied.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct RawPayload {
    value: Value,
}

/// Deserialize a map of payloads, rejecting duplicate identifiers before
/// one payload can silently replace another. Use this with Serde's
/// `#[serde(deserialize_with = "radicle_payload::deserialize_map")]`.
pub fn deserialize_map<'de, D, K, V>(deserializer: D) -> Result<BTreeMap<K, V>, D::Error>
where
    D: Deserializer<'de>,
    K: Deserialize<'de> + Ord + fmt::Display,
    V: Deserialize<'de>,
{
    UntaggedEnumVisitor::new()
        .map(|mut map| {
            let mut fields = BTreeMap::new();
            while let Some(key) = map.next_key::<K>()? {
                if fields.contains_key(&key) {
                    return Err(de::Error::custom(format!("duplicate key `{key}`")));
                }
                fields.insert(key, map.next_value()?);
            }
            Ok(fields)
        })
        .deserialize(deserializer)
}

impl<'de> Deserialize<'de> for RawPayload {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Metadata(#[serde(deserialize_with = "deserialize_map")] BTreeMap<String, Value>);

        UntaggedEnumVisitor::new()
            .map(|mut map| {
                let mut fields = serde_json::Map::new();
                while let Some(key) = map.next_key::<String>()? {
                    let value = if key == "meta" {
                        if fields.contains_key("meta") {
                            return Err(de::Error::duplicate_field("meta"));
                        }
                        Value::Object(map.next_value::<Metadata>()?.0.into_iter().collect())
                    } else {
                        map.next_value()?
                    };
                    fields.insert(key, value);
                }
                Ok(Value::Object(fields))
            })
            .seq(|seq| seq.deserialize().map(Value::Array))
            .unit(|| Ok(Value::Null))
            .bool(|v| Ok(v.into()))
            .i64(|v| Ok(v.into()))
            .u64(|v| Ok(v.into()))
            .f64(|v| Ok(v.into()))
            .string(|v| Ok(v.into()))
            .deserialize(deserializer)
            .map(Self::from)
    }
}

impl RawPayload {
    /// Interpret the metadata and data without changing the stored JSON.
    /// This checks the metadata format. Use [`Payload::validate`] to check
    /// the payload against the formats supported by the reader.
    pub fn decode(&self) -> Result<Payload, serde_json::Error> {
        Payload::deserialize(&self.value)
    }

    /// Get a mutable reference to the JSON map, or `None` if the payload is not a map.
    pub fn as_object_mut(&mut self) -> Option<&mut serde_json::Map<String, Value>> {
        self.value.as_object_mut()
    }

    /// Return the original JSON value, including any metadata.
    #[must_use]
    pub fn into_inner(self) -> Value {
        self.value
    }
}

impl From<Value> for RawPayload {
    fn from(value: Value) -> Self {
        Self { value }
    }
}

impl Deref for RawPayload {
    type Target = Value;

    fn deref(&self) -> &Self::Target {
        &self.value
    }
}
