use super::*;

#[test]
fn runtime_quest_exchange_accepts_cap_refusal_with_577() -> Result<(), Error> {
    run_case(async || {
        let (client, mut server) = tokio::io::duplex(4096);
        let caps = [
            CAPABILITY_QUEST_LOG_V1,
            CAPABILITY_QUEST_MISSION_TRACKING_V1,
        ];
        let snapshot =
            encode_quest_log_missions(&full_free_tracker()?.log).map_err(|_| "snapshot encode")?;
        let mut session = admit(client, &mut server, &caps, &snapshot).await?;
        let pairs: Vec<_> = (1..=6)
            .map(|quest_index| TrackedMission {
                quest_index,
                mission_index: 1,
            })
            .collect();
        let payload =
            quest_log::encode_quest_mission_track(&pairs).map_err(|_| "tracking request encode")?;
        let peer = async {
            let frame = read_frame(&mut server).await?;
            let command = decode_wire_envelope(&frame)?.client_command(1)?;
            assert_eq!(command.command_type, 6318);
            assert_eq!(decode_quest_mission_track(command.payload), Ok(pairs));
            write_frame(
                &mut server,
                &encode_command_result(1, 1, command.command_id, CommandStatus::Rejected, &[8, 5])?,
            )
            .await?;
            Ok::<_, Error>(())
        };
        let (result, sent) = tokio::join!(
            oteryn_client_runtime::quest_log::send(&mut session, &payload),
            peer,
        );
        sent?;
        let result = result?;
        assert_eq!(result.status, CommandStatus::Rejected);
        assert_eq!(result.payload, [8, 5]);
        Ok(())
    })
}
