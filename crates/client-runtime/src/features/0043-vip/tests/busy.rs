use super::*;
use oteryn_session::{Admission, CharacterId, read_frame, write_frame};
use std::time::Duration;

type Error = Box<dyn std::error::Error + Send + Sync>;

#[test]
fn a_busy_vip_reply_is_a_plain_refusal_and_keeps_the_session() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(exchange())
        })?
        .join()
        .map_err(|_| "VIP busy session test thread panicked")?
}

async fn exchange() -> Result<(), Error> {
    let request = vip::Request {
        operation: vip::Operation::Query,
        number: 0,
        text: String::new(),
        icon: 0,
        notify: false,
        groups: vec![],
    };
    let command = VipCommand::new(&request).ok_or("VIP query encodes")?;
    let expected = command.clone();
    let (client, mut server) = tokio::io::duplex(4096);
    let peer = tokio::spawn(async move {
        read_frame(&mut server).await?;
        let mut accepted = Vec::new();
        for field in 1..=3 {
            bytes(&mut accepted, field, &identity(field));
        }
        accepted.extend_from_slice(&[32, 1, 48, 7, 56, 1, 64, 1, 72, 1, 80]);
        varint(&mut accepted, vip::CAPABILITY_VIP_V1 as usize);
        write_frame(&mut server, &frame(2, 0, 0, &accepted)).await?;

        let mut spatial = Vec::new();
        bytes(&mut spatial, 1, &[0x11; 32]);
        bytes(&mut spatial, 2, &[]);
        let mut body = Vec::new();
        for (domain, projection) in [(1, spatial.as_slice()), (2, &[][..])] {
            let mut entry = vec![8, domain, 16, 1, 24, 1];
            bytes(&mut entry, 4, projection);
            bytes(&mut body, 1, &entry);
        }
        let mut begin = vec![8, 1, 16, 1, 24];
        varint(&mut begin, body.len());
        begin.extend_from_slice(&[32, 40]);
        let mut chunk = vec![8, 1];
        bytes(&mut chunk, 3, &body);
        for (kind, payload) in [(11, begin.as_slice()), (12, &chunk), (13, &[8, 1])] {
            write_frame(&mut server, &frame(kind, 1, 0, payload)).await?;
        }
        // The first query meets the busy holder; the retry after it is answered normally.
        for (command_id, sequence, refusal) in [
            (7, 41, oteryn_session::COMMAND_BUSY_REFUSAL),
            (8, 42, &[][..]),
        ] {
            let mut sent = vec![8, command_id, 16];
            varint(&mut sent, expected.kind as usize);
            bytes(&mut sent, 4, &expected.payload);
            // Field 16 (two-byte tag) is the admitted GameSession id from accepted field 1.
            sent.extend_from_slice(&[130, 1, 16]);
            sent.extend_from_slice(&identity(1));
            assert_eq!(read_frame(&mut server).await?, frame(7, 1, 0, &sent));
            let mut result = vec![8, command_id, 16, CommandStatus::Rejected as u8];
            bytes(&mut result, 5, refusal);
            write_frame(&mut server, &frame(8, 1, sequence, &result)).await?;
        }
        Ok::<_, Error>(())
    });
    let mut session = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: CharacterId::decode(&identity(4))?,
            admission_material: b"grant",
            client_build_id: "vip-busy-test",
            supported_capabilities: oteryn_session::CLIENT_SUPPORTED_CAPABILITIES,
            deadline: Duration::from_secs(5),
        },
    )
    .await?;
    let refusal = vip::ResultView {
        code: 0,
        revision: 0,
        number: 0,
        wait: 0,
        view: String::new(),
    };
    for _ in 0..2 {
        let response = send(&mut session, &command).await?;
        assert_eq!(response.status, CommandStatus::Rejected);
        assert_eq!(response.result, refusal);
    }
    peer.await??;
    Ok(())
}

fn identity(marker: u8) -> [u8; 16] {
    [
        1, 0x93, 0x4f, 0x10, 0x7c, 0, 0x70, marker, 0x80, 0x5b, 0x3b, 0x11, 0x22, 0x33, 0x44,
        marker,
    ]
}

fn frame(kind: u8, generation: u8, sequence: u8, payload: &[u8]) -> Vec<u8> {
    let mut frame = vec![8, kind];
    if generation != 0 {
        frame.extend_from_slice(&[16, generation]);
    }
    if sequence != 0 {
        frame.extend_from_slice(&[24, sequence]);
    }
    bytes(&mut frame, 4, payload);
    frame
}

fn bytes(output: &mut Vec<u8>, field: u8, value: &[u8]) {
    output.push((field << 3) | 2);
    varint(output, value.len());
    output.extend_from_slice(value);
}

fn varint(output: &mut Vec<u8>, mut value: usize) {
    while value >= 128 {
        output.push((value as u8 & 0x7f) | 0x80);
        value >>= 7;
    }
    output.push(value as u8);
}
