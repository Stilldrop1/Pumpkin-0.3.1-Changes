#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use pumpkin_mod_wire::*;
use std::collections::BTreeMap;
fn limits() -> Limits {
    Limits {
        vanilla_block_count: 1000,
        vanilla_state_count: 40000,
        vanilla_item_count: 2000,
        ..Default::default()
    }
}
fn snapshot() -> Snapshot {
    Snapshot {
        minecraft_protocol: 777,
        base_fingerprint: [1; 32],
        registry_fingerprint: [2; 32],
        pack_fingerprint: [3; 32],
        blocks: vec![Block {
            id: 3000,
            key: "example_mod:lamp".into(),
            properties: vec![Property {
                name: "lit".into(),
                domain: Domain::Boolean,
            }],
            states: vec![
                BlockState {
                    id: 50000,
                    values: BTreeMap::from([("lit".into(), "false".into())]),
                    emission: 0,
                    opacity: 15,
                    shape: None,
                },
                BlockState {
                    id: 50001,
                    values: BTreeMap::from([("lit".into(), "true".into())]),
                    emission: 12,
                    opacity: 15,
                    shape: None,
                },
            ],
            default_state: 50000,
            texture: "example_mod:block/lamp".into(),
            requires_tool: false,
            hardness: None,
            sound: None,
        }],
        items: vec![Item {
            id: 4000,
            key: "example_mod:lamp".into(),
            stack_limit: 64,
            placed_block: Some(3000),
            texture: "example_mod:item/lamp".into(),
        }],
        assets: vec![AssetReference {
            key: "example_mod:block/lamp".into(),
            path: "assets/example_mod/textures/block/lamp.png".into(),
            digest: [4; 32],
        }],
        registries: Vec::new(),
        components: Vec::new(),
        component_defaults: Vec::new(),
        attachments: Vec::new(),
    }
}
#[test]
fn projection_round_trip_and_snapshot_integrity() {
    let snapshot = snapshot();
    let encoded = encode_snapshot(&snapshot, &limits()).unwrap();
    let (decoded, digest) = decode_snapshot(encoded.payload(), &limits()).unwrap();
    assert_eq!(decoded, snapshot);
    assert_eq!(digest, encoded.digest());
    let mut changed = encoded.payload().to_vec();
    let last = changed.len() - 1;
    changed[last] ^= 1;
    assert_eq!(
        decode_snapshot(&changed, &limits()).unwrap_err(),
        WireError::Digest
    );
    let mut reordered = snapshot;
    reordered.blocks[0].states.reverse();
    assert_eq!(
        encode_snapshot(&reordered, &limits()).unwrap().payload(),
        encoded.payload()
    );
}
#[test]
fn collisions_incomplete_states_and_unresolved_references_reject() {
    let mut value = snapshot();
    value.blocks[0].states[0].id = 2;
    assert!(value.validate(&limits()).is_err());
    let mut value = snapshot();
    value.blocks[0].states[1].values = value.blocks[0].states[0].values.clone();
    assert!(value.validate(&limits()).is_err());
    let mut value = snapshot();
    value.items[0].placed_block = Some(9000);
    assert!(value.validate(&limits()).is_err());
    let mut value = snapshot();
    value.blocks[0].states.pop();
    assert!(value.validate(&limits()).is_err());
    let mut value = snapshot();
    value.assets[0].path = "../escape.png".into();
    assert!(value.validate(&limits()).is_err());
}
#[test]
fn host_quotas_apply_during_decoding() {
    let encoded = encode_snapshot(&snapshot(), &limits()).unwrap();
    for limited in [
        Limits {
            decoded_bytes: 10,
            ..limits()
        },
        Limits {
            states: 1,
            ..limits()
        },
        Limits {
            payload_bytes: 10,
            ..limits()
        },
    ] {
        assert_eq!(
            decode_snapshot(encoded.payload(), &limited).unwrap_err(),
            WireError::Limit
        );
    }
}

#[test]
fn synchronized_registries_round_trip_and_keep_version_one_without_them() {
    use pumpkin_mod_wire::{SyncedEntry, SyncedRegistry};
    let plain = encode_snapshot(&snapshot(), &limits()).unwrap();
    // Version 1 header (after magic, length and digest) when no registries.
    assert_eq!(&plain.payload()[44..48], &1u32.to_be_bytes());
    let mut with = snapshot();
    with.registries = vec![SyncedRegistry {
        id: "example_mod:gems".into(),
        entries: vec![
            SyncedEntry {
                id: "example_mod:quartz".into(),
                value: b"white".to_vec(),
            },
            SyncedEntry {
                id: "example_mod:ruby".into(),
                value: b"red".to_vec(),
            },
        ],
        aliases: vec![("example_mod:old_ruby".into(), 1)],
        tags: vec![("example_mod:precious".into(), vec![0, 1])],
    }];
    let encoded = encode_snapshot(&with, &limits()).unwrap();
    assert_eq!(&encoded.payload()[44..48], &2u32.to_be_bytes());
    assert_ne!(encoded.digest(), plain.digest());
    let (decoded, digest) = decode_snapshot(encoded.payload(), &limits()).unwrap();
    assert_eq!(decoded, with);
    assert_eq!(digest, encoded.digest());
    // Every truncation is refused.
    for cut in 45..encoded.payload().len() {
        assert!(decode_snapshot(&encoded.payload()[..cut], &limits()).is_err());
    }
    // Invalid content is refused before encoding.
    for broken in [
        |r: &mut SyncedRegistry| r.entries.reverse(),
        |r: &mut SyncedRegistry| r.aliases[0].1 = 2,
        |r: &mut SyncedRegistry| r.aliases[0].0 = "example_mod:ruby".into(),
        |r: &mut SyncedRegistry| r.tags[0].1 = vec![1, 0],
        |r: &mut SyncedRegistry| r.id = "Bad Id".into(),
    ] {
        let mut bad = with.clone();
        broken(&mut bad.registries[0]);
        assert!(encode_snapshot(&bad, &limits()).is_err());
    }
}

