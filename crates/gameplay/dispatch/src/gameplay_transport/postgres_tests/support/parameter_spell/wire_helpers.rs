use super::*;

pub(super) async fn find_fiend(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    native: &crate::content::native_gameplay::NativeGameplayState,
    spoken: bool,
) -> TestResult {
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 7])
            .ok_or("ordinary cast and chat capabilities")?;
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .install_companion_policies(native.policies().clone())
            .map_err(debug)?;
        let position = runtime
            .read_actor_position(admitted.runtime_actor.ok_or("caster")?)
            .map_err(debug)?
            .position();
        let key = "oteryn:creature.rat";
        let health = u64::try_from(runtime.companion_policy(key).map_err(debug)?.maximum_health)?;
        runtime
            .begin_activation_spawn_sources(vec![(
                vec![(
                    (position.x + 1, position.y, position.floor),
                    60_000,
                    key.into(),
                    health,
                    false,
                )],
                5_000,
            )])
            .map_err(debug)?;
        runtime.realize_activation_spawn_window(0).map_err(debug)?;
        // Activation leaves player headroom and schedules the first Forge turn later.
        let now = owner.owner_now().get() + u64::try_from(Duration::from_mins(1).as_micros())?;
        owner
            .states
            .test_owner_time
            .store(now + 1, std::sync::atomic::Ordering::Relaxed);
        runtime
            .drive_spawn_respawns(now, |_, _| false)
            .map_err(debug)?;
        assert!(runtime.nearest_fiendish(position, now).is_some());
    }
    let command = if spoken {
        (
            chat::COMMAND_TYPE_CHAT_INTENT,
            chat::encode_chat_intent(&chat::ChatIntent::Say {
                mode: chat::ChatSpeechMode::Say,
                text: "exiva moe res".into(),
            })
            .map_err(debug)?,
        )
    } else {
        let spell = (1..=owner.spells.source_len())
            .filter_map(|i| u32::try_from(i).ok().and_then(std::num::NonZeroU32::new))
            .find(|i| {
                owner
                    .spells
                    .indexed(*i)
                    .is_some_and(|s| s.name == "Find Fiend")
            })
            .ok_or("Find Fiend index")?;
        (
            actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
            actor_spell::encode_spell_cast_intent(&actor_spell::SpellCastIntent {
                spell,
                target: actor_spell::SpellTarget::None,
                aim_at_target: false,
            }),
        )
    };
    let (results, feedback) = exchange(owner, admitted, &[command], false, true).await?;
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].0, CommandStatus::Accepted);
    if spoken {
        assert_eq!(
            chat::decode_chat_intent_result(&results[0].1)
                .map_err(debug)?
                .disposition,
            chat::ChatDisposition::Ok
        );
    } else {
        assert_eq!(
            actor_spell::decode_spell_cast_result(&results[0].1).map_err(debug)?,
            actor_spell::SpellCastDisposition::Cast
        );
    }
    let expected = "The monster is standing next to you. Be prepared to find a creature of difficulty level \"Unknown\".";
    assert!(
        feedback.iter().any(|line| matches!(
            line, chat::ChatLine::Private { speaker_name, text }
            if speaker_name == "Game" && text == expected
        )),
        "{feedback:?}"
    );
    eprintln!("POSTGRES_COMPLETED Find Fiend spoken={spoken}");
    Ok(())
}

