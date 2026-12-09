use super::daily_reward_fixtures::{epoch, results, serve};
use super::*;
use crate::foundation::CommandStatus;
use crate::gameplay_transport::capabilities::{
    PRODUCTION_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_protocol_oteryn::daily_reward as wire;

#[derive(Clone, Copy)]
enum Case {
    AccessLost,
    Malformed,
    StalePicker,
    BerlinReset,
    LostAck,
    BoostOrdering,
}

#[test]
fn opened_remote_wall_cannot_claim_after_access_is_lost() -> TestResult {
    daily_case(
        Case::AccessLost,
        "opened_remote_wall_cannot_claim_after_access_is_lost",
    )
}

#[test]
fn malformed_v2_claims_do_not_spend_access_or_claim_the_day() -> TestResult {
    daily_case(
        Case::Malformed,
        "malformed_v2_claims_do_not_spend_access_or_claim_the_day",
    )
}

#[test]
fn stale_picker_offer_cannot_claim_after_reset() -> TestResult {
    daily_case(
        Case::StalePicker,
        "stale_picker_offer_cannot_claim_after_reset",
    )
}

#[test]
fn daily_details_report_both_berlin_dst_reset_instants() -> TestResult {
    daily_case(
        Case::BerlinReset,
        "daily_details_report_both_berlin_dst_reset_instants",
    )
}

#[test]
fn paid_claim_survives_lost_ack_and_fences_old_generation() -> TestResult {
    daily_case(
        Case::LostAck,
        "paid_claim_survives_lost_ack_and_fences_old_generation",
    )
}

#[test]
fn daily_boost_adds_to_event_xp_before_stamina() -> TestResult {
    daily_case(
        Case::BoostOrdering,
        "daily_boost_adds_to_event_xp_before_stamina",
    )
}

fn daily_case(case: Case, name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario(case).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| format!("{name} panicked"))??;
    println!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn scenario(case: Case) -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "f_p09_daily", false, false).await?;
        prepare_current_session(&h).await?;
        if !matches!(case, Case::BerlinReset) {
            epoch(&h, 1).await?;
        }
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (generation, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world,
                "content-1",
            )?;
        let room = pin.qualified_room().clone();
        let (channel_pin, _, _, _) = pin.into_channel_parts();
        let deps = Dependencies::with_content(
            channel_pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = generation.active();
        deps.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let mut admitted = deps.admitted;
        let current = crate::gameplay_transport::character_gameplay_fence::current(
            &owner,
            admitted.game_session_id,
            false,
        )
        .await
        .ok_or("current fence")?;
        admitted.item_fence = Some(current.item_fence());
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            &crate::gameplay_transport::daily_reward::offered(
                PRODUCTION_OFFERED_CAPABILITIES,
                owner.daily_reward_available(),
            ),
            &[
                1,
                wire::CAPABILITY_DAILY_REWARD_V2,
                wire::CAPABILITY_DAILY_REWARD_ACCESS_V1,
            ],
        )
        .ok_or("daily reward capability selection")?;

        let result = match case {
            Case::BerlinReset => berlin_reset(&h, &owner, &mut admitted).await,
            Case::LostAck => lost_ack(&h, &owner, &mut admitted).await,
            Case::BoostOrdering => boost_ordering(&h, &owner, &mut admitted).await,
            _ => refusal(&h, &owner, &mut admitted, case).await,
        };
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        result
    })
}

