#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use pumpkin_mod_wire::readiness::Identity;
#[test]
fn session_identity_is_exact_bounded_and_replay_sensitive() {
    let identity = Identity {
        nonce: [1; 32],
        generation: 3,
        base: [2; 32],
        registry: [3; 32],
        pack: [4; 32],
        snapshot: [5; 32],
        assets: [6; 32],
        data: [7; 32],
    };
    let bytes = identity.encode();
    assert_eq!(bytes.len(), 240);
    assert_eq!(&bytes[..8], b"PUMPSES1");
    assert_eq!(&bytes[40..48], &[0, 0, 0, 0, 0, 0, 0, 3]);
    assert_eq!(&bytes[48..80], &[2; 32]);
    assert_eq!(Identity::decode(&bytes).unwrap(), identity);
    assert!(Identity::decode(&bytes[..239]).is_err());
    let mut oversized = bytes.clone();
    oversized.push(0);
    assert!(Identity::decode(&oversized).is_err());
    let mut replay = identity;
    replay.nonce = [8; 32];
    assert_ne!(Identity::decode(&bytes).unwrap(), replay);
    replay = identity;
    replay.generation += 1;
    assert_ne!(Identity::decode(&bytes).unwrap(), replay);
}

#[test]
fn asset_bytes_require_exact_verified_content_and_missing_is_explicit() {
    use pumpkin_mod_wire::{AssetReference, Snapshot, readiness::verify_assets};
    use sha2::{Digest, Sha256};
    let bytes = b"verified texture bytes".to_vec();
    let snapshot = Snapshot {
        minecraft_protocol: 778,
        base_fingerprint: [0; 32],
        registry_fingerprint: [0; 32],
        pack_fingerprint: [0; 32],
        blocks: vec![],
        items: vec![],
        assets: vec![AssetReference {
            key: "example:textures/block/counter.png".into(),
            path: "assets/example/textures/block/counter.png".into(),
            digest: Sha256::digest(&bytes).into(),
        }],
        registries: Vec::new(),
        components: Vec::new(),
        component_defaults: Vec::new(),
        attachments: Vec::new(),
    };
    assert_eq!(
        verify_assets(&snapshot, |_| Ok::<_, String>(bytes.clone())).unwrap()[0].1,
        bytes
    );
    assert!(verify_assets(&snapshot, |_| Ok::<_, String>(b"tampered".to_vec())).is_err());
    assert!(
        verify_assets(&snapshot, |_| Err::<Vec<u8>, _>("not installed"))
            .unwrap_err()
            .contains("missing approved asset")
    );
}
