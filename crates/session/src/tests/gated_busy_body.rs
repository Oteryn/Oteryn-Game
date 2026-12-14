use super::*;
use oteryn_protocol_oteryn::{COMMAND_BUSY_REFUSAL, boss_encounter, daily_boost, vip};

/// A busy reply keeps its body only for the commands whose client handler reads it; every other
/// typed adapter gets the empty plain refusal. Either way the session stays usable.
#[test]
fn a_busy_reply_keeps_its_body_only_for_busy_aware_commands() -> Result<(), BoxError> {
    check(
        &[daily_boost::CAPABILITY_DAILY_BOOST_V1],
        daily_boost::COMMAND_TYPE_DAILY_BOOST_QUERY,
        &[],
        COMMAND_BUSY_REFUSAL,
    )?;
    check(
        &[boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1],
        boss_encounter::COMMAND_TYPE_BOSS_LEVER,
        &[8, 1],
        COMMAND_BUSY_REFUSAL,
    )?;
    check(
        &[vip::CAPABILITY_VIP_V1],
        vip::COMMAND_TYPE_VIP_QUERY,
        &[8, 12],
        &[],
    )
}

fn check(
    selected: &'static [u32],
    kind: u32,
    payload: &'static [u8],
    expected: &'static [u8],
) -> Result<(), BoxError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            block_on(async move {
                let (client, mut server) = tokio::io::duplex(64 * 1024);
                let peer = tokio::spawn(async move {
                    join_peer(&mut server, selected, selected, &[]).await?;
                    let frame = read_frame(&mut server).await?;
                    let command = decode_wire_envelope(&frame)?.client_command(1)?;
                    assert_eq!(command.command_type, kind);
                    write_frame(
                        &mut server,
                        &encode_command_result(
                            1,
                            41,
                            command.command_id,
                            CommandStatus::Rejected,
                            COMMAND_BUSY_REFUSAL,
                        )?,
                    )
                    .await?;
                    Ok::<(), BoxError>(())
                });
                let mut session = Session::admit(client, admission_with(selected)?).await?;
                let result = session.gated_command(selected[0], kind, payload).await?;
                peer.await??;
                assert_eq!(result.status, CommandStatus::Rejected);
                assert_eq!(result.payload, expected, "command {kind}");
                assert!(session.is_usable());
                Ok::<(), BoxError>(())
            })?
        })?
        .join()
        .map_err(|_| "busy body test thread panicked")?
}