pub(super) async fn verify_runtime_staff_access(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
    target_session: GameSessionId,
    digest: [u8; 32],
) -> TestResult {
    use crate::durability::fresh_admission::FreshAdmissionStore;
    use crate::durability::spell_item_transaction as items;
    use crate::durability::spell_privacy::{
        ExivaDecision, read_exiva_decision_with_current_groups_in_transaction,
    };

    sqlx::query("INSERT INTO game_character_spell_access(character_id,staff_access,source_policy,source_policy_digest) VALUES(encode($1,'hex')::uuid,false,'fixture',$3),(encode($2,'hex')::uuid,true,'fixture',$3)")
        .bind(id(41).as_slice()).bind(id(101).as_slice()).bind([1_u8; 32].as_slice()).execute(&h.pool).await?;

    let fence = current_fence(owner, session).await?.item_fence();
    let permit = owner
        .optional_spell_lane_permit()
        .await
        .ok_or("spell lane")?;
    let command = CommandRef::new(session, CommandId::new(1).map_err(debug)?);
    let mut context = (h, owner, permit);
    crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass())?
        .run_with_context(&mut context, move |holder, deadline, (h, owner, permit)| {
            Box::pin(async move {
                let mut tx = items::begin_spell_owner_transaction(holder, deadline).await?;
                let authority = items::assert_spell_item_authority_in_transaction(
                    &mut tx, permit, owner.root, owner.character, owner.holder, &fence, command,
                    digest,
                )
                .await
                .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                sqlx::query("SET LOCAL ROLE oteryn_game_runtime").execute(&mut *tx).await?;
                let admissions = FreshAdmissionStore::from_root(owner.root.clone());
                let result = read_exiva_decision_with_current_groups_in_transaction(
                    &mut tx, &authority, id(101), &admissions, target_session,
                )
                .await;
                assert!(matches!(result, Ok(ExivaDecision::HiddenStaff)), "{result:?}");
                // The runtime read locks exactly the caster and target projection rows.
                for character in [id(41), id(101)] {
                    let mut writer = h.pool.begin().await?;
                    sqlx::query("SET LOCAL ROLE oteryn_game_control").execute(&mut *writer).await?;
                    let blocked = sqlx::query(
                        "SELECT 1 FROM game_character_spell_access \
                         WHERE character_id=encode($1,'hex')::uuid FOR UPDATE NOWAIT",
                    )
                    .bind(character.as_slice())
                    .fetch_one(&mut *writer)
                    .await;
                    writer.rollback().await?;
                    assert_eq!(
                        blocked
                            .as_ref()
                            .err()
                            .and_then(sqlx::Error::as_database_error)
                            .and_then(sqlx::error::DatabaseError::code)
                            .as_deref(),
                        Some("55P03"),
                        "control writes must wait until the cast ends",
                    );
                }
                let can_update: bool = sqlx::query_scalar(
                    "SELECT has_column_privilege(current_user,'game_character_spell_access','staff_access','UPDATE')",
                )
                .fetch_one(&mut *tx)
                .await?;
                assert!(!can_update);
                eprintln!("POSTGRES_COMPLETED Exiva runtime staff projection lock");
                tx.rollback().await?;
                Ok(())
            })
        })
        .await?;
    Ok(())
}

pub(super) async fn allow_location(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
    digest: [u8; 32],
    allowed: bool,
) -> TestResult {
    use crate::durability::spell_item_transaction as items;
    let fence = current_fence(owner, session).await?.item_fence();
    let permit = owner
        .optional_spell_lane_permit()
        .await
        .ok_or("spell lane")?;
    let command = CommandRef::new(session, CommandId::new(1).map_err(debug)?);
    let mut context = (owner, permit);
    crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass())?
        .run_with_context(&mut context, move |holder, deadline, (owner, permit)| {
            Box::pin(async move {
                let mut tx = items::begin_spell_owner_transaction(holder, deadline).await?;
                let authority = items::assert_spell_item_authority_in_transaction(
                    &mut tx,
                    permit,
                    owner.root,
                    owner.character,
                    owner.holder,
                    &fence,
                    command,
                    digest,
                )
                .await
                .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                let mut preferences =
                    crate::durability::spell_privacy::ExivaPreferences::source_initial_preferences(
                    );
                preferences.allow_all = allowed;
                preferences.allow_own_guild = false;
                preferences.allow_own_party = false;
                preferences.allow_vip_list = false;
                crate::durability::spell_privacy::write_exiva_preferences_in_transaction(
                    &mut tx,
                    &authority,
                    None,
                    &preferences,
                )
                .await
                .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                tx.commit().await?;
                Ok(())
            })
        })
        .await?;
    Ok(())
}

type WireResults = (Vec<(CommandStatus, Vec<u8>)>, Vec<chat::ChatLine>);

pub(in super::super) async fn exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    commands: &[(u32, Vec<u8>)],
    replay: bool,
    feedback_expected: bool,
) -> TestResult<WireResults> {
    exchange_from(
        owner,
        admitted,
        commands,
        replay,
        feedback_expected,
        admitted.continuity.next_command_id,
    )
    .await
}

