//! Gets the packages of mods from a source, after the operator could see what they are.
//!
//! [`explain`] names the source, the mod, who signed it and what it may do. Mods with code need a
//! policy that allows them. What arrives goes to a `.part` file and is only kept if it matches the
//! checksum that was asked for. Without a network, only packages that are already there are used.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use crate::profile_store::digest;
use thiserror::Error;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub origin: String,
    pub id: String,
    pub version: String,
    /// Pinned SHA-256 of the archive, lowercase hex.
    pub digest: String,
    pub size: u64,
    /// Fingerprint of the key that signed the package (checked by `package`).
    pub signer: String,
    pub executable: bool,
    pub grants: BTreeSet<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExecutablePolicy {
    /// Default: no executable package is acquired.
    Refuse,
    /// Executable packages from trusted, unrevoked signers only.
    TrustedSigners,
}

#[derive(Clone, Debug)]
pub struct Policy {
    pub executable: ExecutablePolicy,
    pub trusted_signers: BTreeSet<String>,
    pub revoked_signers: BTreeSet<String>,
    pub revoked_digests: BTreeSet<String>,
    /// Grants the operator must accept explicitly when newly requested.
    pub accepted_grants: BTreeSet<String>,
    pub max_bytes: u64,
    pub offline: bool,
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum Refusal {
    #[error(
        "{0} is executable and the acquisition policy refuses executable packages; enable trusted signers first"
    )]
    ExecutableNotAllowed(String),
    #[error("signer {0} is not trusted; add its key to the policy or choose another source")]
    Untrusted(String),
    #[error("signer {0} has been revoked")]
    RevokedSigner(String),
    #[error("archive {0} has been revoked")]
    RevokedDigest(String),
    #[error("new grants {0:?} are not accepted; review and accept them")]
    Grants(Vec<String>),
    #[error("{0} bytes exceed the limit of {1}")]
    TooLarge(u64, u64),
    #[error("offline: {0} is not in the verified cache")]
    Offline(String),
}

#[derive(Debug, Error)]
pub enum AcquireError {
    #[error(transparent)]
    Refused(#[from] Refusal),
    #[error("download interrupted after {0} bytes; partial file kept for retry: {1}")]
    Interrupted(u64, io::Error),
    #[error("received bytes do not match the pinned digest; nothing was installed")]
    Digest,
    #[error("received {0} bytes, expected {1}")]
    Size(u64, u64),
    #[error("cache I/O failed at {0}: {1}")]
    Io(PathBuf, io::Error),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Explanation {
    pub lines: Vec<String>,
    pub added_grants: Vec<String>,
    pub removed_grants: Vec<String>,
    pub decision: Result<(), Refusal>,
}

/// Describes the package and whether the policy allows it, before anything is downloaded.
#[must_use]
pub fn explain(
    request: &Request,
    previous_grants: &BTreeSet<String>,
    policy: &Policy,
) -> Explanation {
    let added: Vec<String> = request
        .grants
        .difference(previous_grants)
        .cloned()
        .collect();
    let removed: Vec<String> = previous_grants
        .difference(&request.grants)
        .cloned()
        .collect();
    let trusted = policy.trusted_signers.contains(&request.signer);
    let lines = vec![
        format!("source: {}", request.origin),
        format!(
            "package: {} {} sha256:{} ({} bytes)",
            request.id, request.version, request.digest, request.size
        ),
        format!(
            "signer: {} ({})",
            request.signer,
            if trusted { "trusted" } else { "not trusted" }
        ),
        format!(
            "executable: {}",
            if request.executable { "yes" } else { "no" }
        ),
        format!("grants added: {added:?}; removed: {removed:?}"),
    ];
    let unaccepted: Vec<String> = added
        .iter()
        .filter(|g| !policy.accepted_grants.contains(*g))
        .cloned()
        .collect();
    let decision = if policy.revoked_signers.contains(&request.signer) {
        Err(Refusal::RevokedSigner(request.signer.clone()))
    } else if policy.revoked_digests.contains(&request.digest) {
        Err(Refusal::RevokedDigest(request.digest.clone()))
    } else if request.size > policy.max_bytes {
        Err(Refusal::TooLarge(request.size, policy.max_bytes))
    } else if request.executable && policy.executable == ExecutablePolicy::Refuse {
        Err(Refusal::ExecutableNotAllowed(request.id.clone()))
    } else if request.executable && !trusted {
        Err(Refusal::Untrusted(request.signer.clone()))
    } else if !unaccepted.is_empty() {
        Err(Refusal::Grants(unaccepted))
    } else {
        Ok(())
    };
    Explanation {
        lines,
        added_grants: added,
        removed_grants: removed,
        decision,
    }
}

pub struct Cache {
    root: PathBuf,
}

impl Cache {
    #[must_use]
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
        }
    }

