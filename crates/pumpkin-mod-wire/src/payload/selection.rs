//! Explicit capability intersection; peer advertisements never activate a local channel.
use super::{Direction, Error, MAX_CHANNELS, Phase, Registration};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const CHANNEL: &str = "pumpkin:payload_selection_v1";
pub const MAX_BYTES: usize = 65536;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Advertisement {
    pub registration: Registration,
    /// Explicitly supported codec versions, including registration.version.
    pub versions: BTreeSet<u32>,
    pub required: bool,
}
impl Advertisement {
    fn validate(&self) -> Result<(), Error> {
        self.registration.validate()?;
        if self.versions.is_empty()
            || self.versions.len() > 16
            || self.versions.contains(&0)
            || !self.versions.contains(&self.registration.version)
        {
            return Err(Error::Registration);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Offer {
    pub format: u32,
    pub session: [u8; 32],
    pub channels: Vec<Advertisement>,
}
impl Offer {
    pub fn validate(&self) -> Result<(), Error> {
        if self.format != 1 || self.session == [0; 32] || self.channels.len() > MAX_CHANNELS {
            return Err(Error::Registration);
        }
        let mut keys = BTreeSet::new();
        for channel in &self.channels {
            channel.validate()?;
            if !keys.insert((
                &channel.registration.key,
                channel.registration.phase as u8,
                channel.registration.direction as u8,
            )) {
                return Err(Error::Registration);
            }
        }
        Ok(())
    }
    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        self.validate()?;
        let bytes = serde_json::to_vec(self).map_err(|_| Error::Malformed)?;
        if bytes.len() > MAX_BYTES {
            return Err(Error::Malformed);
        }
        Ok(bytes)
    }
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() > MAX_BYTES {
            return Err(Error::Malformed);
        }
        let offer: Self = serde_json::from_slice(bytes).map_err(|_| Error::Malformed)?;
        offer.validate()?;
        Ok(offer)
    }
    /// Local must contain only locally approved handlers and codecs. A matching peer
    /// claim conveys compatibility, not authentication of a mod or executable.
    pub fn select(
        &self,
        peer: &Self,
        phase: Phase,
        direction: Direction,
    ) -> Result<Vec<Registration>, Error> {
        self.validate()?;
        peer.validate()?;
        if self.session != peer.session {
            return Err(Error::Session);
        }
        let for_role = |c: &&Advertisement| {
            c.registration.phase == phase && c.registration.direction == direction
        };
        let local: BTreeMap<_, _> = self
            .channels
            .iter()
            .filter(for_role)
            .map(|c| (&c.registration.key, c))
            .collect();
        let remote: BTreeMap<_, _> = peer
            .channels
            .iter()
            .filter(for_role)
            .map(|c| (&c.registration.key, c))
            .collect();
        let mut selected = Vec::new();
        for (key, channel) in &local {
            let compatible = remote.get(key).and_then(|other| {
                channel
                    .versions
                    .intersection(&other.versions)
                    .last()
                    .map(|version| {
                        let mut registration = channel.registration.clone();
                        registration.version = *version;
                        registration.max_bytes =
                            registration.max_bytes.min(other.registration.max_bytes);
                        registration
                    })
            });
            match compatible {
                Some(registration) => selected.push(registration),
                None if channel.required || remote.get(key).is_some_and(|c| c.required) => {
                    return Err(Error::Unsolicited);
                }
                None => {}
            }
        }
        if remote
            .iter()
            .any(|(key, channel)| channel.required && !local.contains_key(key))
        {
            return Err(Error::Unsolicited);
        }
        Ok(selected)
    }
}