pub(in super::super) async fn exchange_from(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    commands: &[(u32, Vec<u8>)],
    replay: bool,
    feedback_expected: bool,
    first_command_id: u64,
) -> TestResult<WireResults> {
    let (results, _) = exchange_with_effects(
        owner,
        admitted,
        commands,
        replay,
        feedback_expected,
        first_command_id,
        0,
    )
    .await?;
    Ok(results)
}

pub(in super::super) async fn exchange_with_effects(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    commands: &[(u32, Vec<u8>)],
    replay: bool,
    feedback_expected: bool,
    first_command_id: u64,
    effect_count: usize,
) -> TestResult<(
    WireResults,
    Vec<(u32, oteryn_protocol_oteryn::world_spatial::ActorPosition)>,
)> {
    use oteryn_protocol_oteryn::presentation::{
        PresentationEventKind, STATE_DOMAIN_WORLD_PRESENTATION, decode_presentation_batch,
    };
    let session = *admitted;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async move { serve_admitted(&mut server, session, owner, IDLE_LIVENESS).await };
    let driving = async move {
        let mut effects = Vec::new();
        fn append_effects(
            effects: &mut Vec<(u32, oteryn_protocol_oteryn::world_spatial::ActorPosition)>,
            delta: &oteryn_protocol_oteryn::StateDeltaView<'_>,
        ) -> TestResult {
            if delta.domain_id == STATE_DOMAIN_WORLD_PRESENTATION {
                for event in decode_presentation_batch(delta.payload).map_err(debug)? {
                    if let PresentationEventKind::MagicEffect {
                        effect_id,
                        position,
                        ..
                    } = event.kind
                    {
                        effects.push((effect_id, position));
                    }
                }
            }
            Ok(())
        }
        loop {
            let frame = super::super::item_look_fixtures::read_frame(&mut client).await?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        let mut results = Vec::new();
        let mut feedback = Vec::new();
        for (offset, (kind, payload)) in commands.iter().enumerate() {
            let command_id = first_command_id + if replay { 0 } else { offset as u64 };
            let frame = encode_client_command(
                session.continuity.connection_generation,
                &ClientCommandValue {
                    command_id,
                    command_type: *kind,
                    payload,
                },
            )
            .map_err(debug)?;
            client.write_u32(u32::try_from(frame.len())?).await?;
            client.write_all(&frame).await?;
            loop {
                let frame = super::super::item_look_fixtures::read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() == MessageType::StateDelta {
                    let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload())
                        .map_err(debug)?;
                    if effect_count != 0 {
                        append_effects(&mut effects, &delta)?;
                    }
                    if delta.domain_id == 12 && delta.delta_type == 1 {
                        feedback.push(chat::decode_chat_line(delta.payload).map_err(debug)?);
                    }
                }
                if envelope.message_type() == MessageType::CommandResult {
                    let result = decode_command_result(envelope.payload()).map_err(debug)?;
                    results.push((result.status, result.payload.to_vec()));
                    break;
                }
            }
        }
        while (feedback_expected && feedback.is_empty()) || effects.len() < effect_count {
            let frame = if effects.len() < effect_count {
                tokio::time::timeout(
                    Duration::from_secs(5),
                    super::super::item_look_fixtures::read_frame(&mut client),
                )
                .await
                .map_err(|_| {
                    format!("expected {effect_count} presentation effects, got {effects:?}")
                })??
            } else {
                super::super::item_look_fixtures::read_frame(&mut client).await?
            };
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::StateDelta {
                let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload())
                    .map_err(debug)?;
                if effect_count != 0 {
                    append_effects(&mut effects, &delta)?;
                }
                if delta.domain_id == 12 && delta.delta_type == 1 {
                    feedback.push(chat::decode_chat_line(delta.payload).map_err(debug)?);
                }
            }
        }
        client.shutdown().await?;
        Ok(((results, feedback), effects))
    };
    let (end, results): (_, TestResult<_>) =
        tokio::time::timeout(Duration::from_secs(45), join_two(serving, driving)).await?;
    let results = results?;
    match end {
        crate::gameplay_transport::connection::ConnectionEnd::AdmittedThenDisconnected(current) => {
            *admitted = current
        }
        other => return Err(format!("parameter serving ended: {other:?}").into()),
    }
    Ok(results)
}