async fn refusal(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    case: Case,
) -> TestResult {
    sqlx::query("INSERT INTO game_character_daily_reward_access (character_id,tokens) VALUES(encode($1,'hex')::uuid,2)")
        .bind(id(41).as_slice()).execute(&h.pool).await?;
    let (_, output) = serve(
        owner,
        admitted,
        &[(wire::COMMAND_TYPE_DAILY_REWARD_REMOTE_QUERY, &[])],
    )
    .await?;
    let opened = results(&output)?;
    assert_eq!(opened.len(), 1);
    assert_eq!(opened[0].1, CommandStatus::Accepted);
    let (wall, access) = wire::DailyRewardWall::decode_remote(&opened[0].2).map_err(debug)?;
    assert!(!wall.claimed);
    assert_eq!(
        (access.remote_eligible, access.instant_access_tokens),
        (true, 2)
    );
    eprintln!("P09 open remote wall payload: {:?}", opened[0].2);
    let (tokens, output, payloads) = match case {
        Case::AccessLost => {
            // The current access owner stores a balance. A wall opened before
            // the balance is withdrawn must not authorize a later claim.
            sqlx::query("UPDATE game_character_daily_reward_access SET tokens=0")
                .execute(&h.pool)
                .await?;
            let (_, output) = serve(
                owner,
                admitted,
                &[(wire::COMMAND_TYPE_DAILY_REWARD_REMOTE_CLAIM, &[])],
            )
            .await?;
            (0, output, vec![vec![8, 4]])
        }
        Case::Malformed => {
            let (_, output) = serve(
                owner,
                admitted,
                &[
                    (wire::COMMAND_TYPE_DAILY_REWARD_REMOTE_CLAIM, &[10, 0]),
                    (wire::COMMAND_TYPE_DAILY_REWARD_CLAIM, &[255]),
                ],
            )
            .await?;
            (2, output, vec![vec![8, 3], vec![8, 3]])
        }
        Case::StalePicker => {
            // The retired picker request still carries the previous offer epoch.
            let selection = wire::picker::Claim {
                epoch: 1,
                day: 1,
                picks: vec![wire::picker::Pick {
                    item: 266,
                    count: 5,
                }],
            }
            .encode()?;
            epoch(h, 2).await?;
            let (_, output) = serve(owner, admitted, &[(wire::picker::CLAIM, &selection)]).await?;
            (2, output, vec![vec![]])
        }
        _ => return Err("expected a refusal case".into()),
    };
    let actual = results(&output)?;
    assert_eq!(actual.len(), payloads.len());
    for ((_, status, payload), expected_payload) in actual.into_iter().zip(payloads) {
        assert_eq!(
            (status, payload),
            (CommandStatus::Rejected, expected_payload)
        );
    }
    let state: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT tokens FROM game_character_daily_reward_access),
                (SELECT count(*) FROM game_character_daily_reward_claims),
                (SELECT count(*) FROM game_character_daily_reward_lines)",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(state, (tokens, 0, 0));
    Ok(())
}

async fn berlin_reset(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    // https://tibia.fandom.com/wiki/Daily_Reward_System ties the reward day to server save.
    // Oteryn's boundary is 06:00 Berlin per docs/contracts/protocol-oteryn/v1/daily-reward-v2.md:91.
    // Publish the initial reset through the same World owner trigger as the shared
    // fixture, with a spring save instant. The common fixture seeds October.
    sqlx::query(
        "INSERT INTO game_world_reset_epochs
         VALUES(encode($1,'hex')::uuid,0,$2,'daily-map',$2,$2,$2,
                'TIBIA_SERVER_SAVE_BERLIN_06',1,'2026-03-28 05:00:00Z','2026-03')",
    )
    .bind(id(42).as_slice())
    .bind([8_u8; 32].as_slice())
    .execute(&h.pool)
    .await?;
    for (reset_epoch, next_reset_at) in [(1, 1_774_756_800_000), (24, 1_792_904_400_000)] {
        if reset_epoch != 1 {
            epoch(h, reset_epoch).await?;
        }
        let (_, output) = serve(
            owner,
            admitted,
            &[(wire::details::COMMAND_TYPE_WITH_RESET, &[])],
        )
        .await?;
        let replies = results(&output)?;
        assert_eq!(replies.len(), 1);
        assert_eq!(replies[0].1, CommandStatus::Accepted);
        let details = wire::details::Details::decode(&replies[0].2).map_err(debug)?;
        assert_eq!(
            (details.epoch, details.next_reset_at),
            (reset_epoch, Some(next_reset_at))
        );
    }
    Ok(())
}

