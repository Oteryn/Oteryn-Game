use super::*;

pub(super) async fn accept_before_exclude(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    leader: CurrentCharacterItemFence,
) -> TestResult<AdmittedSession> {
    // The membership writer and the live connection have independent ready
    // holders, so the race is decided by the database's custody locks.
    let writer = h.independent_root()?;
    assert!(writer.maintain_ready_once().await?);
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = writer
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let (server, mut client) = tokio::io::duplex(64);
    let serving = serve(server, admitted, owner);
    let driving = async {
        wire_tests::member_login(&mut client).await?;
        line_survives_busy_holder(h, owner, admitted, &mut client).await?;
        owner
            .states
            .chat
            .deliver(&payload(gid(90)?, &"x".repeat(255))?);
        // A frame prefix proves connection-owner acceptance; 64-byte socket capacity
        // blocks the remaining 255-character line. Exclusion must commit before we drain it.
        let length = client.read_u32().await?;
        let exclusion = request(
            1,
            gid(90)?,
            leader,
            GuildCommand::Exclude(admitted.item_fence.ok_or("fence")?.character_id),
        )?;
        h.root.await_ready().await?;
        let excluded = tokio::time::timeout(
            Duration::from_secs(5),
            writer.commit_guild_membership(&authority, &h.node, leader, exclusion),
        )
        .await?
        .map_err(debug)?;
        assert!(
            matches!(excluded,GuildOutcome::Committed(receipt) if receipt.result==GuildResult::Ok)
        );
        let mut frame = vec![0; usize::try_from(length)?];
        client.read_exact(&mut frame).await?;
        let env = decode_wire_envelope(&frame).map_err(debug)?;
        assert_eq!(env.message_type(), MessageType::StateDelta);
        let delta = decode_state_delta(env.payload()).map_err(debug)?;
        assert!(
            matches!(chat::decode_chat_line(delta.payload).map_err(debug)?,ChatLine::Guild(line) if line.text.len()==255)
        );
        // A subsequent line still has the old payload guild, and is refused at final dequeue.
        owner.states.chat.deliver(&payload(gid(90)?, "excluded")?);
        assert!(owner.chat_next_bound(admitted, &mut 64).await.is_none());
        send_not_allowed(&mut client, admitted.continuity.next_command_id).await?;
        client.shutdown().await?;
        Ok(())
    };
    let (ended, result): (_, TestResult) =
        tokio::time::timeout(Duration::from_secs(20), fixture::join_two(serving, driving)).await?;
    result?;
    assert_eq!(
        owner.chat_guild_admit(admitted).await,
        GuildRoomState::Absent
    );
    let ended = ended?;
    assert_eq!(
        ended.continuity.next_command_id,
        admitted.continuity.next_command_id + 1
    );
    Ok(ended)
}

/// A busy holder postpones a guild line. It must not drop it.
async fn line_survives_busy_holder(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    client: &mut tokio::io::DuplexStream,
) -> TestResult {
    let text = "sent while the holder is busy";
    let held = loop {
        h.root.await_ready().await?;
        if let crate::durability::CheckoutOutcome::Acquired(held) =
            h.root.checkout_semantic_pass().checkout_outcome()
        {
            break held;
        }
        tokio::task::yield_now().await;
    };
    owner.states.chat.deliver(&payload(gid(90)?, text)?);
    let early = owner.chat_next_bound(admitted, &mut 64).await;
    let queued = owner.states.chat.peek_line(admitted.game_session_id);
    held.run(|_, _| Box::pin(async { Ok(()) })).await?;
    assert_eq!(early, None);
    assert!(matches!(queued, Some(ChatLine::Guild(line)) if line.text == text));
    let frame = read_frame(client).await?;
    let env = decode_wire_envelope(&frame).map_err(debug)?;
    assert_eq!(env.message_type(), MessageType::StateDelta);
    let delta = decode_state_delta(env.payload()).map_err(debug)?;
    assert!(
        matches!(chat::decode_chat_line(delta.payload).map_err(debug)?, ChatLine::Guild(line) if line.text == text)
    );
    Ok(())
}

pub(super) async fn send_not_allowed(client: &mut tokio::io::DuplexStream, id: u64) -> TestResult {
    wire_tests::send(client, id, "no longer a member").await?;
    loop {
        let frame = read_frame(client).await?;
        let env = decode_wire_envelope(&frame).map_err(debug)?;
        assert_ne!(env.message_type(), MessageType::StateDelta);
        if env.message_type() == MessageType::CommandResult {
            let result = decode_command_result(env.payload()).map_err(debug)?;
            assert_eq!(result.command_id, id);
            assert_eq!(result.status, CommandStatus::Accepted);
            assert_eq!(
                chat::decode_chat_intent_result(result.payload)
                    .map_err(debug)?
                    .disposition,
                ChatDisposition::NotAllowed
            );
            break;
        }
    }
    Ok(())
}
