#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use pumpkin_mod_wire::{
    configuration::{self, Frame},
    payload::{
        Direction, Phase, Registration,
        preplay::{self, Assembly, Context, Control, Error, Selection},
        selection::{Advertisement, Offer},
    },
};
use sha2::{Digest, Sha256};

const fn context() -> Context {
    Context {
        session: [1; 32],
        plan: [2; 32],
        invocation: 3,
    }
}
fn offer() -> Offer {
    Offer {
        format: 1,
        session: [1; 32],
        channels: [Direction::ToServer, Direction::ToClient]
            .into_iter()
            .map(|direction| Advertisement {
                registration: Registration {
                    key: "example:echo".into(),
                    version: 2,
                    phase: Phase::Play,
                    direction,
                    max_bytes: 1024,
                },
                versions: [1, 2].into(),
                required: true,
            })
            .collect(),
    }
}
#[test]
fn selection_is_symmetric_scoped_and_never_trusts_peer_tables() {
    let local = offer();
    let mut peer = local.clone();
    for row in &mut peer.channels {
        row.versions = [1].into();
        row.registration.version = 1;
        row.registration.max_bytes = 512;
    }
    let selection = Selection::select(context(), &local, &peer).unwrap();
    let reverse = Selection::select(context(), &peer, &local).unwrap();
    assert_eq!(selection.digest(), reverse.digest());
    assert_eq!(selection.to_server()[0].version, 1);
    assert_eq!(selection.to_client()[0].max_bytes, 512);
    selection.confirm(context(), reverse.digest()).unwrap();
    let mut foreign = context();
    foreign.invocation += 1;
    assert_eq!(
        selection.confirm(foreign, selection.digest()),
        Err(Error::Identity)
    );
    assert_eq!(selection.confirm(context(), [9; 32]), Err(Error::Identity));
    let empty = Offer {
        channels: vec![],
        ..peer
    };
    assert!(matches!(
        Selection::select(context(), &local, &empty),
        Err(Error::Capabilities)
    ));
}
#[test]
fn maximum_offer_survives_chunking_and_envelope_overhead_is_separately_bounded() {
    let mut bytes = offer().encode().unwrap();
    bytes.resize(preplay::OFFER_BYTES, b' ');
    let begin = Control::Begin {
        context: context(),
        total: bytes.len() as u32,
        digest: Sha256::digest(&bytes).into(),
    };
    let mut assembly = Assembly::begin(context(), &begin, 0).unwrap();
    let mut output = None;
    let mut total = Frame::NativePayload { control: begin }
        .encode()
        .unwrap()
        .len();
    for (index, data) in bytes.chunks(preplay::CHUNK).enumerate() {
        let control = Control::Chunk {
            context: context(),
            offset: (index * preplay::CHUNK) as u32,
            data: data.to_vec(),
        };
        let frame = Frame::NativePayload {
            control: control.clone(),
        };
        let encoded = frame.encode().unwrap();
        assert!(encoded.len() <= configuration::MAX_BYTES);
        assert_eq!(Frame::decode(&encoded).unwrap(), frame);
        total += encoded.len();
        output = assembly.push(&control, index as u64).unwrap();
    }
    assert_eq!(output.unwrap(), offer());
    assert!(total > preplay::OFFER_BYTES); // JSON envelopes are not charged as offer bytes.
    assert!(total < preplay::MAX_OUTPUT_BYTES);
    assert_eq!(assembly.poll(100), Err(Error::Closed));
    assert!(preplay::offer_frames(context(), &offer()).unwrap().len() >= 2);
}
#[test]
fn duplicate_out_of_order_wrong_context_digest_and_deadline_cannot_revive_assembly() {
    let frames = preplay::offer_frames(context(), &offer()).unwrap();
    let mut wrong = frames[1].clone();
    if let Control::Chunk { offset, .. } = &mut wrong {
        *offset = 1;
    }
    let mut assembly = Assembly::begin(context(), &frames[0], 0).unwrap();
    assert_eq!(assembly.push(&wrong, 1), Err(Error::Malformed));
    assert_eq!(assembly.push(&frames[1], 2), Err(Error::Closed));
    let mut assembly = Assembly::begin(context(), &frames[0], 0).unwrap();
    assert_eq!(
        assembly.push(&frames[1], preplay::ASSEMBLY_MS),
        Err(Error::Timeout)
    );
    let mut foreign = frames[1].clone();
    if let Control::Chunk { context, .. } = &mut foreign {
        context.session = [8; 32];
    }
    let mut assembly = Assembly::begin(context(), &frames[0], 0).unwrap();
    assert_eq!(assembly.push(&foreign, 0), Err(Error::Identity));
    let mut begin = frames[0].clone();
    if let Control::Begin { digest, .. } = &mut begin {
        *digest = [9; 32];
    }
    let mut assembly = Assembly::begin(context(), &begin, 0).unwrap();
    assert_eq!(assembly.push(&frames[1], 0), Err(Error::Malformed));
    let mut oversized = frames[0].clone();
    if let Control::Begin { total, .. } = &mut oversized {
        *total += preplay::OFFER_BYTES as u32;
    }
    assert!(Assembly::begin(context(), &oversized, 0).is_err());
}