async fn lost_ack(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    use super::e2e_eqp_wire::send_command;
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    sqlx::query("INSERT INTO game_character_daily_reward_access(character_id,tokens) VALUES(encode($1,'hex')::uuid,2)")
        .bind(id(41).as_slice()).execute(&h.pool).await?;
    let claim = wire::COMMAND_TYPE_DAILY_REWARD_REMOTE_CLAIM;
    let generation = admitted.continuity.connection_generation;
    let ordinal = admitted.continuity.next_command_id;
    let stale = *admitted;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    send_command(&mut client, generation, ordinal, claim, &[]).await?;
    client.shutdown().await?;
    let end = serve_admitted(&mut server, *admitted, owner, IDLE_LIVENESS).await;
    // Disconnect without reading any buffered reply from this transport.
    drop(client);
    let ConnectionEnd::AdmittedThenDisconnected(continuation) = end else {
        return Err(format!("paid claim connection did not disconnect: {end:?}").into());
    };
    *admitted = continuation;

    let committed = paid_state(h).await?;
    assert_eq!(committed, (1, 1, 1, 2));
    // Publish the successor fence through the same durable/runtime state used
    // after resume. Keep the GameSession and its command ordinal.
    super::set_receipt_replay_generation(
        &h.pool,
        stale.item_fence.ok_or("original fence")?,
        generation + 1,
    )
    .await?;
    let (session, _) = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(admitted.game_session_id)
        .await?;
    let fence = crate::gameplay_transport::item_fence_of(session).ok_or("successor fence")?;
    assert_eq!(fence.connection_generation.get(), generation + 1);
    let actor = admitted.runtime_actor.ok_or("daily reward actor")?;
    admitted.item_fence = Some(fence);
    admitted.continuity.connection_generation = generation + 1;
    owner
        .states
        .spell_states
        .lock()
        .await
        .replace_cooldown_transport(actor, admitted.game_session_id, generation + 1);

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    send_command(&mut client, generation + 1, ordinal, claim, &[]).await?;
    send_command(&mut client, generation + 1, ordinal + 1, claim, &[]).await?;
    send_command(
        &mut client,
        generation + 1,
        ordinal + 2,
        wire::COMMAND_TYPE_DAILY_REWARD_REMOTE_QUERY,
        &[],
    )
    .await?;
    client.shutdown().await?;
    let end = serve_admitted(&mut server, *admitted, owner, IDLE_LIVENESS).await;
    drop(server);
    let mut output = Vec::new();
    client.read_to_end(&mut output).await?;
    let replies = results(&output)?;
    assert_eq!(replies.len(), 3, "{end:?}: {replies:?}");
    assert_eq!(
        (replies[0].0, replies[0].1),
        (ordinal, CommandStatus::DuplicateReplay)
    );
    let transaction_id: Vec<u8> = sqlx::query_scalar(
        "SELECT uuid_send(transaction_id) FROM game_character_daily_reward_claims",
    )
    .fetch_one(&h.pool)
    .await?;
    let mut confirmed = vec![8, 1, 18, 16];
    confirmed.extend(transaction_id);
    assert_eq!(replies[0].2, confirmed);
    eprintln!("P09 remote claim payload: {confirmed:?}");
    assert_eq!(
        replies[1],
        (ordinal + 1, CommandStatus::Accepted, vec![8, 2])
    );

    assert_eq!(
        (replies[2].0, replies[2].1),
        (ordinal + 2, CommandStatus::Accepted)
    );
    let (wall, access) = wire::DailyRewardWall::decode_remote(&replies[2].2).map_err(debug)?;
    assert!(wall.claimed);
    assert_eq!(
        (access.remote_eligible, access.instant_access_tokens),
        (false, 1)
    );
    eprintln!("P09 claimed remote wall payload: {:?}", replies[2].2);

    // Advance the reset so a prior receipt cannot hide a stale-fence debit.
    epoch(h, 2).await?;
    let refused = crate::gameplay_transport::daily_reward::dispatch(
        owner,
        actor,
        crate::gameplay_transport::connection::UseCommand {
            game_session_id: stale.game_session_id,
            command_id: ordinal + 3,
            item_fence: stale.item_fence,
        },
        claim,
        &[],
    )
    .await;
    assert_eq!(refused, Some(vec![8, 5]));
    assert_eq!(paid_state(h).await?, committed);
    Ok(())
}

async fn paid_state(h: &Harness) -> TestResult<(i64, i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT tokens FROM game_character_daily_reward_access),
                (SELECT count(*) FROM game_character_daily_reward_claims),
                (SELECT count(*) FROM game_character_daily_reward_lines),
                (SELECT balance FROM game_character_cosmetic_tokens)",
    )
    .fetch_one(&h.pool)
    .await?)
}

