use alloc::{borrow::ToOwned as _, collections::BTreeMap, string::String, vec::Vec};

use serde::{Deserialize, Serialize};
use serde_json::{from_value, json, to_value};

use super::{Meta, Payload, RawPayload, ValidationError, Validator};

#[test]
fn decoding_preserves_raw_metadata() {
    for meta in [
        json!({}),
        json!({ "version": 0 }),
        json!({ "mandatory": false }),
        json!({ "version": 0, "mandatory": false }),
        json!({ "mandatory": true }),
        json!({ "version": 1 }),
    ] {
        let value = json!({ "meta": meta, "extra": { "meta": "data" } });
        let raw: RawPayload = from_value(value.clone()).unwrap();
        let decoded = raw.decode().unwrap();
        assert_eq!(decoded.meta, from_value::<Meta>(meta).unwrap());
        assert_eq!(decoded.data, json!({ "extra": { "meta": "data" } }));
        assert_eq!(to_value(raw).unwrap(), value);
    }
}

#[test]
fn payload_map_rejects_duplicate_ids() {
    #[derive(Deserialize)]
    struct Document {
        #[serde(deserialize_with = "super::deserialize_map")]
        payloads: BTreeMap<String, RawPayload>,
    }

    let doc: Document = serde_json::from_str(r#"{"payloads":{"com.example.foo":42}}"#).unwrap();
    let raw = doc.payloads.get("com.example.foo").unwrap();
    assert_eq!(raw.decode().unwrap().data, 42);
    let duplicate = r#"{"payloads":{"com.example.foo":42,"com.example.foo":43}}"#;
    assert!(serde_json::from_str::<Document>(duplicate).is_err());
}

#[test]
fn validation_matches_both_identifier_and_version() {
    const VALIDATORS: &[Validator<&str, u64>] = &[
        Validator {
            id: "com.example.foo",
            version: 0,
            validate: |_, _| Err("wrong version"),
        },
        Validator {
            id: "com.example.foo",
            version: 1,
            validate: |payload, expected| {
                if payload
                    .data
                    .get("value")
                    .and_then(serde_json::Value::as_u64)
                    == Some(*expected)
                {
                    Ok(())
                } else {
                    Err("unexpected value")
                }
            },
        },
    ];
    let mut payload: Payload =
        from_value(json!({ "meta": { "version": 1 }, "value": 42 })).unwrap();
    assert!(matches!(
        payload.validate("com.example.foo", VALIDATORS, &0),
        Err(ValidationError::Invalid("unexpected value"))
    ));
    payload.validate("com.example.bar", VALIDATORS, &0).unwrap();
    payload.meta.mandatory = true;
    assert!(matches!(
        payload.validate("com.example.bar", VALIDATORS, &0),
        Err(ValidationError::Unsupported(1))
    ));
    payload
        .validate("com.example.foo", VALIDATORS, &42)
        .unwrap();
}

#[test]
fn unversioned_values_round_trip_without_metadata() {
    for data in [
        json!({ "name": "example", "description": "", "defaultBranch": "main" }),
        json!({ "nested": { "meta": "application data" } }),
        json!({}),
        json!(["abc"]),
        json!(42),
        json!("abc"),
        json!(true),
        json!(null),
    ] {
        let raw: RawPayload = from_value(data.clone()).unwrap();
        let payload: Payload = from_value(data.clone()).unwrap();
        assert_eq!(raw.decode().unwrap(), payload);
        assert_eq!(to_value(raw).unwrap(), data);
        assert_eq!(payload, Payload::from(data.clone()));
        assert_eq!(to_value(payload).unwrap(), data);
    }
}

#[test]
fn typed_non_objects_round_trip() {
    let array: Payload<Vec<String>> = from_value(json!(["abc"])).unwrap();
    assert_eq!(array.data, ["abc"]);
    assert_eq!(array.meta, Meta::default());
    assert_eq!(to_value(array).unwrap(), json!(["abc"]));

    let number: Payload<u32> = from_value(json!(42)).unwrap();
    assert_eq!(number, Payload::from(42));
    assert_eq!(to_value(number).unwrap(), json!(42));
}

#[test]
fn typed_payload_has_inline_data() {
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Example {
        version: String,
    }

    let payload = Payload {
        meta: Meta {
            version: 1,
            mandatory: true,
        },
        data: Example {
            version: "v2".to_owned(),
        },
    };
    let json = json!({
        "meta": { "version": 1, "mandatory": true },
        "version": "v2"
    });
    assert_eq!(to_value(&payload).unwrap(), json);
    assert_eq!(from_value::<Payload<Example>>(json).unwrap(), payload);
}

#[test]
fn metadata_fields_default_independently() {
    let payload: Payload = from_value(json!({ "meta": { "mandatory": true } })).unwrap();
    assert_eq!(
        payload.meta,
        Meta {
            version: 0,
            mandatory: true
        }
    );
    assert_eq!(payload.data, json!({}));

    let payload: Payload = from_value(json!({ "meta": { "version": 2 } })).unwrap();
    assert_eq!(
        payload.meta,
        Meta {
            version: 2,
            mandatory: false
        }
    );

    let payload: Payload = from_value(json!({ "meta": {} })).unwrap();
    assert_eq!(to_value(payload).unwrap(), json!({}));
}

#[test]
fn invalid_metadata_is_rejected() {
    for raw in [
        r#"{"meta":{"mandatory":true},"meta":{}}"#,
        r#"{"meta":{"mandatory":true,"mandatory":false}}"#,
        r#"{"meta":{"version":1,"version":0}}"#,
    ] {
        assert!(serde_json::from_str::<Payload>(raw).is_err());
        assert!(serde_json::from_str::<RawPayload>(raw).is_err());
    }

    for meta in [
        json!(null),
        json!([1, true]),
        json!({ "mandatory": 1 }),
        json!({ "version": -1 }),
        json!({ "version": 4294967296_u64 }),
        json!({ "unknown": true }),
    ] {
        assert!(from_value::<Payload>(json!({ "meta": meta })).is_err());
    }
}

#[test]
fn serialization_rejects_conflicting_or_unrepresentable_metadata() {
    for data in [json!({ "meta": {} }), json!(42), json!(["abc"])] {
        let mut payload = Payload::from(data);
        payload.meta.mandatory = true;
        assert!(to_value(payload).is_err());
    }
    assert!(to_value(Payload::from(json!({ "meta": {} }))).is_err());
}