    fn path(&self, digest: &str) -> PathBuf {
        self.root.join(format!("{digest}.pmod"))
    }

    /// Returns verified cached bytes, re-checking the digest and revocation.
    pub fn cached(
        &self,
        request: &Request,
        policy: &Policy,
    ) -> Result<Option<Vec<u8>>, AcquireError> {
        if policy.revoked_digests.contains(&request.digest) {
            return Err(Refusal::RevokedDigest(request.digest.clone()).into());
        }
        match fs::read(self.path(&request.digest)) {
            Ok(bytes) if digest(&bytes) == request.digest => Ok(Some(bytes)),
            Ok(_) => Ok(None),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(AcquireError::Io(self.path(&request.digest), error)),
        }
    }

    /// Acquires the package: from the verified cache, or by reading `source`
    /// (bounded) into a `.part` file promoted only after verification.
    /// `source` is only called when the policy allows the request and the
    /// cache cannot serve it, and never when offline.
    pub fn acquire<R: Read>(
        &self,
        request: &Request,
        previous_grants: &BTreeSet<String>,
        policy: &Policy,
        source: impl FnOnce() -> io::Result<R>,
    ) -> Result<Vec<u8>, AcquireError> {
        explain(request, previous_grants, policy).decision?;
        if let Some(bytes) = self.cached(request, policy)? {
            return Ok(bytes);
        }
        if policy.offline {
            return Err(Refusal::Offline(request.id.clone()).into());
        }
        fs::create_dir_all(&self.root).map_err(|e| AcquireError::Io(self.root.clone(), e))?;
        let part = self.path(&request.digest).with_extension("part");
        let reader = source().map_err(|e| AcquireError::Interrupted(0, e))?;
        let bytes = receive(reader, &part, request.size.min(policy.max_bytes))?;
        if bytes.len() as u64 != request.size {
            fs::remove_file(&part).map_err(|e| AcquireError::Io(part.clone(), e))?;
            return Err(AcquireError::Size(bytes.len() as u64, request.size));
        }
        if digest(&bytes) != request.digest {
            fs::remove_file(&part).map_err(|e| AcquireError::Io(part.clone(), e))?;
            return Err(AcquireError::Digest);
        }
        let target = self.path(&request.digest);
        fs::rename(&part, &target).map_err(|e| AcquireError::Io(target, e))?;
        Ok(bytes)
    }
}

