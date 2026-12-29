#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use pumpkin_mod_wire::settings::{Context, Control, Error, Receiver, Sender};
const fn context() -> Context {
    Context {
        session: [1; 32],
        plan: [2; 32],
        invocation: 3,
    }
}
#[test]
fn install_ack_controls_progress_and_absolute_partial_deadlines_do_not_slide() {
    let models = vec![([9; 32], vec![7; 4097]), ([8; 32], vec![6; 1])];
    let mut server = Sender::new(context(), models.clone(), 0).unwrap();
    let mut client = Receiver::new(context(), 0).unwrap();
    let mut frames = server.start();
    let mut installed = Vec::new();
    loop {
        let mut next = vec![];
        for frame in frames {
            if let Some(model) = client.receive(&frame, 1).unwrap() {
                installed.push(model);
                next.extend(server.receive(&client.acknowledge(2).unwrap(), 2).unwrap());
            }
            if matches!(frame, Control::Done { .. }) {
                server.receive(&client.completion().unwrap(), 3).unwrap();
                assert!(server.is_done());
                assert_eq!(installed, models);
                assert!(client.receive(&frame, 4).is_err());
                break;
            }
        }
        if next.is_empty() {
            break;
        }
        frames = next;
    }
    let mut client = Receiver::new(context(), 0).unwrap();
    let frames = Sender::new(context(), vec![([9; 32], vec![7; 4097])], 0)
        .unwrap()
        .start();
    client.receive(&frames[0], 1).unwrap();
    client.receive(&frames[1], 10).unwrap();
    client.receive(&frames[2], 5009).unwrap();
    assert_eq!(client.deadline(), 5010); // progress cannot renew partial deadline
    assert_eq!(client.receive(&frames[3], 5010), Err(Error::Timeout));
    assert_eq!(client.receive(&frames[3], 5011), Err(Error::Closed));
    let mut client = Receiver::new(context(), 0).unwrap();
    assert_eq!(client.receive(&frames[0], 30000), Err(Error::Timeout));
    let mut server = Sender::new(context(), vec![([9; 32], vec![7])], 0).unwrap();
    assert_eq!(
        server.receive(
            &Control::Done {
                context: context(),
                digest: [0; 32]
            },
            1
        ),
        Err(Error::Identity)
    );
    assert_eq!(
        server.receive(
            &Control::Done {
                context: context(),
                digest: [0; 32]
            },
            2
        ),
        Err(Error::Closed)
    );
}
