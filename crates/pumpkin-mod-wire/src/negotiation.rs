//! Connection readiness gates. Callers send world data only after Ready.
use crate::{Limits, Snapshot, WireError, decode_snapshot};
use semver::{Version, VersionReq};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use thiserror::Error;

pub const VERSION: u32 = 1;
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeatureRequirement {
    pub key: String,
    pub version: VersionReq,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub wire_version: u32,
    pub minecraft_protocol: i32,
    pub base_fingerprint: [u8; 32],
    pub registry_fingerprint: [u8; 32],
    pub pack_fingerprint: [u8; 32],
    pub snapshot_digest: [u8; 32],
    pub required: Vec<FeatureRequirement>,
    /// Channels used when both sides have them; a client without one joins with it off.
    pub optional: Vec<FeatureRequirement>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    pub wire_version: u32,
    pub snapshot_digest: [u8; 32],
    pub features: BTreeMap<String, Version>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ready {
    pub snapshot_digest: [u8; 32],
}
#[derive(Debug, Error, PartialEq, Eq)]
pub enum HandshakeError {
    #[error("unexpected handshake message for this connection phase")]
    Phase,
    #[error("unsupported mod wire version {0}")]
    Version(u32),
    #[error("Minecraft protocol mismatch")]
    Protocol,
    #[error("vanilla definition fingerprint mismatch")]
    Base,
    #[error("required feature {0} is unavailable or incompatible")]
    Feature(String),
    #[error("snapshot identity differs from negotiated offer")]
    Snapshot,
    #[error("mod handshake timed out")]
    Timeout,
    #[error("invalid feature requirements")]
    Requirements,
    #[error(transparent)]
    Wire(#[from] WireError),
}
impl Offer {
    pub fn validate(&self) -> Result<(), HandshakeError> {
        if self.wire_version != VERSION {
            return Err(HandshakeError::Version(self.wire_version));
        }
        if self.required.len() + self.optional.len() > 128 {
            return Err(HandshakeError::Requirements);
        }
        let mut keys = std::collections::BTreeSet::new();
        if self.required.iter().chain(&self.optional).any(|feature| {
            !super::key(&feature.key)
                || !keys.insert(&feature.key)
                || feature.version.to_string().len() > 128
        }) {
            return Err(HandshakeError::Requirements);
        }
        Ok(())
    }
    pub fn select(
        &self,
        protocol: i32,
        base: [u8; 32],
        features: &BTreeMap<String, Version>,
    ) -> Result<Selection, HandshakeError> {
        self.validate()?;
        if self.minecraft_protocol != protocol {
            return Err(HandshakeError::Protocol);
        }
        if self.base_fingerprint != base {
            return Err(HandshakeError::Base);
        }
        let mut selected = BTreeMap::new();
        for requirement in &self.required {
            let version = features
                .get(&requirement.key)
                .filter(|version| requirement.version.matches(version))
                .ok_or_else(|| HandshakeError::Feature(requirement.key.clone()))?;
            selected.insert(requirement.key.clone(), version.clone());
        }
        for optional in &self.optional {
            match features.get(&optional.key) {
                Some(version) if optional.version.matches(version) => {
                    selected.insert(optional.key.clone(), version.clone());
                }
                Some(_) => return Err(HandshakeError::Feature(optional.key.clone())),
                None => {}
            }
        }
        Ok(Selection {
            wire_version: VERSION,
            snapshot_digest: self.snapshot_digest,
            features: selected,
        })
    }
    fn check_selection(&self, selection: &Selection) -> Result<(), HandshakeError> {
        if selection.wire_version != VERSION {
            return Err(HandshakeError::Version(selection.wire_version));
        }
        if selection.snapshot_digest != self.snapshot_digest {
            return Err(HandshakeError::Snapshot);
        }
        for requirement in &self.required {
            if !selection
                .features
                .get(&requirement.key)
                .is_some_and(|version| requirement.version.matches(version))
            {
                return Err(HandshakeError::Feature(requirement.key.clone()));
            }
        }
        for (key, version) in &selection.features {
            let declared = self
                .required
                .iter()
                .chain(&self.optional)
                .find(|feature| &feature.key == key)
                .ok_or(HandshakeError::Requirements)?;
            if !declared.version.matches(version) {
                return Err(HandshakeError::Feature(key.clone()));
            }
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ServerPhase {
    Offered,
    Selected,
    SnapshotSent,
    Ready,
    Failed,
}
pub struct ServerHandshake {
    offer: Offer,
    deadline: Instant,
    phase: ServerPhase,
}
impl ServerHandshake {
    pub fn new(offer: Offer, now: Instant, timeout: Duration) -> Result<Self, HandshakeError> {
        offer.validate()?;
        let deadline = now
            .checked_add(timeout)
            .ok_or(HandshakeError::Requirements)?;
        Ok(Self {
            offer,
            deadline,
            phase: ServerPhase::Offered,
        })
    }
    #[must_use]
    pub const fn offer(&self) -> &Offer {
        &self.offer
    }
    fn check(&mut self, now: Instant, phase: ServerPhase) -> Result<(), HandshakeError> {
        if self.phase == ServerPhase::Failed {
            return Err(HandshakeError::Phase);
        }
        if now >= self.deadline && self.phase != ServerPhase::Ready {
            self.phase = ServerPhase::Failed;
            return Err(HandshakeError::Timeout);
        }
        if self.phase != phase {
            self.phase = ServerPhase::Failed;
            return Err(HandshakeError::Phase);
        }
        Ok(())
    }
    pub fn accept_selection(
        &mut self,
        selection: &Selection,
        now: Instant,
    ) -> Result<(), HandshakeError> {
        self.check(now, ServerPhase::Offered)?;
        if let Err(error) = self.offer.check_selection(selection) {
            self.phase = ServerPhase::Failed;
            return Err(error);
        }
        self.phase = ServerPhase::Selected;
        Ok(())
    }
    pub fn snapshot_sent(&mut self, now: Instant) -> Result<(), HandshakeError> {
        self.check(now, ServerPhase::Selected)?;
        self.phase = ServerPhase::SnapshotSent;
        Ok(())
    }
    pub fn accept_ready(&mut self, ready: Ready, now: Instant) -> Result<(), HandshakeError> {
        self.check(now, ServerPhase::SnapshotSent)?;
        if ready.snapshot_digest != self.offer.snapshot_digest {
            self.phase = ServerPhase::Failed;
            return Err(HandshakeError::Snapshot);
        }
        self.phase = ServerPhase::Ready;
        Ok(())
    }
    #[must_use]
    pub fn can_send_world(&self) -> bool {
        self.phase == ServerPhase::Ready
    }
    pub fn check_timeout(&mut self, now: Instant) -> Result<(), HandshakeError> {
        if self.phase == ServerPhase::Ready {
            return Ok(());
        }
        if now >= self.deadline {
            self.phase = ServerPhase::Failed;
            return Err(HandshakeError::Timeout);
        }
        if self.phase == ServerPhase::Failed {
            return Err(HandshakeError::Phase);
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClientPhase {
    Selected,
    Resources,
    Ready,
    Failed,
}
pub struct ClientHandshake {
    offer: Offer,
    selection: Selection,
    phase: ClientPhase,
    snapshot: Option<Snapshot>,
}
impl ClientHandshake {
    pub fn new(
        offer: Offer,
        protocol: i32,
        base: [u8; 32],
        features: &BTreeMap<String, Version>,
    ) -> Result<Self, HandshakeError> {
        let selection = offer.select(protocol, base, features)?;
        Ok(Self {
            offer,
            selection,
            phase: ClientPhase::Selected,
            snapshot: None,
        })
    }
    #[must_use]
    pub const fn selection(&self) -> &Selection {
        &self.selection
    }
    pub fn receive_snapshot(
        &mut self,
        payload: &[u8],
        limits: &Limits,
    ) -> Result<&Snapshot, HandshakeError> {
        if self.phase != ClientPhase::Selected {
            self.phase = ClientPhase::Failed;
            return Err(HandshakeError::Phase);
        }
        let decoded = decode_snapshot(payload, limits);
        let (snapshot, digest) = match decoded {
            Ok(value) => value,
            Err(error) => {
                self.phase = ClientPhase::Failed;
                return Err(error.into());
            }
        };
        if digest != self.offer.snapshot_digest
            || snapshot.minecraft_protocol != self.offer.minecraft_protocol
            || snapshot.base_fingerprint != self.offer.base_fingerprint
            || snapshot.registry_fingerprint != self.offer.registry_fingerprint
            || snapshot.pack_fingerprint != self.offer.pack_fingerprint
        {
            self.phase = ClientPhase::Failed;
            return Err(HandshakeError::Snapshot);
        }
        self.phase = ClientPhase::Resources;
        Ok(self.snapshot.insert(snapshot))
    }
    /// Invoke only after the caller has validated and loaded required assets/modules.
    pub fn resources_ready(&mut self) -> Result<Ready, HandshakeError> {
        if self.phase != ClientPhase::Resources {
            self.phase = ClientPhase::Failed;
            return Err(HandshakeError::Phase);
        }
        self.phase = ClientPhase::Ready;
        Ok(Ready {
            snapshot_digest: self.offer.snapshot_digest,
        })
    }
    #[must_use]
    pub fn active_snapshot(&self) -> Option<&Snapshot> {
        if self.phase == ClientPhase::Ready {
            self.snapshot.as_ref()
        } else {
            None
        }
    }
}

const CONTROL_LIMIT: usize = 64 * 1024;
fn control(magic: [u8; 8], body: Vec<u8>) -> Result<Vec<u8>, HandshakeError> {
    if body.len() > CONTROL_LIMIT {
        return Err(WireError::Limit.into());
    }
    let mut output = Vec::with_capacity(body.len() + 12);
    output.extend(magic);
    output.extend((body.len() as u32).to_be_bytes());
    output.extend(body);
    Ok(output)
}
fn control_reader(payload: &[u8], magic: [u8; 8]) -> Result<super::Reader<'_>, HandshakeError> {
    if payload.len() < 12 || payload.len() - 12 > CONTROL_LIMIT {
        return Err(WireError::Limit.into());
    }
    let mut reader = super::Reader {
        bytes: payload,
        budget: CONTROL_LIMIT * 4,
        states: 0,
    };
    if reader.take(8)? != magic {
        return Err(WireError::Malformed.into());
    }
    let size = reader.u32()? as usize;
    if size != reader.bytes.len() {
        return Err(WireError::Malformed.into());
    }
    Ok(reader)
}
pub fn encode_offer(offer: &Offer) -> Result<Vec<u8>, HandshakeError> {
    offer.validate()?;
    let mut writer = super::Writer {
        bytes: Vec::new(),
        limit: CONTROL_LIMIT,
    };
    writer.u32(offer.wire_version)?;
    writer.u32(offer.minecraft_protocol as u32)?;
    for hash in [
        &offer.base_fingerprint,
        &offer.registry_fingerprint,
        &offer.pack_fingerprint,
        &offer.snapshot_digest,
    ] {
        writer.raw(hash)?;
    }
    write_features(&mut writer, &offer.required)?;
    // Version 2 only appends the optional list; offers without one stay version 1.
    if offer.optional.is_empty() {
        return control(OFFER_V1, writer.bytes);
    }
    write_features(&mut writer, &offer.optional)?;
    control(OFFER_V2, writer.bytes)
}
const OFFER_V1: [u8; 8] = *b"PUMPOFR1";
const OFFER_V2: [u8; 8] = *b"PUMPOFR2";
fn write_features(
    writer: &mut super::Writer,
    features: &[FeatureRequirement],
) -> Result<(), HandshakeError> {
    let mut features: Vec<_> = features.iter().collect();
    features.sort_by(|a, b| a.key.cmp(&b.key));
    writer.count(features.len())?;
    for feature in features {
        writer.text(&feature.key)?;
        writer.text(&feature.version.to_string())?;
    }
    Ok(())
}
fn read_features(
    reader: &mut super::Reader<'_>,
) -> Result<Vec<FeatureRequirement>, HandshakeError> {
    Ok(reader.list(128, 8, |reader| {
        let key = reader.text()?;
        let version = reader.text()?;
        if version.contains('+') {
            return Err(WireError::Definition("feature range build metadata"));
        }
        let version =
            VersionReq::parse(&version).map_err(|_| WireError::Definition("feature range"))?;
        Ok(FeatureRequirement { key, version })
    })?)
}
pub fn decode_offer(payload: &[u8]) -> Result<Offer, HandshakeError> {
    let v2 = payload.starts_with(&OFFER_V2);
    let mut reader = control_reader(payload, if v2 { OFFER_V2 } else { OFFER_V1 })?;
    let wire_version = reader.u32()?;
    let minecraft_protocol = reader.u32()? as i32;
    let base_fingerprint = reader.digest()?;
    let registry_fingerprint = reader.digest()?;
    let pack_fingerprint = reader.digest()?;
    let snapshot_digest = reader.digest()?;
    let required = read_features(&mut reader)?;
    let optional = if v2 {
        read_features(&mut reader)?
    } else {
        Vec::new()
    };
    if !reader.bytes.is_empty() {
        return Err(WireError::Malformed.into());
    }
    let offer = Offer {
        wire_version,
        minecraft_protocol,
        base_fingerprint,
        registry_fingerprint,
        pack_fingerprint,
        snapshot_digest,
        required,
        optional,
    };
    offer.validate()?;
    Ok(offer)
}
pub fn encode_selection(selection: &Selection) -> Result<Vec<u8>, HandshakeError> {
    if selection.features.len() > 128 || selection.wire_version != VERSION {
        return Err(HandshakeError::Requirements);
    }
    let mut writer = super::Writer {
        bytes: Vec::new(),
        limit: CONTROL_LIMIT,
    };
    writer.u32(selection.wire_version)?;
    writer.raw(&selection.snapshot_digest)?;
    writer.count(selection.features.len())?;
    for (key, version) in &selection.features {
        if !super::key(key) {
            return Err(HandshakeError::Requirements);
        }
        writer.text(key)?;
        writer.text(&version.to_string())?;
    }
    control(*b"PUMPSEL1", writer.bytes)
}
pub fn decode_selection(payload: &[u8]) -> Result<Selection, HandshakeError> {
    let mut reader = control_reader(payload, *b"PUMPSEL1")?;
    let wire_version = reader.u32()?;
    let snapshot_digest = reader.digest()?;
    let entries = reader.list(128, 8, |reader| {
        let key = reader.text()?;
        let version = Version::parse(&reader.text()?)
            .map_err(|_| WireError::Definition("feature version"))?;
        Ok((key, version))
    })?;
    let mut features = BTreeMap::new();
    for (key, value) in entries {
        if !super::key(&key) || features.insert(key, value).is_some() {
            return Err(HandshakeError::Requirements);
        }
    }
    if wire_version != VERSION {
        return Err(HandshakeError::Version(wire_version));
    }
    if !reader.bytes.is_empty() {
        return Err(WireError::Malformed.into());
    }
    Ok(Selection {
        wire_version,
        snapshot_digest,
        features,
    })
}
#[must_use]
pub fn encode_ready(ready: Ready) -> Vec<u8> {
    let mut bytes = b"PUMPRDY1".to_vec();
    bytes.extend(ready.snapshot_digest);
    bytes
}
pub fn decode_ready(payload: &[u8]) -> Result<Ready, HandshakeError> {
    if payload.len() != 40 || &payload[..8] != b"PUMPRDY1" {
        return Err(WireError::Malformed.into());
    }
    Ok(Ready {
        snapshot_digest: payload[8..].try_into().map_err(|_| WireError::Malformed)?,
    })
}
