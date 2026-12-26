#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use pumpkin_mod_wire::payload::{self, Direction, Error, Phase, Receiver, Registration};

fn registration() -> Registration {
    Registration {
        key: "demo:ping".into(),
        version: 2,
        phase: Phase::Play,
        direction: Direction::ToServer,
        max_bytes: payload::MAX_MESSAGE,
    }
}
fn receiver() -> Receiver {
    Receiver::new(
        [1; 32],
        Phase::Play,
        Direction::ToServer,
        vec![registration()],
    )
    .unwrap()
}
fn hex(input: &str) -> Vec<u8> {
    input
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

#[test]
fn independent_wire_vector_and_truncations() {
    // Fixed PMP1 header: session1, sequence7, version2, play/to-server, key9,
    // total3, offset0, fragment3; then UTF8 key and raw bytes.
    let mut expected = b"PMP1".to_vec();
    expected.extend([1; 32]);
    expected.extend(hex(
        "00000000000000070000000201000009000000030000000000000003",
    ));
    expected.extend(b"demo:pingabc");
    let declaration = registration();
    let fragment = payload::split([1; 32], 7, &declaration, b"abc")
        .unwrap()
        .remove(0);
    assert_eq!(fragment.encode().unwrap(), expected);
    assert_eq!(payload::decode(&expected).unwrap(), fragment);
    for len in 0..expected.len() {
        assert_eq!(payload::decode(&expected[..len]), Err(Error::Malformed));
    }
    expected.push(0);
    assert_eq!(payload::decode(&expected), Err(Error::Malformed));
}

#[test]
fn bounded_assembly_replay_and_fail_closed_delivery() {
    let declaration = registration();
    let body = vec![42; payload::MAX_MESSAGE];
    let parts = payload::split([1; 32], 7, &declaration, &body).unwrap();
    let mut connection = receiver();
    for (index, fragment) in parts.iter().enumerate() {
        connection
            .receive(&fragment.encode().unwrap(), index as u64)
            .unwrap();
        if index + 1 != parts.len() {
            assert_eq!(connection.poll(index as u64).unwrap(), None);
        }
    }
    let received = connection.poll(20).unwrap().unwrap();
    assert_eq!(
        (
            received.sequence,
            received.key.as_str(),
            received.bytes.as_slice()
        ),
        (7, "demo:ping", body.as_slice())
    );
    let first = parts[0].encode().unwrap();
    assert_eq!(connection.receive(&first, 21), Err(Error::Replay));
    assert_eq!(connection.poll(21), Err(Error::Closed));

    let mut connection = receiver();
    let short = payload::split([1; 32], 1, &declaration, b"queued").unwrap()[0]
        .encode()
        .unwrap();
    connection.receive(&short, 0).unwrap();
    let wrong_session = payload::split([2; 32], 2, &declaration, b"untrusted").unwrap()[0]
        .encode()
        .unwrap();
    assert_eq!(connection.receive(&wrong_session, 0), Err(Error::Session));
    assert_eq!(connection.poll(0), Err(Error::Closed));
}

#[test]
fn deadline_unsolicited_and_aggregate_backpressure() {
    let declaration = registration();
    let large = vec![0; payload::MAX_FRAGMENT + 1];
    let fragment = payload::split([1; 32], 1, &declaration, &large).unwrap()[0]
        .encode()
        .unwrap();
    let mut connection = receiver();
    connection.receive(&fragment, 100).unwrap();
    assert_eq!(
        connection.poll(100 + payload::ASSEMBLY_TIMEOUT_MS),
        Err(Error::Timeout)
    );
    assert_eq!(connection.poll(100), Err(Error::Closed));

    let mut wrong = declaration.clone();
    wrong.phase = Phase::Configuration;
    let fragment = payload::split([1; 32], 1, &wrong, b"x").unwrap()[0]
        .encode()
        .unwrap();
    assert_eq!(receiver().receive(&fragment, 0), Err(Error::Unsolicited));
    let mut wrong = declaration.clone();
    wrong.version = 3;
    let fragment = payload::split([1; 32], 1, &wrong, b"x").unwrap()[0]
        .encode()
        .unwrap();
    assert_eq!(receiver().receive(&fragment, 0), Err(Error::Unsolicited));

    let mut connection = receiver();
    for sequence in 1..=payload::MAX_QUEUED as u64 {
        let fragment = payload::split([1; 32], sequence, &declaration, b"x").unwrap()[0]
            .encode()
            .unwrap();
        connection.receive(&fragment, 0).unwrap();
    }
    let fragment = payload::split([1; 32], 33, &declaration, b"x").unwrap()[0]
        .encode()
        .unwrap();
    assert_eq!(connection.receive(&fragment, 0), Err(Error::Backpressure));
    assert_eq!(connection.poll(0), Err(Error::Closed));
}

#[test]
fn selection_fallback_is_symmetric_and_never_enables_absent_handlers() {
    use payload::selection::{Advertisement, Offer};
    let channel = Advertisement {
        registration: registration(),
        versions: [1, 2].into(),
        required: true,
    };
    let local = Offer {
        format: 1,
        session: [1; 32],
        channels: vec![channel.clone()],
    };
    let mut older = channel.clone();
    older.registration.version = 1;
    older.versions = [1].into();
    older.registration.max_bytes = 16;
    let peer = Offer {
        channels: vec![older],
        ..local
    };
    let selected = local
        .select(&peer, Phase::Play, Direction::ToServer)
        .unwrap();
    assert_eq!(
        selected,
        peer.select(&local, Phase::Play, Direction::ToServer)
            .unwrap()
    );
    assert_eq!((selected[0].version, selected[0].max_bytes), (1, 16));
    let absent = Offer {
        channels: vec![],
        ..local
    };
    assert_eq!(
        local.select(&absent, Phase::Play, Direction::ToServer),
        Err(Error::Unsolicited)
    );
    assert_eq!(
        absent.select(&local, Phase::Play, Direction::ToServer),
        Err(Error::Unsolicited)
    );
    let optional = Offer {
        channels: vec![Advertisement {
            required: false,
            ..channel
        }],
        ..local
    };
    assert!(
        absent
            .select(&optional, Phase::Play, Direction::ToServer)
            .unwrap()
            .is_empty()
    );
    let stale = Offer {
        session: [2; 32],
        ..peer
    };
    assert_eq!(
        local.select(&stale, Phase::Play, Direction::ToServer),
        Err(Error::Session)
    );
    let mut encoded = local.encode().unwrap();
    encoded.pop();
    assert_eq!(Offer::decode(&encoded), Err(Error::Malformed));
    let mut duplicate = local.clone();
    duplicate.channels.extend(local.channels);
    assert_eq!(duplicate.validate(), Err(Error::Registration));
}
