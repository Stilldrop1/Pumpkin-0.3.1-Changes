//! Connection-bound readiness proof; resource/GPU installation is the client's responsibility.
use crate::{Snapshot, WireError};
use sha2::{Digest, Sha256};
pub const CHALLENGE_CHANNEL: &str = "pumpkin:session_v1";
pub const READY_CHANNEL: &str = "pumpkin:session_ready_v1";
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    pub nonce: [u8; 32],
    pub generation: u64,
    pub base: [u8; 32],
    pub registry: [u8; 32],
    pub pack: [u8; 32],
    pub snapshot: [u8; 32],
    pub assets: [u8; 32],
    pub data: [u8; 32],
}
impl Identity {
    #[must_use]
    pub fn encode(self) -> Vec<u8> {
        let mut out = b"PUMPSES1".to_vec();
        out.extend(self.nonce);
        out.extend(self.generation.to_be_bytes());
        for hash in [
            self.base,
            self.registry,
            self.pack,
            self.snapshot,
            self.assets,
            self.data,
        ] {
            out.extend(hash);
        }
        out
    }
    pub fn decode(bytes: &[u8]) -> Result<Self, WireError> {
        if bytes.len() != 240 || &bytes[..8] != b"PUMPSES1" {
            return Err(WireError::Malformed);
        }
        let (hashes, _) = bytes[48..].as_chunks::<32>();
        let mut hashes = hashes.iter();
        let mut next = || -> Result<[u8; 32], WireError> {
            hashes.next().copied().ok_or(WireError::Malformed)
        };
        Ok(Self {
            nonce: bytes[8..40].try_into().map_err(|_| WireError::Malformed)?,
            generation: u64::from_be_bytes(
                bytes[40..48].try_into().map_err(|_| WireError::Malformed)?,
            ),
            base: next()?,
            registry: next()?,
            pack: next()?,
            snapshot: next()?,
            assets: next()?,
            data: next()?,
        })
    }
    #[must_use]
    pub fn matches_snapshot(&self, snapshot: &Snapshot, digest: [u8; 32]) -> bool {
        self.base == snapshot.base_fingerprint
            && self.registry == snapshot.registry_fingerprint
            && self.pack == snapshot.pack_fingerprint
            && self.snapshot == digest
            && self.assets == asset_manifest(snapshot)
    }
}
/// Canonical expected asset set; payload bytes must separately match every digest.
#[must_use]
pub fn asset_manifest(snapshot: &Snapshot) -> [u8; 32] {
    let mut refs: Vec<_> = snapshot.assets.iter().collect();
    refs.sort_by(|a, b| a.key.cmp(&b.key));
    let mut hash = Sha256::new();
    hash.update(b"pumpkin-assets-v1\0");
    for asset in refs {
        for text in [&asset.key, &asset.path] {
            hash.update((text.len() as u64).to_be_bytes());
            hash.update(text.as_bytes());
        }
        hash.update(asset.digest);
    }
    hash.finalize().into()
}

/// Verify all bytes from an explicitly selected local package/cache before GPU preparation.
/// This never reads arbitrary server paths or downloads replacement packages.
pub fn verify_assets<E>(
    snapshot: &Snapshot,
    mut load: impl FnMut(&crate::AssetReference) -> Result<Vec<u8>, E>,
) -> Result<Vec<(crate::AssetReference, Vec<u8>)>, String>
where
    E: std::fmt::Display,
{
    let mut total = 0usize;
    let mut verified = Vec::with_capacity(snapshot.assets.len());
    for asset in &snapshot.assets {
        let bytes =
            load(asset).map_err(|e| format!("missing approved asset {}: {e}", asset.key))?;
        total = total
            .checked_add(bytes.len())
            .ok_or("asset bytes overflow")?;
        if bytes.len() > 8 * 1024 * 1024 || total > 64 * 1024 * 1024 {
            return Err("asset byte budget exceeded".into());
        }
        let digest: [u8; 32] = Sha256::digest(&bytes).into();
        if digest != asset.digest {
            return Err(format!("asset digest mismatch: {}", asset.key));
        }
        verified.push((asset.clone(), bytes));
    }
    Ok(verified)
}
