#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use pumpkin_mod_wire::{negotiation::*, *};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
fn fixture() -> (Offer, EncodedSnapshot, BTreeMap<String, semver::Version>) {
    let snapshot = Snapshot {
        minecraft_protocol: 777,
        base_fingerprint: [1; 32],
        registry_fingerprint: [2; 32],
        pack_fingerprint: [3; 32],
        blocks: vec![],
        items: vec![],
        assets: vec![],
        registries: Vec::new(),
        components: Vec::new(),
        component_defaults: Vec::new(),
        attachments: Vec::new(),
    };
    let encoded = encode_snapshot(&snapshot, &Limits::default()).unwrap();
    let offer = Offer {
        wire_version: 1,
        minecraft_protocol: 777,
        base_fingerprint: [1; 32],
        registry_fingerprint: [2; 32],
        pack_fingerprint: [3; 32],
        snapshot_digest: encoded.digest(),
        required: vec![FeatureRequirement {
            key: "pumpkin:solid-full-cube".into(),
            version: "^1".parse().unwrap(),
        }],
        optional: vec![],
    };
    (
        offer,
        encoded,
        BTreeMap::from([("pumpkin:solid-full-cube".into(), "1.2.0".parse().unwrap())]),
    )
}
#[test]
fn real_control_codecs_gate_world_until_snapshot_and_resources_ready() {
    let (offer, encoded, features) = fixture();
    let now = Instant::now();
    let offer = decode_offer(&encode_offer(&offer).unwrap()).unwrap();
    let mut client = ClientHandshake::new(offer.clone(), 777, [1; 32], &features).unwrap();
    let mut server = ServerHandshake::new(offer, now, DEFAULT_TIMEOUT).unwrap();
    assert!(!server.can_send_world());
    let selection = decode_selection(&encode_selection(client.selection()).unwrap()).unwrap();
    server.accept_selection(&selection, now).unwrap();
    assert!(!server.can_send_world());
    server.snapshot_sent(now).unwrap();
    client
        .receive_snapshot(encoded.payload(), &Limits::default())
        .unwrap();
    assert!(client.active_snapshot().is_none());
    let ready = decode_ready(&encode_ready(client.resources_ready().unwrap())).unwrap();
    assert!(client.active_snapshot().is_some());
    server.accept_ready(ready, now).unwrap();
    assert!(server.can_send_world());
}
#[test]
fn wrong_identity_features_and_phase_fail_closed() {
    let (offer, encoded, features) = fixture();
    let now = Instant::now();
    assert!(matches!(
        ClientHandshake::new(offer.clone(), 778, [1; 32], &features),
        Err(HandshakeError::Protocol)
    ));
    assert!(matches!(
        ClientHandshake::new(offer.clone(), 777, [1; 32], &BTreeMap::new()),
        Err(HandshakeError::Feature(_))
    ));
    let mut server = ServerHandshake::new(offer.clone(), now, DEFAULT_TIMEOUT).unwrap();
    assert!(
        server
            .accept_ready(
                Ready {
                    snapshot_digest: encoded.digest()
                },
                now
            )
            .is_err()
    );
    assert!(!server.can_send_world());
    let mut client = ClientHandshake::new(offer.clone(), 777, [1; 32], &features).unwrap();
    assert_eq!(client.resources_ready().unwrap_err(), HandshakeError::Phase);
    let mut server = ServerHandshake::new(offer, now, Duration::from_secs(1)).unwrap();
    assert_eq!(
        server
            .check_timeout(now + Duration::from_secs(1))
            .unwrap_err(),
        HandshakeError::Timeout
    );
}
#[test]
fn optional_channels_are_tolerated_when_missing_and_stay_off() {
    let (mut offer, _encoded, features) = fixture();
    let v1 = encode_offer(&offer).unwrap();
    assert_eq!(
        &v1[..8],
        b"PUMPOFR1",
        "no optional channels keeps the version 1 bytes"
    );
    offer.optional.push(FeatureRequirement {
        key: "pumpkin:extra".into(),
        version: "^2".parse().unwrap(),
    });
    let bytes = encode_offer(&offer).unwrap();
    assert_eq!(&bytes[..8], b"PUMPOFR2");
    let offer = decode_offer(&bytes).unwrap();
    assert_eq!(offer.optional.len(), 1);
    let now = Instant::now();
    let without = ClientHandshake::new(offer.clone(), 777, [1; 32], &features).unwrap();
    assert!(!without.selection().features.contains_key("pumpkin:extra"));
    let mut server = ServerHandshake::new(offer.clone(), now, DEFAULT_TIMEOUT).unwrap();
    server.accept_selection(without.selection(), now).unwrap();
    let mut with = features;
    with.insert("pumpkin:extra".into(), "2.3.0".parse().unwrap());
    let client = ClientHandshake::new(offer.clone(), 777, [1; 32], &with).unwrap();
    assert!(client.selection().features.contains_key("pumpkin:extra"));
    let mut server = ServerHandshake::new(offer.clone(), now, DEFAULT_TIMEOUT).unwrap();
    server.accept_selection(client.selection(), now).unwrap();
    with.insert("pumpkin:extra".into(), "3.0.0".parse().unwrap());
    assert!(matches!(
        ClientHandshake::new(offer.clone(), 777, [1; 32], &with),
        Err(HandshakeError::Feature(_))
    ));
    let mut stray = without.selection().clone();
    stray
        .features
        .insert("pumpkin:undeclared".into(), "1.0.0".parse().unwrap());
    let mut server = ServerHandshake::new(offer, now, DEFAULT_TIMEOUT).unwrap();
    assert!(server.accept_selection(&stray, now).is_err());
}
