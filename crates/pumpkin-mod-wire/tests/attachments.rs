#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use pumpkin_mod_wire::{
    Snapshot, WireError,
    attachments::{Attachment, Change, Holder, Kind, Replica, encode},
    components::{Codec, Value},
    decode_snapshot, encode_snapshot,
};

const SESSION: [u8; 32] = [7; 32];

fn snapshot() -> Snapshot {
    Snapshot {
        minecraft_protocol: 778,
        base_fingerprint: [1; 32],
        registry_fingerprint: [2; 32],
        pack_fingerprint: [3; 32],
        blocks: vec![],
        items: vec![],
        assets: vec![],
        registries: vec![],
        components: vec![],
        component_defaults: vec![],
        attachments: vec![
            Attachment {
                id: "m:mana".into(),
                holder: Kind::Player,
                codec: Codec::Int { min: 0, max: 100 },
            },
            Attachment {
                id: "m:season".into(),
                holder: Kind::World,
                codec: Codec::Text { max_bytes: 300 },
            },
            Attachment {
                id: "m:ley".into(),
                holder: Kind::Chunk,
                codec: Codec::Flag,
            },
            Attachment {
                id: "m:glow".into(),
                holder: Kind::BlockEntity,
                codec: Codec::Bytes { max_bytes: 4 },
            },
            Attachment {
                id: "m:mark".into(),
                holder: Kind::Entity,
                codec: Codec::Flag,
            },
        ],
    }
}

fn mana(value: Option<i64>) -> Change {
    Change {
        holder: Holder::Player { id: -4 },
        id: "m:mana".into(),
        value: value.map(Value::Int),
    }
}

fn all() -> Vec<Change> {
    let at = || "minecraft:overworld".to_string();
    vec![
        mana(Some(5)),
        Change {
            holder: Holder::World { dimension: at() },
            id: "m:season".into(),
            value: Some(Value::Text("x".repeat(300))),
        },
        Change {
            holder: Holder::Chunk {
                dimension: at(),
                x: -1,
                z: 2,
            },
            id: "m:ley".into(),
            value: Some(Value::Flag(true)),
        },
        Change {
            holder: Holder::BlockEntity {
                dimension: at(),
                x: -1,
                y: -64,
                z: 2,
            },
            id: "m:glow".into(),
            value: Some(Value::Bytes(vec![1, 2])),
        },
        Change {
            holder: Holder::Entity { id: 9 },
            id: "m:mark".into(),
            value: Some(Value::Flag(false)),
        },
    ]
}

#[test]
fn visible_types_travel_in_the_snapshot_and_bad_ones_are_refused() {
    let limits = pumpkin_mod_wire::Limits::default();
    let mut value = snapshot();
    value.attachments.sort_by(|a, b| a.id.cmp(&b.id));
    let encoded = encode_snapshot(&value, &limits).unwrap();
    assert_eq!(
        decode_snapshot(encoded.payload(), &limits).unwrap().0,
        value
    );
    let bad: [fn(&mut Snapshot); 4] = [
        |s| s.attachments[0].codec = Codec::Bytes { max_bytes: 4097 },
        |s| s.attachments[0].codec = Codec::Int { min: 1, max: 0 },
        |s| s.attachments[0].id = "no-namespace".into(),
        |s| s.attachments[0] = s.attachments[1].clone(),
    ];
    for change in bad {
        let mut changed = value.clone();
        change(&mut changed);
        assert!(encode_snapshot(&changed, &limits).is_err());
    }
}

#[test]
fn a_replica_applies_whole_ordered_messages_and_drops_revoked_values() {
    let snapshot = snapshot();
    let mut replica = Replica::new(SESSION);
    let first = encode(SESSION, 1, &all()).unwrap();
    for length in 0..first.len() {
        assert!(
            Replica::new(SESSION)
                .apply(&first[..length], &snapshot)
                .is_err(),
            "{length}"
        );
    }
    let mut longer = first.clone();
    longer.push(0);
    assert!(replica.apply(&longer, &snapshot).is_err());
    assert_eq!(replica.apply(&first, &snapshot).unwrap(), all());
    assert_eq!(replica.len(), 5);

    let held = |replica: &Replica| replica.get(&Holder::Player { id: -4 }, "m:mana").cloned();
    let season = || Change {
        holder: Holder::World {
            dimension: "w".into(),
        },
        id: "m:season".into(),
        value: None,
    };
    let mut undeclared = mana(Some(1));
    undeclared.id = "m:secret".into();
    let mut misplaced = mana(Some(1));
    misplaced.holder = Holder::Entity { id: 4 };
    let refused: [(u64, [u8; 32], Vec<Change>); 8] = [
        (1, SESSION, vec![mana(Some(6))]),
        (3, SESSION, vec![mana(Some(6))]),
        (2, [8; 32], vec![mana(Some(6))]),
        (2, SESSION, vec![mana(Some(6)), mana(Some(101))]),
        (2, SESSION, vec![mana(Some(6)), undeclared]),
        (2, SESSION, vec![mana(Some(6)), misplaced]),
        (2, SESSION, vec![mana(Some(6)), season()]),
        (2, SESSION, vec![mana(Some(6)), mana(Some(7))]),
    ];
    for (sequence, session, changes) in refused {
        let bytes = encode(session, sequence, &changes).unwrap();
        assert!(replica.apply(&bytes, &snapshot).is_err(), "{changes:?}");
        assert_eq!(
            held(&replica),
            Some(Value::Int(5)),
            "a refused message changed a value"
        );
    }
    replica
        .apply(&encode(SESSION, 2, &[mana(Some(6))]).unwrap(), &snapshot)
        .unwrap();
    assert_eq!(held(&replica), Some(Value::Int(6)));
    replica
        .apply(&encode(SESSION, 3, &[mana(None)]).unwrap(), &snapshot)
        .unwrap();
    assert_eq!(held(&replica), None);
    assert_eq!(replica.len(), 4);
}

#[test]
fn encoding_is_bounded() {
    assert!(encode(SESSION, 1, &[]).is_err());
    assert!(encode(SESSION, 0, &[mana(None)]).is_err());
    let large = Change {
        holder: Holder::World {
            dimension: "w".into(),
        },
        id: "m:season".into(),
        value: Some(Value::Text("x".repeat(33_000))),
    };
    assert_eq!(encode(SESSION, 1, &[large]), Err(WireError::Limit));
    for change in all() {
        let bytes = encode(SESSION, 1, std::slice::from_ref(&change)).unwrap();
        assert!(bytes.len() - 48 <= change.size(), "{change:?}");
    }
}
