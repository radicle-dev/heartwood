//! Metadata stored in each COB operation's tree.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use radicle_payload::{Meta, Payload, RawPayload, Validator};
use serde::{Deserialize, Deserializer, Serialize, de};
use serde_json::{Value, json};

use crate::{TypeName, Version};

const SIGNATURES: &str = "dev.radicle.operationSignatures";
const VERSION: u32 = 0;
static SIGNATURES_ID: LazyLock<TypeName> =
    LazyLock::new(|| SIGNATURES.parse().expect("valid payload identifier"));

#[derive(Clone, Debug, Hash, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    /// The name given to the type of collaborative object.
    #[serde(alias = "typename")] // Deprecated name for compatibility reasons.
    pub type_name: TypeName,
    /// Version number.
    #[serde(default)]
    pub version: Version,
    /// Extensions specific to this operation.
    #[serde(
        default,
        deserialize_with = "deserialize_payload",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    payload: BTreeMap<TypeName, RawPayload>,
}

impl Manifest {
    /// Create a manifest for a single signature over the tree or commit.
    #[must_use]
    pub fn new(type_name: TypeName, version: Version) -> Self {
        Self {
            type_name,
            version,
            payload: BTreeMap::new(),
        }
    }

    /// The original payload values, including optional extensions.
    #[must_use]
    pub fn payload(&self) -> &BTreeMap<TypeName, RawPayload> {
        &self.payload
    }

    /// Bind both signatures to the tree before signing the operation.
    #[must_use]
    pub fn with_dual_signatures(mut self) -> Self {
        let payload = Payload {
            meta: Meta {
                version: VERSION,
                mandatory: true,
            },
            data: &*DUAL,
        };
        let value = serde_json::to_value(payload).expect("signature declarations are JSON objects");
        self.payload.insert(SIGNATURES_ID.clone(), value.into());
        self
    }

    /// Without a declaration exactly one signature is permitted, covering
    /// either the tree or the commit. Both signatures cover the manifest.
    #[must_use]
    pub fn requires_dual_signatures(&self) -> bool {
        self.payload.contains_key(&SIGNATURES_ID)
    }
}

// Version zero supports only this ordered pair. Legacy COB readers keep
// the last signature per key.
static DUAL: LazyLock<Value> = LazyLock::new(|| {
    json!({
        "signatures": [
            { "scope": "commit", "signer": "author" },
            { "scope": "tree", "signer": "author" }
        ]
    })
});

const VALIDATORS: &[Validator<&str>] = &[Validator {
    id: SIGNATURES,
    version: VERSION,
    validate: |payload, ()| {
        if payload.data != *DUAL {
            return Err("invalid operation signature layout");
        }
        Ok(())
    },
}];

fn deserialize_payload<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<TypeName, RawPayload>, D::Error> {
    let payloads = radicle_payload::deserialize_map::<_, TypeName, RawPayload>(deserializer)?;
    for (id, raw) in &payloads {
        let payload = raw.decode().map_err(de::Error::custom)?;
        if id.as_str() == SIGNATURES && !payload.meta.mandatory {
            return Err(de::Error::custom("operation signatures must be mandatory"));
        }
        payload
            .validate(id.as_str(), VALIDATORS, &())
            .map_err(|err| de::Error::custom(format!("payload '{id}': {err}")))?;
    }
    Ok(payloads)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::{from_value, to_value};

    #[test]
    fn signatures_are_per_operation() {
        let manifest = Manifest::new("com.example.foo".parse().unwrap(), Version::default());
        assert_eq!(
            to_value(&manifest).unwrap(),
            json!({"typeName": "com.example.foo", "version": 1})
        );
        let dual = manifest.with_dual_signatures();
        let value = json!({
            "typeName": "com.example.foo",
            "version": 1,
            "payload": {
                "dev.radicle.operationSignatures": {
                    "meta": {"version": 0, "mandatory": true},
                    "signatures": [
                        {"scope": "commit", "signer": "author"},
                        {"scope": "tree", "signer": "author"}
                    ]
                }
            }
        });
        assert_eq!(to_value(&dual).unwrap(), value);
        assert_eq!(from_value::<Manifest>(value).unwrap(), dual);
    }

    #[test]
    fn reject_invalid_signature_declarations() {
        let declaration = |meta: Value, signatures: Value| {
            from_value::<Manifest>(json!({
                "typeName": "com.example.foo",
                "payload": { (SIGNATURES): { "meta": meta, "signatures": signatures } }
            }))
        };
        let commit = json!({"scope": "commit", "signer": "author"});
        let tree = json!({"scope": "tree", "signer": "author"});
        let dual = json!([commit, tree]);
        let mandatory = json!({"mandatory": true});
        assert!(declaration(mandatory.clone(), dual.clone()).is_ok());
        assert!(declaration(json!({"mandatory": false}), dual.clone()).is_err());
        assert!(declaration(json!({"mandatory": true, "version": 1}), dual).is_err());
        for signatures in [
            json!([]),
            json!([tree]),
            json!([tree, commit]),
            json!([commit, commit]),
            json!([commit, tree, tree]),
            json!([commit, {"scope": "tree", "signer": "other"}]),
        ] {
            assert!(declaration(mandatory.clone(), signatures).is_err());
        }
    }

    #[test]
    fn preserve_unknown_optional_payloads_and_reject_mandatory_ones() {
        let manifest = |mandatory| {
            json!({
                "typeName": "com.example.foo",
                "version": 1,
                "payload": {"com.example.bar": {"meta": {"mandatory": mandatory}, "items": [1]}}
            })
        };
        let optional: Manifest = from_value(manifest(false)).unwrap();
        assert!(!optional.requires_dual_signatures());
        assert_eq!(to_value(optional).unwrap(), manifest(false));
        assert!(from_value::<Manifest>(manifest(true)).is_err());
    }
}