fn receive(reader: impl Read, part: &Path, limit: u64) -> Result<Vec<u8>, AcquireError> {
    let mut bytes = Vec::new();
    let mut bounded = reader.take(limit.saturating_add(1));
    let copied = bounded.read_to_end(&mut bytes);
    let mut file = fs::File::create(part).map_err(|e| AcquireError::Io(part.to_path_buf(), e))?;
    file.write_all(&bytes)
        .map_err(|e| AcquireError::Io(part.to_path_buf(), e))?;
    if let Err(error) = copied {
        return Err(AcquireError::Interrupted(bytes.len() as u64, error));
    }
    if bytes.len() as u64 > limit {
        fs::remove_file(part).map_err(|e| AcquireError::Io(part.to_path_buf(), e))?;
        return Err(Refusal::TooLarge(bytes.len() as u64, limit).into());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(bytes: &[u8]) -> Request {
        Request {
            origin: "https://packs.example/a".into(),
            id: "a".into(),
            version: "1.0.0".into(),
            digest: digest(bytes),
            size: bytes.len() as u64,
            signer: "key1".into(),
            executable: true,
            grants: BTreeSet::from(["network".to_owned()]),
        }
    }

    fn policy() -> Policy {
        Policy {
            executable: ExecutablePolicy::TrustedSigners,
            trusted_signers: BTreeSet::from(["key1".to_owned()]),
            revoked_signers: BTreeSet::new(),
            revoked_digests: BTreeSet::new(),
            accepted_grants: BTreeSet::from(["network".to_owned()]),
            max_bytes: 1024,
            offline: false,
        }
    }

    struct Broken(usize);
    impl Read for Broken {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.0 == 0 {
                return Err(io::Error::new(io::ErrorKind::ConnectionReset, "reset"));
            }
            self.0 -= 1;
            buf[0] = b'x';
            Ok(1)
        }
    }

    #[test]
    fn explanation_names_source_identity_signer_and_grant_changes() {
        let r = request(b"code");
        let e = explain(&r, &BTreeSet::from(["storage".to_owned()]), &policy());
        assert!(
            e.lines[0].contains("packs.example")
                && e.lines[1].contains(&r.digest)
                && e.lines[2].contains("trusted")
        );
        assert_eq!(
            (e.added_grants, e.removed_grants),
            (vec!["network".to_owned()], vec!["storage".to_owned()])
        );
        assert_eq!(e.decision, Ok(()));
    }

    #[test]
    fn executable_packages_need_explicit_policy_and_trusted_unrevoked_signers() {
        let r = request(b"code");
        let none = BTreeSet::new();
        let mut p = policy();
        p.executable = ExecutablePolicy::Refuse;
        assert!(matches!(
            explain(&r, &none, &p).decision,
            Err(Refusal::ExecutableNotAllowed(_))
        ));
        let mut p = policy();
        p.trusted_signers.clear();
        assert!(matches!(
            explain(&r, &none, &p).decision,
            Err(Refusal::Untrusted(_))
        ));
        let mut p = policy();
        p.revoked_signers.insert("key1".into());
        assert!(matches!(
            explain(&r, &none, &p).decision,
            Err(Refusal::RevokedSigner(_))
        ));
        let mut p = policy();
        p.accepted_grants.clear();
        assert!(matches!(
            explain(&r, &none, &p).decision,
            Err(Refusal::Grants(_))
        ));
    }

    #[test]
    fn bytes_are_bounded_pinned_and_interruptions_never_install() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path());
        let none = BTreeSet::new();
        let r = request(b"code");
        let bad = cache.acquire(&r, &none, &policy(), || Ok(&b"evil"[..]));
        assert!(matches!(bad, Err(AcquireError::Digest)));
        let cut = cache.acquire(&r, &none, &policy(), || Ok(Broken(2)));
        assert!(matches!(cut, Err(AcquireError::Interrupted(2, _))));
        assert!(cache.cached(&r, &policy()).unwrap().is_none());
        let mut big = request(&[0; 2048]);
        big.size = 4;
        let huge = cache.acquire(&big, &none, &policy(), || Ok(&[0u8; 2048][..]));
        assert!(matches!(
            huge,
            Err(AcquireError::Refused(Refusal::TooLarge(..)))
        ));
        assert_eq!(
            cache
                .acquire(&r, &none, &policy(), || Ok(&b"code"[..]))
                .unwrap(),
            b"code"
        );
    }

    #[test]
    fn offline_uses_only_verified_cache_and_revocation_applies_to_cache() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path());
        let none = BTreeSet::new();
        let r = request(b"code");
        let mut offline = policy();
        offline.offline = true;
        let miss = cache.acquire(&r, &none, &offline, || -> io::Result<&[u8]> {
            Err(io::Error::other("network used offline"))
        });
        assert!(matches!(
            miss,
            Err(AcquireError::Refused(Refusal::Offline(_)))
        ));
        cache
            .acquire(&r, &none, &policy(), || Ok(&b"code"[..]))
            .unwrap();
        let hit = cache.acquire(&r, &none, &offline, || -> io::Result<&[u8]> {
            Err(io::Error::other("network used offline"))
        });
        assert_eq!(hit.unwrap(), b"code");
        offline.revoked_digests.insert(r.digest.clone());
        assert!(cache.cached(&r, &offline).is_err());
    }
}
