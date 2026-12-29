#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use pumpkin_mod_wire::*;
use std::collections::BTreeMap;

const HALF: [u8; 6] = [0, 0, 0, 16, 8, 16];

fn snapshot(shape: Option<StateShape>) -> Snapshot {
    Snapshot {
        minecraft_protocol: 777,
        base_fingerprint: [1; 32],
        registry_fingerprint: [2; 32],
        pack_fingerprint: [3; 32],
        blocks: vec![Block {
            id: 3000,
            key: "shapes:slab".into(),
            properties: Vec::new(),
            states: vec![BlockState {
                id: 50000,
                values: BTreeMap::new(),
                emission: 0,
                opacity: 0,
                shape,
            }],
            default_state: 50000,
            texture: "shapes:block/slab".into(),
            requires_tool: false,
            hardness: None,
            sound: None,
        }],
        items: Vec::new(),
        assets: Vec::new(),
        registries: Vec::new(),
        components: Vec::new(),
        component_defaults: Vec::new(),
        attachments: Vec::new(),
    }
}
fn half() -> StateShape {
    StateShape {
        collision: vec![HALF],
        selection: vec![HALF],
        occlusion: vec![HALF],
        support: Vec::new(),
    }
}
fn version(encoded: &EncodedSnapshot) -> u32 {
    u32::from_be_bytes(encoded.payload()[44..48].try_into().unwrap())
}

#[test]
fn shapes_round_trip_in_version_four_and_cubes_keep_version_one() {
    let limits = Limits::default();
    let shaped = snapshot(Some(half()));
    let encoded = encode_snapshot(&shaped, &limits).unwrap();
    assert_eq!(version(&encoded), 4);
    assert_eq!(
        decode_snapshot(encoded.payload(), &limits).unwrap().0,
        shaped
    );
    let cube = encode_snapshot(&snapshot(None), &limits).unwrap();
    assert_eq!(version(&cube), 1);
    assert_eq!(
        decode_snapshot(cube.payload(), &limits).unwrap().0,
        snapshot(None)
    );
}

#[test]
fn bad_boxes_and_too_many_boxes_are_refused() {
    let limits = Limits::default();
    for bad in [[0, 8, 0, 16, 8, 16], [0, 0, 0, 17, 8, 16]] {
        let mut shape = half();
        shape.collision = vec![bad];
        assert_eq!(
            encode_snapshot(&snapshot(Some(shape)), &limits).err(),
            Some(WireError::Definition("state shape"))
        );
    }
    let mut shape = half();
    shape.support = vec![HALF; StateShape::MAX_BOXES + 1];
    assert!(encode_snapshot(&snapshot(Some(shape)), &limits).is_err());
}

#[test]
fn tool_requirements_round_trip_in_version_five_only_when_declared() {
    let limits = Limits::default();
    let mut ore = snapshot(Some(half()));
    ore.blocks[0].requires_tool = true;
    let encoded = encode_snapshot(&ore, &limits).unwrap();
    assert_eq!(version(&encoded), 5);
    assert_eq!(decode_snapshot(encoded.payload(), &limits).unwrap().0, ore);
    let mut plain_ore = snapshot(None);
    plain_ore.blocks[0].requires_tool = true;
    let encoded = encode_snapshot(&plain_ore, &limits).unwrap();
    assert_eq!(
        decode_snapshot(encoded.payload(), &limits).unwrap().0,
        plain_ore
    );
    // Without a tool requirement the encoding (and digest) stays version 4.
    let shaped = encode_snapshot(&snapshot(Some(half())), &limits).unwrap();
    assert_eq!(version(&shaped), 4);
    let mut hard = snapshot(None);
    hard.blocks[0].hardness = Some(1.5f32.to_bits());
    let hard_encoded = encode_snapshot(&hard, &limits).unwrap();
    assert_eq!(version(&hard_encoded), 5);
    let decoded = decode_snapshot(hard_encoded.payload(), &limits).unwrap().0;
    assert_eq!(decoded.blocks[0].hardness_value(), Some(1.5));
    // A version-5 snapshot without any requirement is refused.
    let mut forged = encoded.payload().to_vec();
    let flag = forged.iter().rposition(|byte| *byte == 1).unwrap();
    forged[flag] = 0;
    assert!(decode_snapshot(&forged, &limits).is_err());
}

#[test]
fn block_sound_types_ride_version_six_only_when_declared() {
    let limits = Limits::default();
    // No sound: the older encoding is byte-for-byte unchanged.
    let mut hard = snapshot(Some(half()));
    hard.blocks[0].hardness = Some(2.0f32.to_bits());
    hard.blocks[0].requires_tool = true;
    let before = encode_snapshot(&hard, &limits).unwrap();
    assert_eq!(version(&before), 5);
    let mut sounded = hard.clone();
    sounded.blocks[0].sound = Some("metal".into());
    let encoded = encode_snapshot(&sounded, &limits).unwrap();
    assert_eq!(version(&encoded), 6);
    let decoded = decode_snapshot(encoded.payload(), &limits).unwrap().0;
    assert_eq!(
        decoded, sounded,
        "shape, tool, hardness and sound all survive"
    );
    assert_eq!(
        encode_snapshot(&hard, &limits).unwrap().payload(),
        before.payload()
    );
    // A plain cube with only a sound still uses version 6.
    let mut plain = snapshot(None);
    plain.blocks[0].sound = Some("wood".into());
    let plain_encoded = encode_snapshot(&plain, &limits).unwrap();
    assert_eq!(version(&plain_encoded), 6);
    assert_eq!(
        decode_snapshot(plain_encoded.payload(), &limits).unwrap().0,
        plain
    );
    // Bad names are refused on both sides.
    for bad in ["", "Metal", "a b", &"x".repeat(33)] {
        let mut invalid = snapshot(None);
        invalid.blocks[0].sound = Some(bad.to_owned());
        assert!(encode_snapshot(&invalid, &limits).is_err(), "{bad:?}");
    }
    // Truncation anywhere in the trailing field is refused.
    for cut in 1..8 {
        assert!(
            decode_snapshot(
                &plain_encoded.payload()[..plain_encoded.payload().len() - cut],
                &limits
            )
            .is_err()
        );
    }
}
