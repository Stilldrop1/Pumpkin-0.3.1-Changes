//! Client report of synced registry entries it cannot adopt: something is
//! missing on its side. The server refuses the connection and lists them.
use crate::WireError;

pub const MISSING_CHANNEL: &str = "pumpkin:registry_missing_v1";
pub const MAX_ENTRIES: usize = 1024;
pub const MAX_BYTES: usize = 64 * 1024;
const MAGIC: &[u8; 8] = b"PUMPMIS1";
const MAX_TEXT: usize = 257;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct MissingEntry {
    pub registry: String,
    pub entry: String,
}

fn put(out: &mut Vec<u8>, text: &str) -> Result<(), WireError> {
    if text.is_empty() || text.len() > MAX_TEXT {
        return Err(WireError::Limit);
    }
    out.extend(
        u32::try_from(text.len())
            .map_err(|_| WireError::Limit)?
            .to_be_bytes(),
    );
    out.extend(text.as_bytes());
    Ok(())
}

pub fn encode_missing(entries: &[MissingEntry]) -> Result<Vec<u8>, WireError> {
    if entries.is_empty() || entries.len() > MAX_ENTRIES {
        return Err(WireError::Limit);
    }
    let mut out = MAGIC.to_vec();
    out.extend(
        u32::try_from(entries.len())
            .map_err(|_| WireError::Limit)?
            .to_be_bytes(),
    );
    for entry in entries {
        put(&mut out, &entry.registry)?;
        put(&mut out, &entry.entry)?;
    }
    if out.len() > MAX_BYTES {
        return Err(WireError::Limit);
    }
    Ok(out)
}

fn take<'a>(bytes: &mut &'a [u8], n: usize) -> Result<&'a [u8], WireError> {
    let (head, tail) = bytes.split_at_checked(n).ok_or(WireError::Malformed)?;
    *bytes = tail;
    Ok(head)
}

fn count(bytes: &mut &[u8]) -> Result<usize, WireError> {
    let raw: [u8; 4] = take(bytes, 4)?
        .try_into()
        .map_err(|_| WireError::Malformed)?;
    usize::try_from(u32::from_be_bytes(raw)).map_err(|_| WireError::Malformed)
}

fn text(bytes: &mut &[u8]) -> Result<String, WireError> {
    let len = count(bytes)?;
    if len == 0 || len > MAX_TEXT {
        return Err(WireError::Limit);
    }
    String::from_utf8(take(bytes, len)?.to_vec()).map_err(|_| WireError::Malformed)
}

pub fn decode_missing(payload: &[u8]) -> Result<Vec<MissingEntry>, WireError> {
    if payload.len() > MAX_BYTES {
        return Err(WireError::Limit);
    }
    let mut bytes = payload;
    if take(&mut bytes, 8)? != MAGIC {
        return Err(WireError::Malformed);
    }
    let n = count(&mut bytes)?;
    if n == 0 || n > MAX_ENTRIES {
        return Err(WireError::Limit);
    }
    let mut entries = Vec::with_capacity(n);
    for _ in 0..n {
        let registry = text(&mut bytes)?;
        let entry = text(&mut bytes)?;
        entries.push(MissingEntry { registry, entry });
    }
    if !bytes.is_empty() {
        return Err(WireError::Malformed);
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_entries_round_trip_and_reject_trailing_bytes() -> Result<(), WireError> {
        let entries = vec![MissingEntry {
            registry: "schema_mod:gems".into(),
            entry: "schema_mod:ruby".into(),
        }];
        let mut bytes = encode_missing(&entries)?;
        assert_eq!(decode_missing(&bytes)?, entries);
        bytes.push(0);
        assert!(decode_missing(&bytes).is_err());
        assert!(encode_missing(&[]).is_err());
        Ok(())
    }
}