async fn boost_ordering(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    use crate::durability::character_progression::{
        ExperienceAwardRequest, ExperienceRewardOccurrence,
    };
    use crate::durability::party_kill_xp::{self, PartyKillXpMember, PartyKillXpRequest};
    use crate::durability::spell_item_transaction::assert_spell_item_scope_in_transaction;
    use crate::foundation::RuntimeScopeRefV1;

    owner.admit_progression_session(admitted).await;
    let binding = owner
        .progression_binding(admitted.game_session_id)
        .ok_or("progression binding")?;
    sqlx::query("INSERT INTO game_character_daily_reward_access(character_id,tokens) VALUES(encode($1,'hex')::uuid,7)")
        .bind(id(41).as_slice()).execute(&h.pool).await?;
    for day in 1..=7 {
        if day > 1 {
            epoch(h, day).await?;
        }
        let (_, output) = serve(
            owner,
            admitted,
            &[(wire::COMMAND_TYPE_DAILY_REWARD_REMOTE_CLAIM, &[])],
        )
        .await?;
        let replies = results(&output)?;
        assert_eq!(replies.len(), 1);
        assert_eq!(
            (replies[0].1, replies[0].2.get(1)),
            (CommandStatus::Accepted, Some(&1))
        );
    }
    let fence = crate::gameplay_transport::character_gameplay_fence::current(
        owner,
        admitted.game_session_id,
        false,
    )
    .await
    .ok_or("XP fence")?;
    let RuntimeScopeRefV1::Channel {
        world_id,
        channel_id,
    } = fence.runtime_scope
    else {
        return Err("expected channel scope".into());
    };
    let mut death = [0; 52];
    death[..16].copy_from_slice(world_id.as_bytes());
    death[16..32].copy_from_slice(channel_id.as_bytes());
    death[32..40].copy_from_slice(&fence.scope_ownership_generation.get().to_be_bytes());
    death[40..44].copy_from_slice(&7_u32.to_be_bytes());
    death[44..].copy_from_slice(&1_u64.to_be_bytes());

    // Crystal 201189f8 data/events/scripts/player.lua:627 combines XP modifiers.
    // See https://tibia.fandom.com/wiki/Stamina for half XP in the final 14 hours
    // and https://tibia.fandom.com/wiki/Experience_Point for the low-level bonus.
    // Event share 22 (200% of 11) + level-one bonus 11 + daily boost 2.2.
    // Low stamina halves the sum, and the award truncates once to 17.
    let _revision = owner.revision_sequencer.acquire(fence.character_id).await;
    let permit = owner
        .optional_spell_lane_permit()
        .await
        .ok_or("spell lane")?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
        .execute(&mut *tx)
        .await?;
    let scope = assert_spell_item_scope_in_transaction(
        &mut tx,
        &permit,
        owner.root,
        owner.character,
        owner.holder,
        fence.runtime_scope,
        fence.scope_ownership_generation.get(),
    )
    .await
    .map_err(debug)?;
    party_kill_xp::commit_in_transaction_at_rate(
        &mut tx,
        &scope,
        owner.holder,
        PartyKillXpRequest {
            death_key: death.to_vec(),
            principal: fence.character_id,
            creature: "oteryn:creature.rat".into(),
            base_xp: 22,
            death_at_ms: 1,
            death_at_us: 1000,
            died_at_unix_ms: 0,
            shared: false,
            party_id: None,
            party_revision: None,
            members: vec![PartyKillXpMember {
                task_board_eligible: false,
                fence,
                request: ExperienceAwardRequest {
                    occurrence: ExperienceRewardOccurrence::from_bytes(id(222)).map_err(debug)?,
                    amount: oteryn_simulation_determinism::ExactI64::new(22),
                    context: binding.context.clone(),
                    policy_revision: binding.policy_revision.clone(),
                    reward_revision: binding.reward_revision.clone(),
                    policy: binding.policy.clone(),
                },
                premium: false,
                forge_dust: None,
                live_stamina: Some(840),
                shared: false,
                party_id: None,
                party_revision: None,
            }],
        },
        Some((200, &[11])),
    )
    .await
    .map_err(debug)?;
    tx.commit().await?;
    let award: (i64, i16, i32) = sqlx::query_as(
        "SELECT xp_awarded,xp_boost_percent,stamina_minutes FROM game_party_kill_xp_members WHERE death_key=$1",
    ).bind(death.as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(award, (17, 20, 840));
    let total: i64 =
        sqlx::query_scalar("SELECT total_experience FROM game_character_progression_state")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(total, 17);
    Ok(())
}
