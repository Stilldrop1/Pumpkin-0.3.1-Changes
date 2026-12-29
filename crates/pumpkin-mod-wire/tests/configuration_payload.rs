#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use pumpkin_mod_wire::payload::{
    Direction, Phase, Registration,
    configuration::{self, Context, Control, Exchange, Outbound},
    preplay::{self, Selection},
    selection::{Advertisement, Offer},
};

fn peers() -> (Exchange, Exchange) {
    let c = preplay::Context {
        session: [1; 32],
        plan: [2; 32],
        invocation: 1,
    };
    let offer = Offer {
        format: 1,
        session: c.session,
        channels: [Direction::ToServer, Direction::ToClient]
            .into_iter()
            .map(|direction| Advertisement {
                registration: Registration {
                    key: "example:config".into(),
                    version: 1,
                    phase: Phase::Configuration,
                    direction,
                    max_bytes: 65536,
                },
                versions: [1].into(),
                required: true,
            })
            .collect(),
    };
    assert!(Selection::select(c, &offer, &offer).is_err());
    let selection = Selection::select_phases(c, &offer, &offer, true).unwrap();
    let context = Context {
        session: c.session,
        plan: c.plan,
        invocation: 2,
    };
    (
        Exchange::new(context, &selection, true, 0).unwrap(),
        Exchange::new(context, &selection, false, 0).unwrap(),
    )
}
fn value(size: usize) -> Outbound {
    Outbound {
        key: "example:config".into(),
        version: 1,
        bytes: vec![42; size],
    }
}

#[test]
fn fragmented_configuration_reply_must_precede_ack_and_readiness() {
    let (mut server, mut client) = peers();
    let initial = server.seed(&[value(65536)], 0).unwrap();
    for control in client.seed(&[], 0).unwrap() {
        server.receive(&control, 0).unwrap();
    }
    assert!(server.finish(0).unwrap().is_none());
    let mut message = None;
    for control in initial {
        let wire = control.encode().unwrap();
        assert_eq!(Control::decode(&wire).unwrap(), control);
        if let Some(m) = client.receive(&control, 0).unwrap() {
            message = Some(m);
        }
    }
    assert!(client.finish(0).unwrap().is_none());
    let replies = client
        .complete(&message.unwrap(), &[value(5000)], 1)
        .unwrap();
    assert!(matches!(replies.last(), Some(Control::Ack { .. })));
    let mut response = None;
    for control in replies {
        if let Some(m) = server.receive(&control, 1).unwrap() {
            response = Some(m);
        }
    }
    assert!(server.finish(1).unwrap().is_none());
    for control in server.complete(&response.unwrap(), &[], 1).unwrap() {
        client.receive(&control, 1).unwrap();
    }
    let s = server.finish(1).unwrap().unwrap();
    let c = client.finish(1).unwrap().unwrap();
    server.receive(&c, 1).unwrap();
    client.receive(&s, 1).unwrap();
    assert!(server.finished() && client.finished());
    assert!(server.receive(&c, 1).is_err());
    assert!(!server.finished());
}

#[test]
fn wrong_scope_replays_partial_timeout_and_quota_cannot_complete() {
    let (mut server, mut client) = peers();
    let data = server.seed(&[value(5000)], 0).unwrap();
    client.seed(&[], 0).unwrap();
    client.receive(&data[0], 0).unwrap();
    assert!(client.poll(5000).is_err());
    assert!(client.seed(&[], 5000).is_err());
    let (mut server, mut client) = peers();
    let data = server.seed(&[value(10)], 0).unwrap();
    client.seed(&[], 0).unwrap();
    let m = client.receive(&data[0], 0).unwrap().unwrap();
    let ack = client.complete(&m, &[], 0).unwrap().pop().unwrap();
    server.receive(&ack, 0).unwrap();
    assert!(server.receive(&ack, 0).is_err());
    let (mut server, _) = peers();
    assert!(
        server
            .seed(
                &(0..=configuration::MAX_MESSAGES)
                    .map(|_| value(1))
                    .collect::<Vec<_>>(),
                0
            )
            .is_err()
    );
    assert!(server.seed(&[], 0).is_err());
    let (mut server, mut client) = peers();
    let mut data = server.seed(&[value(1)], 0).unwrap();
    if let Control::Data { context, .. } = &mut data[0] {
        context.invocation += 1;
    }
    assert!(client.receive(&data[0], 0).is_err());
}

#[test]
fn peer_done_cannot_discard_unacknowledged_startup() {
    let (mut server, mut client) = peers();
    server.seed(&[value(1)], 0).unwrap();
    for frame in client.seed(&[], 0).unwrap() {
        server.receive(&frame, 0).unwrap();
    }
    let done = client.finish(0).unwrap();
    assert!(done.is_none());
    let premature = Control::Done {
        context: Context {
            session: [1; 32],
            plan: [2; 32],
            invocation: 2,
        },
    };
    assert!(server.receive(&premature, 0).is_err());
    assert!(server.poll(0).is_err());
}
