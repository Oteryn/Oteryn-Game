use super::{
    TestResult,
    e2e_eqp_cases::{Case, run},
};

#[test]
fn e2e_eqp_hotkey_lost_ack_postgres() -> TestResult {
    run(Case::Hotkey)
}

#[test]
fn e2e_eqp_container_lost_ack_postgres() -> TestResult {
    run(Case::Container)
}

#[test]
fn e2e_eqp_timed_ring_restart_postgres() -> TestResult {
    run(Case::Ring)
}

#[test]
fn e2e_eqp_unequip_lost_ack_postgres() -> TestResult {
    run(Case::Unequip)
}

#[tokio::test]
async fn e2e_eqp_snapshot_rejects_wrong_commit_id() -> TestResult {
    use super::e2e_eqp_wire::read_snapshot_body;
    use crate::gameplay_transport::tcp_tls::write_frame;
    use oteryn_protocol_oteryn::{DomainSnapshot, encode_single_chunk_snapshot};

    let domains = [DomainSnapshot {
        domain_id: 1,
        revision: 1,
        snapshot_type: 1,
        payload: &[42],
    }];
    let [begin, chunk, _] = encode_single_chunk_snapshot(1, 12, 0, &domains)?;
    let [_, _, forged_commit] = encode_single_chunk_snapshot(1, 13, 0, &domains)?;
    let (mut server, mut client) = tokio::io::duplex(1024);
    for frame in [begin, chunk, forged_commit] {
        write_frame(&mut server, &frame).await?;
    }
    let result = read_snapshot_body(&mut client, 1).await;
    assert_eq!(
        result.as_ref().err().map(ToString::to_string).as_deref(),
        Some("snapshot commit id does not match begin")
    );
    Ok(())
}