#[test]
fn item_components_use_version_3_and_refuse_bad_definitions_and_truncation() {
    use components::{Codec, Component, Default as Entry, Value};
    let component = |id: &str, codec, label: Option<&str>| Component {
        id: id.into(),
        codec,
        label: label.map(Into::into),
    };
    let entry = |component: &str, value| Entry {
        item: "example_mod:lamp".into(),
        component: component.into(),
        value,
    };
    let plain = encode_snapshot(&snapshot(), &limits()).unwrap();
    assert_eq!(
        plain.payload()[44..48],
        1u32.to_be_bytes(),
        "packs without components keep version 1"
    );
    let mut value = snapshot();
    value.components = vec![
        component("example_mod:a", Codec::Flag, None),
        component(
            "example_mod:b",
            Codec::Int { min: -5, max: 5 },
            Some("B {}"),
        ),
        component("example_mod:c", Codec::Text { max_bytes: 4 }, Some("C")),
        component("example_mod:d", Codec::Bytes { max_bytes: 4 }, Some("D {}")),
    ];
    value.component_defaults = vec![
        entry("example_mod:a", Value::Flag(true)),
        entry("example_mod:b", Value::Int(-3)),
        entry("example_mod:c", Value::Text("hi".into())),
        entry("example_mod:d", Value::Bytes(vec![1, 2])),
    ];
    let encoded = encode_snapshot(&value, &limits()).unwrap();
    let payload = encoded.payload();
    assert_eq!(payload[44..48], 3u32.to_be_bytes());
    assert_eq!(decode_snapshot(payload, &limits()).unwrap().0, value);
    let mut shuffled = value.clone();
    shuffled.components.reverse();
    shuffled.component_defaults.reverse();
    assert_eq!(
        encode_snapshot(&shuffled, &limits()).unwrap().payload(),
        payload
    );
    // Truncated bodies with a correct header still fail on their content.
    for length in 48..payload.len() {
        let body = &payload[44..length];
        let mut cut = payload[..8].to_vec();
        cut.extend((body.len() as u32).to_be_bytes());
        cut.extend(<sha2::Sha256 as sha2::Digest>::digest(body));
        cut.extend(body);
        assert!(decode_snapshot(&cut, &limits()).is_err(), "{length}");
    }
    let bad: [fn(&mut Snapshot); 8] = [
        |s| s.components[1].codec = Codec::Int { min: 1, max: 0 },
        |s| s.components[2].codec = Codec::Text { max_bytes: 0 },
        |s| s.components[1].label = Some("two {} {}".into()),
        |s| s.components[1].label = Some("line\nbreak".into()),
        |s| s.components[0].id = "example_mod:b".into(),
        |s| s.component_defaults[1].value = Value::Int(6),
        |s| s.component_defaults[1].item = "example_mod:gone".into(),
        |s| s.component_defaults[1].component = "example_mod:a".into(),
    ];
    for (index, change) in bad.iter().enumerate() {
        let mut changed = value.clone();
        change(&mut changed);
        assert!(encode_snapshot(&changed, &limits()).is_err(), "{index}");
    }
    let line = |index: usize, value| value_line(&value_components(), index, &value);
    assert_eq!(line(1, Value::Int(4)).as_deref(), Some("B 4"));
    assert_eq!(line(1, Value::Int(6)), None, "out of range");
    assert_eq!(line(1, Value::Flag(true)), None, "wrong type");
    assert_eq!(line(0, Value::Flag(true)), None, "unlabelled");
}

fn value_components() -> Vec<components::Component> {
    use components::{Codec, Component};
    vec![
        Component {
            id: "example_mod:a".into(),
            codec: Codec::Flag,
            label: None,
        },
        Component {
            id: "example_mod:b".into(),
            codec: Codec::Int { min: -5, max: 5 },
            label: Some("B {}".into()),
        },
    ]
}
fn value_line(
    list: &[components::Component],
    index: usize,
    value: &components::Value,
) -> Option<String> {
    list[index].line(value)
}
