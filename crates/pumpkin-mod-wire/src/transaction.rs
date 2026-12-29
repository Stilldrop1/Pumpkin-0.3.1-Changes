//! Bounded opt-in durable general-root requests. Native fallback is not implicit.
use crate::{Reader, WireError, Writer};
use sha2::{Digest, Sha256};

pub const REQUEST_CHANNEL: &str = "pumpkin:transaction_request_v1";
pub const RESULT_CHANNEL: &str = "pumpkin:transaction_result_v1";
pub const SUPPORT_CHANNEL: &str = "pumpkin:transaction_support_v1";
pub const MAX_BYTES: usize = 512;
pub const MAX_UNACKNOWLEDGED: u64 = 4096;
const MAGIC: &[u8; 8] = b"PUMPTXN1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UseRequest {
    pub root: [u8; 16],
    pub pack: [u8; 32],
    pub stream: [u8; 16],
    pub sequence: u64,
    pub dimension: String,
    pub position: [i32; 3],
    pub hand: u8,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClientMessage {
    History {
        root: [u8; 16],
        stream: [u8; 16],
        sequence: u64,
    },
    Probe {
        session: [u8; 32],
    },
    Use(UseRequest),
    Acknowledge {
        root: [u8; 16],
        stream: [u8; 16],
        through: u64,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Support {
    pub accepts_new: bool,
    pub stream: [u8; 16],
    pub next_sequence: u64,
    pub acknowledged: u64,
    pub root: [u8; 16],
    pub pack: [u8; 32],
    /// Binds this offer to the already installed readiness challenge.
    pub session: [u8; 32],
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Committed(u64),
    Accepted(u64),
    Acknowledged,
    Conflict,
    Denied,
    Simulated,
    Unsupported,
    WrongPack,
    WrongDimension,
    RecoveryRequired,
    NotReady,
    WrongRoot,
    InvalidRequest,
    Unknown,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerMessage {
    Support(Support),
    Receipt(Receipt),
}
pub fn decode_server(channel: &str, bytes: &[u8]) -> Result<ServerMessage, WireError> {
    match channel {
        SUPPORT_CHANNEL => decode_support(bytes).map(ServerMessage::Support),
        RESULT_CHANNEL => decode_receipt(bytes).map(ServerMessage::Receipt),
        _ => Err(WireError::Malformed),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReceiptKind {
    Use,
    Acknowledge,
    History,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Receipt {
    pub kind: ReceiptKind,
    pub fingerprint: Option<[u8; 32]>,
    pub root: [u8; 16],
    pub stream: [u8; 16],
    pub request: u64,
    pub outcome: Outcome,
}
fn identity(root: [u8; 16], stream: [u8; 16], sequence: u64) -> Result<(), WireError> {
    if root == [0; 16] || stream == [0; 16] || sequence == 0 || sequence == u64::MAX {
        return Err(WireError::Malformed);
    }
    Ok(())
}
fn writer(kind: u8) -> Result<Writer, WireError> {
    let mut writer = Writer {
        bytes: Vec::new(),
        limit: MAX_BYTES,
    };
    writer.raw(MAGIC)?;
    writer.raw(&[kind])?;
    Ok(writer)
}
fn reader(bytes: &[u8], kind: u8) -> Result<Reader<'_>, WireError> {
    if bytes.len() > MAX_BYTES {
        return Err(WireError::Limit);
    }
    let mut reader = Reader {
        bytes,
        budget: MAX_BYTES,
        states: 0,
    };
    if reader.take(8)? != MAGIC || reader.byte()? != kind {
        return Err(WireError::Malformed);
    }
    Ok(reader)
}
fn array<const N: usize>(reader: &mut Reader<'_>) -> Result<[u8; N], WireError> {
    reader.take(N)?.try_into().map_err(|_| WireError::Malformed)
}
fn sequence(reader: &mut Reader<'_>) -> Result<u64, WireError> {
    Ok(u64::from_be_bytes(array(reader)?))
}
const fn finish(reader: &Reader<'_>) -> Result<(), WireError> {
    if reader.bytes.is_empty() {
        Ok(())
    } else {
        Err(WireError::Malformed)
    }
}
impl UseRequest {
    pub fn fingerprint(&self) -> Result<[u8; 32], WireError> {
        let mut digest = Sha256::new();
        digest.update(b"pumpkin-general-use-v1\0");
        digest.update(encode_client(&ClientMessage::Use(self.clone()))?);
        Ok(digest.finalize().into())
    }
}
pub fn encode_client(message: &ClientMessage) -> Result<Vec<u8>, WireError> {
    if let ClientMessage::Probe { session } = message {
        if *session == [0; 32] {
            return Err(WireError::Malformed);
        }
        let mut out = writer(2)?;
        out.raw(session)?;
        return Ok(out.bytes);
    }
    let (root, stream, seq, kind) = match message {
        ClientMessage::Probe { .. } => return Err(WireError::Malformed),
        ClientMessage::Use(request) => (request.root, request.stream, request.sequence, 0),
        ClientMessage::History {
            root,
            stream,
            sequence,
        } => (*root, *stream, *sequence, 3),
        ClientMessage::Acknowledge {
            root,
            stream,
            through,
        } => (*root, *stream, *through, 1),
    };
    identity(root, stream, seq)?;
    let mut out = writer(kind)?;
    out.raw(&root)?;
    out.raw(&stream)?;
    out.raw(&seq.to_be_bytes())?;
    if let ClientMessage::Use(request) = message {
        if request.hand > 1 || !crate::key(&request.dimension) {
            return Err(WireError::Malformed);
        }
        out.raw(&request.pack)?;
        out.text(&request.dimension)?;
        for coordinate in request.position {
            out.raw(&coordinate.to_be_bytes())?;
        }
        out.raw(&[request.hand])?;
    }
    Ok(out.bytes)
}
pub fn decode_client(bytes: &[u8]) -> Result<ClientMessage, WireError> {
    let kind = *bytes.get(8).ok_or(WireError::Malformed)?;
    if kind > 3 {
        return Err(WireError::Malformed);
    }
    let mut input = reader(bytes, kind)?;
    if kind == 2 {
        let session = array(&mut input)?;
        finish(&input)?;
        if session == [0; 32] {
            return Err(WireError::Malformed);
        }
        return Ok(ClientMessage::Probe { session });
    }
    let root = array(&mut input)?;
    let stream = array(&mut input)?;
    let sequence = sequence(&mut input)?;
    identity(root, stream, sequence)?;
    let message = if kind == 3 {
        ClientMessage::History {
            root,
            stream,
            sequence,
        }
    } else if kind == 0 {
        let pack = array(&mut input)?;
        let dimension = input.text()?;
        let mut position = [0; 3];
        for coordinate in &mut position {
            *coordinate = i32::from_be_bytes(array(&mut input)?);
        }
        let hand = input.byte()?;
        if hand > 1 || !crate::key(&dimension) {
            return Err(WireError::Malformed);
        }
        ClientMessage::Use(UseRequest {
            root,
            pack,
            stream,
            sequence,
            dimension,
            position,
            hand,
        })
    } else {
        ClientMessage::Acknowledge {
            root,
            stream,
            through: sequence,
        }
    };
    finish(&input)?;
    Ok(message)
}
pub fn encode_support(support: Support) -> Result<Vec<u8>, WireError> {
    if support.root == [0; 16]
        || support.session == [0; 32]
        || support.stream == [0; 16]
        || support.next_sequence == 0
        || support.acknowledged >= support.next_sequence
        || support.next_sequence - support.acknowledged - 1 > MAX_UNACKNOWLEDGED
    {
        return Err(WireError::Malformed);
    }
    let mut out = writer(128)?;
    out.raw(&support.root)?;
    out.raw(&support.pack)?;
    out.raw(&support.session)?;
    out.raw(&support.stream)?;
    out.raw(&support.next_sequence.to_be_bytes())?;
    out.raw(&support.acknowledged.to_be_bytes())?;
    out.raw(&[u8::from(support.accepts_new)])?;
    Ok(out.bytes)
}
pub fn decode_support(bytes: &[u8]) -> Result<Support, WireError> {
    let mut input = reader(bytes, 128)?;
    let support = Support {
        root: array(&mut input)?,
        pack: array(&mut input)?,
        session: array(&mut input)?,
        stream: array(&mut input)?,
        next_sequence: sequence(&mut input)?,
        acknowledged: sequence(&mut input)?,
        accepts_new: match input.byte()? {
            0 => false,
            1 => true,
            _ => return Err(WireError::Malformed),
        },
    };
    finish(&input)?;
    if support.root == [0; 16]
        || support.session == [0; 32]
        || support.stream == [0; 16]
        || support.next_sequence == 0
        || support.acknowledged >= support.next_sequence
        || support.next_sequence - support.acknowledged - 1 > MAX_UNACKNOWLEDGED
    {
        return Err(WireError::Malformed);
    }
    Ok(support)
}
pub fn encode_receipt(receipt: Receipt) -> Result<Vec<u8>, WireError> {
    match receipt.kind {
        ReceiptKind::Use
            if receipt.fingerprint.is_none() || receipt.outcome == Outcome::Unknown =>
        {
            return Err(WireError::Malformed);
        }
        ReceiptKind::Acknowledge if receipt.fingerprint.is_some() => {
            return Err(WireError::Malformed);
        }
        ReceiptKind::History
            if receipt.fingerprint.is_none()
                && matches!(
                    receipt.outcome,
                    Outcome::Accepted(_) | Outcome::Committed(_)
                ) =>
        {
            return Err(WireError::Malformed);
        }
        _ => {}
    }
    identity(receipt.root, receipt.stream, receipt.request)?;
    let mut out = writer(129)?;
    out.raw(&receipt.root)?;
    out.raw(&receipt.stream)?;
    out.raw(&receipt.request.to_be_bytes())?;
    out.raw(&[match receipt.kind {
        ReceiptKind::Use => 0,
        ReceiptKind::Acknowledge => 1,
        ReceiptKind::History => 2,
    }])?;
    out.raw(&[u8::from(receipt.fingerprint.is_some())])?;
    if let Some(fingerprint) = receipt.fingerprint {
        out.raw(&fingerprint)?;
    }
    let (kind, decision) = match receipt.outcome {
        Outcome::Committed(sequence) => (0, Some(sequence)),
        Outcome::Accepted(sequence) => (1, Some(sequence)),
        Outcome::Acknowledged => (2, None),
        Outcome::Conflict => (3, None),
        Outcome::Denied => (4, None),
        Outcome::Simulated => (5, None),
        Outcome::Unsupported => (6, None),
        Outcome::WrongPack => (7, None),
        Outcome::WrongDimension => (8, None),
        Outcome::RecoveryRequired => (9, None),
        Outcome::NotReady => (10, None),
        Outcome::WrongRoot => (11, None),
        Outcome::InvalidRequest => (12, None),
        Outcome::Unknown => (13, None),
    };
    out.raw(&[kind])?;
    if let Some(sequence) = decision {
        if sequence == 0 || sequence == u64::MAX {
            return Err(WireError::Malformed);
        }
        out.raw(&sequence.to_be_bytes())?;
    }
    Ok(out.bytes)
}
pub fn decode_receipt(bytes: &[u8]) -> Result<Receipt, WireError> {
    let mut input = reader(bytes, 129)?;
    let root = array(&mut input)?;
    let stream = array(&mut input)?;
    let request = sequence(&mut input)?;
    identity(root, stream, request)?;
    let receipt_kind = match input.byte()? {
        0 => ReceiptKind::Use,
        1 => ReceiptKind::Acknowledge,
        2 => ReceiptKind::History,
        _ => return Err(WireError::Malformed),
    };
    let fingerprint = match input.byte()? {
        0 => None,
        1 => Some(array(&mut input)?),
        _ => return Err(WireError::Malformed),
    };
    let kind = input.byte()?;
    let outcome = match kind {
        0 | 1 => {
            let decision = sequence(&mut input)?;
            if decision == 0 || decision == u64::MAX {
                return Err(WireError::Malformed);
            }
            if kind == 0 {
                Outcome::Committed(decision)
            } else {
                Outcome::Accepted(decision)
            }
        }
        2 => Outcome::Acknowledged,
        3 => Outcome::Conflict,
        4 => Outcome::Denied,
        5 => Outcome::Simulated,
        6 => Outcome::Unsupported,
        7 => Outcome::WrongPack,
        8 => Outcome::WrongDimension,
        9 => Outcome::RecoveryRequired,
        10 => Outcome::NotReady,
        11 => Outcome::WrongRoot,
        12 => Outcome::InvalidRequest,
        13 => Outcome::Unknown,
        _ => return Err(WireError::Malformed),
    };
    finish(&input)?;
    let receipt = Receipt {
        kind: receipt_kind,
        fingerprint,
        root,
        stream,
        request,
        outcome,
    };
    encode_receipt(receipt)?;
    Ok(receipt)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn canonical_command_is_bounded_and_fingerprint_binds_actual_action() {
        let request = UseRequest {
            root: [1; 16],
            pack: [2; 32],
            stream: [3; 16],
            sequence: 4,
            dimension: "minecraft:overworld".into(),
            position: [-1, 64, 2],
            hand: 1,
        };
        let message = ClientMessage::Use(request.clone());
        let bytes = encode_client(&message).unwrap();
        assert_eq!(bytes.len(), 117);
        assert_eq!(&bytes[..9], b"PUMPTXN1\0");
        assert_eq!(&bytes[41..49], &4u64.to_be_bytes());
        assert_eq!(
            &bytes[104..116],
            &[255, 255, 255, 255, 0, 0, 0, 64, 0, 0, 0, 2]
        );
        assert_eq!(bytes[116], 1);
        assert_eq!(decode_client(&bytes).unwrap(), message);
        for size in 0..bytes.len() {
            assert!(decode_client(&bytes[..size]).is_err());
        }
        let mut changed = request.clone();
        changed.position[0] = 0;
        assert_ne!(
            request.fingerprint().unwrap(),
            changed.fingerprint().unwrap()
        );
        changed = request.clone();
        changed.pack = [4; 32];
        assert_ne!(
            request.fingerprint().unwrap(),
            changed.fingerprint().unwrap()
        );
        let mut trailing = bytes.clone();
        trailing.push(0);
        assert!(decode_client(&trailing).is_err());
        let mut huge = bytes.clone();
        huge[81..85].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(matches!(decode_client(&huge), Err(WireError::Limit)));
        let mut bad = bytes;
        bad[116] = 2;
        assert!(decode_client(&bad).is_err());
        assert!(matches!(
            decode_client(&vec![0; MAX_BYTES + 1]),
            Err(WireError::Malformed | WireError::Limit)
        ));
    }
    #[test]
    fn receipt_and_support_reject_wrong_direction_trailing_or_truncated_frames() {
        let receipt = Receipt {
            kind: ReceiptKind::Use,
            fingerprint: Some([5; 32]),
            root: [1; 16],
            stream: [3; 16],
            request: 4,
            outcome: Outcome::Accepted(7),
        };
        let bytes = encode_receipt(receipt).unwrap();
        assert_eq!(bytes.len(), 92);
        assert_eq!(bytes[49], 0);
        assert_eq!(bytes[50], 1);
        assert_eq!(&bytes[51..83], &[5; 32]);
        assert_eq!(bytes[83], 1);
        assert_eq!(&bytes[84..], &7u64.to_be_bytes());
        assert_eq!(decode_receipt(&bytes).unwrap(), receipt);
        assert!(decode_client(&bytes).is_err());
        for size in 0..bytes.len() {
            assert!(decode_receipt(&bytes[..size]).is_err());
        }
        let mut trailing = bytes;
        trailing.push(0);
        assert!(decode_receipt(&trailing).is_err());
        let support = Support {
            accepts_new: true,
            stream: [3; 16],
            next_sequence: 5,
            acknowledged: 2,
            root: [1; 16],
            pack: [2; 32],
            session: [4; 32],
        };
        let bytes = encode_support(support).unwrap();
        assert_eq!(decode_support(&bytes).unwrap(), support);
        assert!(decode_receipt(&bytes).is_err());
        let ack = ClientMessage::Acknowledge {
            root: [1; 16],
            stream: [3; 16],
            through: 4,
        };
        assert_eq!(decode_client(&encode_client(&ack).unwrap()).unwrap(), ack);
    }
}
