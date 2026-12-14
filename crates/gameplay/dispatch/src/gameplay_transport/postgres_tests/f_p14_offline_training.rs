use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session, training_world_fixture};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition, NodeId};
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority, UseCommand},
    item_view::{ItemKey, ItemViewContinuity, ItemViewError, SessionItemView},
    loop_training::wire::dispatch,
};
use crate::map::{overlay::TilePos, view::placement_key};
use oteryn_gameplay_progression::loop_training::TrainingRates;
use oteryn_protocol_oteryn::loop_training::{COMMAND_TYPE_OFFLINE_TRAINING, TrainingResult};
use std::{sync::Arc, time::Duration};

#[derive(Clone, Copy)]
enum Target {
    Unmapped,
    Dummy,
    StatueOnNoLogoutTile,
    LostReply,
    Settlement {
        family: u8,
        elapsed: i64,
        trained: u32,
        vocation: &'static str,
        magic_divisor: u32,
    },
}

#[test]
fn f_p14_unmapped_handle_refuses_without_reserving_logout() -> TestResult {
    run_case(
        "f_p14_unmapped_handle_refuses_without_reserving_logout",
        [Target::Unmapped],
    )
}

#[test]
fn f_p14_mapped_dummy_refuses_without_reserving_statue_logout() -> TestResult {
    run_case(
        "f_p14_mapped_dummy_refuses_without_reserving_statue_logout",
        [Target::Dummy],
    )
}

#[test]
fn f_p14_no_logout_player_tile_refuses_without_writing_training_marker() -> TestResult {
    run_case(
        "f_p14_no_logout_player_tile_refuses_without_writing_training_marker",
        [Target::StatueOnNoLogoutTile],
    )
}

#[test]
fn f_p14_lost_statue_reply_and_repeated_admission_charge_only_the_current_lease() -> TestResult {
    run_case(
        "f_p14_lost_statue_reply_and_repeated_admission_charge_only_the_current_lease",
        [Target::LostReply],
    )
}

#[test]
fn f_p14_settlement_excludes_the_break_and_caps_the_pool_with_exact_skill_tries() -> TestResult {
    // Tibia Get Help 178: the initial 600 seconds neither train nor refill.
    // https://www.tibia.com/support/?subtopic=gethelp&entryid=178
    // TibiaWiki Training School, Mathematics: magic uses half promoted mana
    // regeneration, melee and shielding use 15 tries/minute, distance uses 12.
    // Crystal 201189f8 data/XML/vocations.xml:10,75,107 supplies the 6/2/3-second ticks.
    // https://tibia.fandom.com/wiki/Training_School#Mathematics
    let name = "f_p14_settlement_excludes_the_break_and_caps_the_pool_with_exact_skill_tries";
    let cases = [
        (0, 600, 0, "none", 6),
        (0, 1200, 600, "none", 6),
        (0, 1200, 600, "sorcerer", 2),
        (0, 1200, 600, "paladin", 3),
        (1, 1200, 600, "none", 6),
        (2, 1200, 600, "none", 6),
        (3, 1200, 600, "none", 6),
        (4, 1200, 600, "none", 6),
        (5, 1200, 600, "none", 6),
        (5, 100_000, 43_200, "none", 6),
    ];
    run_case(
        name,
        cases.map(
            |(family, elapsed, trained, vocation, magic_divisor)| Target::Settlement {
                family,
                elapsed,
                trained,
                vocation,
                magic_divisor,
            },
        ),
    )
}

fn run_case<const N: usize>(name: &'static str, targets: [Target; N]) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    // The full statue connection also runs the serving and terminal-release stacks.
    let stack_mib = if targets
        .iter()
        .any(|target| matches!(target, Target::LostReply))
    {
        128
    } else {
        64
    };
    std::thread::Builder::new()
        .stack_size(stack_mib << 20)
        .spawn(move || {
            let result = targets
                .into_iter()
                .try_for_each(|target| scenario(target).map_err(|error| error.to_string()));
            eprintln!("POSTGRES_CASE_COMPLETED {name} success={}", result.is_ok());
            result
        })?
        .join()
        .map_err(|_| format!("{name} panicked"))??;
    Ok(())
}

fn scenario(target: Target) -> TestResult {
    run(async move |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "f_p14_refusal", true, false).await?;
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        let active = controller.active().ok_or("active content")?;
        let index = active
            .native_gameplay()
            .and_then(|native| native.item_index())
            .ok_or("item index")?;
        let flags = match target {
            Target::StatueOnNoLogoutTile => [9, 1],
            _ => [1, 1],
        };
        let world = training_world_fixture::training_world(
            index,
            deps.admitted,
            flags,
            0,
            "oteryn:item.tibia.i16198",
        )?;
        let cells = world
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            ChannelContentPin::from_activation(
                deps.admitted.world_id,
                1,
                active.identity().server_artifact_digest(),
                active.identity().client_artifact_digest(),
                pin.frame_binding().digest(),
                world.map_revision_digest(),
                (1, 0, 7),
            ),
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: 1,
                    y: 0,
                    floor: 7,
                },
            )
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);

        let (consumer, clock, activation, _) =
            crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(id(40));
        harness
            .root
            .latch_premium_activation(
                &activation.activation_id,
                activation.switch_over_us,
                activation.switch_over_us + 60_000_000,
            )
            .await
            .map_err(debug)?;
        let premium =
            crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
                consumer,
                Some(clock),
                Some(activation),
                Some(harness.root.clone()),
            );
        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        owner.premium_coordinator = Some(&premium);
        let rates = TrainingRates::from_json(include_bytes!(
            "../../../../../../rulesets/training/crystal-201189f-v1.json"
        ))
        .map_err(debug)?;
        Arc::get_mut(&mut owner.states)
            .ok_or("isolated owner state")?
            .training
            .config = Some(Arc::new(rates));
        deps.initialize(&owner).await;
        owner.clock_origin -= Duration::from_secs(1);
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let store = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        );
        let current = store.current_session(admitted.game_session_id).await?;
        deps.runtime
            .lock()
            .await
            .bind_attacker_lease(
                deps.actor,
                admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        if let Target::Settlement { vocation, .. } = target
            && vocation != "none"
        {
            seed_vocation(&owner, admitted, vocation).await?;
        }
        owner.admit_loop_training(&mut admitted).await;
        assert_eq!(admitted.first_entry, FirstEntryOutcome::Positioned);
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 18, 21, 54])
                .ok_or("training capabilities")?;

        match target {
            Target::LostReply => {
                let statue = index
                    .definition_ref("Item", "oteryn:item.tibia.i16198", "definition-r1")
                    .ok_or("statue definition")?;
                lose_statue_reply(&owner, admitted, statue).await?;
                settle(&harness, &deps, &owner, admitted, (3, 1200, 600, 6)).await?;
            }
            Target::Settlement {
                family,
                elapsed,
                trained,
                magic_divisor,
                ..
            } => {
                admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                    owner.offered_capabilities(),
                    &[4, 6, 18, 21, 54, 604],
                )
                .ok_or("choice capability")?;
                let reply = dispatch(
                    &owner,
                    admitted,
                    UseCommand {
                        game_session_id: admitted.game_session_id,
                        command_id: 1,
                        item_fence: admitted.item_fence,
                    },
                    oteryn_protocol_oteryn::loop_training::COMMAND_TYPE_OFFLINE_TRAINING_CHOOSE,
                    &[family],
                    None,
                )
                .await
                .ok_or("choice reply")?;
                assert_eq!((reply.disposition, reply.pool_seconds), (3, 43_200));
                if family == 3 {
                    let wire = oteryn_protocol_oteryn::loop_training::encode_training_result(reply)
                        .map_err(debug)?;
                    eprintln!("P14_CHOOSE_REPLY {wire:?}");
                }
                settle(
                    &harness,
                    &deps,
                    &owner,
                    admitted,
                    (family, elapsed, trained, magic_divisor),
                )
                .await?;
            }
            _ => assert_refused(&harness, &owner, admitted, world.base().digest(), target).await?,
        }
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

async fn assert_refused(
    harness: &Harness,
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    bundle_digest: [u8; 32],
    target: Target,
) -> TestResult {
    let ordinal = if matches!(target, Target::Dummy) {
        2
    } else {
        1
    };
    let key = ItemKey::MapBase {
        bundle_digest,
        placement_key: placement_key(
            TilePos {
                x: 2,
                y: 0,
                floor: -7,
            },
            ordinal,
        )
        .ok_or("placement key")?,
        reset_epoch: 0,
    };
    let mut items = SessionItemView::resume(ItemViewContinuity::default()).with_map_view();
    let handle = items
        .map_view(&[key], |table| {
            table.handle(&key).ok_or(ItemViewError::LimitExceeded)
        })
        .map_err(debug)?;
    let handle = u8::try_from(handle.get())?;
    assert!(handle < 126);
    let handle = if matches!(target, Target::Unmapped) {
        handle + 1
    } else {
        handle
    };
    let reply = dispatch(
        owner,
        admitted,
        UseCommand {
            game_session_id: admitted.game_session_id,
            command_id: 1,
            item_fence: admitted.item_fence,
        },
        COMMAND_TYPE_OFFLINE_TRAINING,
        &[8, handle],
        Some(&items),
    )
    .await;
    assert_eq!(reply, Some(TrainingResult::REFUSED));
    let state: (i16, i64, i16) = sqlx::query_as(
        "SELECT session_state,
                    (SELECT count(*) FROM game_character_training_markers WHERE cause='logout'),
                    (SELECT offline_skill FROM game_character_build_state)
             FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid",
    )
    .bind(admitted.game_session_id.as_bytes().as_slice())
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(state, (2, 0, -1));
    assert!(
        owner
            .runtime
            .lock()
            .await
            .player_control_facts(
                admitted.runtime_actor.ok_or("current actor")?,
                admitted.game_session_id,
            )
            .is_ok()
    );
    Ok(())
}

async fn lose_statue_reply(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    statue: std::num::NonZeroU32,
) -> TestResult {
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use oteryn_protocol_oteryn::world_map::{
        MapDefinition, MapOrigin, STATE_DOMAIN_WORLD_MAP_VIEW, decode_world_map_snapshot,
    };
    use oteryn_protocol_oteryn::{
        ClientCommandValue, MessageType, decode_snapshot_chunk, decode_wire_envelope,
        encode_client_command,
    };
    use tokio::io::AsyncWriteExt;

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let driving = async move {
        let mut handle = None;
        loop {
            let raw = super::item_look_fixtures::read_frame(&mut client).await?;
            let frame = decode_wire_envelope(&raw)?;
            match frame.message_type() {
                MessageType::SnapshotChunk => {
                    let (_, domains) = decode_snapshot_chunk(frame.payload())?;
                    for domain in domains
                        .into_iter()
                        .filter(|domain| domain.domain_id == STATE_DOMAIN_WORLD_MAP_VIEW)
                    {
                        let map = decode_world_map_snapshot(domain.payload).map_err(debug)?;
                        for item in map.tiles.iter().flat_map(|tile| &tile.items) {
                            if item.definition == MapDefinition::Item(statue)
                                && let MapOrigin::Handle(published) = item.origin
                            {
                                handle = Some(published);
                            }
                        }
                    }
                }
                MessageType::SnapshotCommit => break,
                _ => {}
            }
        }
        let mut handle = handle.ok_or("published statue handle")?.get();
        let mut payload = vec![8];
        while handle >= 128 {
            payload.push((handle as u8 & 127) | 128);
            handle >>= 7;
        }
        payload.push(handle as u8);
        let bytes = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id: admitted.continuity.next_command_id,
                command_type: COMMAND_TYPE_OFFLINE_TRAINING,
                payload: &payload,
            },
        )?;
        client.write_u32(u32::try_from(bytes.len())?).await?;
        client.write_all(&bytes).await?;
        drop(client);
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, ()) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::select! {
            result = async {
                // Keep the full serving future off the lexical fixture's stack.
                let serving = Box::pin(serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS));
                let (end, sent) = tokio::join!(serving, driving);
                sent?;
                Ok::<_, Box<dyn std::error::Error>>((end, ()))
            } => result,
            maintenance = super::item_craft_fixtures::maintain_ready(owner) => {
                maintenance?;
                Err("fixture maintenance stopped".into())
            }
        }
    })
    .await??;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
        "{end:?}"
    );
    Ok(())
}

async fn settle(
    harness: &Harness,
    deps: &Dependencies,
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    previous: AdmittedSession,
    (family, elapsed, trained, magic_divisor): (u8, i64, u32, u32),
) -> TestResult {
    use crate::domain::character_build::{BuildFormula, cumulative_progress};
    use crate::durability::fresh_admission::FreshAdmissionStore;
    use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};

    let prior = previous.item_fence.ok_or("previous lease")?;
    let logout: (i16, i64, i16) = sqlx::query_as(
        "SELECT session_state,
                (SELECT count(*) FROM game_character_training_markers WHERE cause='logout'
                   AND game_session_id=encode($1,'hex')::uuid AND lease_generation=$2::text::numeric),
                (SELECT offline_skill FROM game_character_build_state)
         FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid",
    )
    .bind(previous.game_session_id.as_bytes().as_slice())
    .bind(prior.character_lease_generation.to_string())
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(logout, (3, 1, i16::from(family)));
    let before = harness
        .root
        .read_character_build_state(owner.character, prior.character_id)
        .await
        .map_err(debug)?;
    // The fixture commits the same login request again to represent a lost admission response.
    let (session, _) = super::full_world_support::relogin_request(harness).await?;
    let store = FreshAdmissionStore::from_root(harness.root.clone());
    let current = crate::gameplay_transport::item_fence_of(store.current_session(session).await?)
        .ok_or("successor lease")?;

    // Set the durable interval to an exact number of seconds using the successor's clock.
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let updated = sqlx::query(
        "UPDATE game_character_training_markers m
         SET committed_at_us=s.training_created_at_us-$2::bigint*1000000, as_of_us=s.training_created_at_us-$2::bigint*1000000
         FROM game_durability_reconnect_sessions s
         WHERE s.game_session_id=encode($1,'hex')::uuid
           AND m.game_session_id=s.training_predecessor_session AND m.cause='logout'",
    ).bind(session.as_bytes().as_slice()).bind(elapsed).execute(&mut *tx).await?;
    assert_eq!(updated.rows_affected(), 1);
    sqlx::query(
        "UPDATE game_character_build_receipts b SET committed_at=m.committed_at_us/1000
         FROM game_character_training_markers m WHERE m.build_occurrence_id=b.build_occurrence_id AND m.cause='logout'",
    ).execute(&mut *tx).await?;
    tx.commit().await?;

    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(
                actor,
                MovementLocalPosition {
                    x: 1,
                    y: 0,
                    floor: 7,
                },
            )
            .map_err(debug)?;
        actor
    };
    deps.initialize_player(owner, actor, session).await;
    let mut admitted = AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(actor),
        item_fence: Some(current),
        ..previous
    };
    admitted.continuity.connection_generation = current.connection_generation.get();
    let _clock = test_clock::set(Schedule::default(), 0);
    let mut stale = admitted;
    stale.item_fence = Some(
        crate::durability::item_transfer::CurrentCharacterItemFence {
            connection_generation: prior.connection_generation,
            character_lease_generation: prior.character_lease_generation,
            ..current
        },
    );
    owner.admit_loop_training(&mut stale).await;
    assert_eq!(stale.first_entry, FirstEntryOutcome::RefusedUnavailable);
    owner.admit_loop_training(&mut admitted).await;
    assert_eq!(admitted.first_entry, FirstEntryOutcome::Positioned);
    let after = harness
        .root
        .read_character_build_state(owner.character, current.character_id)
        .await
        .map_err(debug)?;
    let formula = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .and_then(|native| native.training_formula())
        .ok_or("native skill formula")?;
    if family == 3 {
        let comparison = owner
            .offline_training_skills(admitted)
            .await
            .ok_or("successor comparison")?;
        eprintln!("P14_SETTLED_COMPARISON {:?}", comparison.encode());
    }
    let family = usize::from(family);
    let cumulative = |build: &crate::durability::character_build::DurableBuildState, family| {
        let (level, tries, floor) = if family == 0 {
            let (level, tries) = build.magic();
            (level, tries, 0)
        } else {
            let (level, tries) = build.skills()[family - 1];
            (level, tries, 10)
        };
        cumulative_progress(level, tries, floor, |level| {
            formula.required(build.vocation(), family, level)
        })
    };
    let tries = match family {
        0 => trained / magic_divisor,
        5 => trained / 5,
        _ => trained / 4,
    };
    assert_eq!(
        cumulative(&after, family) - cumulative(&before, family),
        u64::from(tries),
        "family {family}, elapsed {elapsed}"
    );
    assert_eq!(
        cumulative(&after, 6) - cumulative(&before, 6),
        u64::from(trained / 4),
        "shielding for family {family}, elapsed {elapsed}",
    );
    for other in (0..=5).filter(|&other| other != family) {
        assert_eq!(cumulative(&after, other), cumulative(&before, other));
    }
    assert_eq!(after.skills()[6], before.skills()[6]);
    let snapshot = async || -> TestResult<(i32, i16, i64, i64, String)> {
        Ok(sqlx::query_as(
            "SELECT offline_pool_s, offline_skill,
                    (SELECT count(*) FROM game_character_training_markers WHERE cause='logout'),
                    (SELECT count(*) FROM game_character_training_markers WHERE cause='offline_settlement'
                       AND game_session_id=encode($1,'hex')::uuid AND lease_generation=$2::text::numeric),
                    committed_character_revision::text
             FROM game_character_build_state",
        ).bind(session.as_bytes().as_slice()).bind(current.character_lease_generation.to_string())
            .fetch_one(&harness.pool).await?)
    };
    let settled = snapshot().await?;
    let expected_pool = if elapsed == 100_000 {
        43_200
    } else {
        43_200 - i32::try_from(trained)?
    };
    assert_eq!(
        (settled.0, settled.1, settled.2, settled.3),
        (expected_pool, -1, 1, 1)
    );
    admitted.first_entry = FirstEntryOutcome::Positioned;
    owner.admit_loop_training(&mut admitted).await;
    assert_eq!(admitted.first_entry, FirstEntryOutcome::Positioned);
    assert_eq!(snapshot().await?, settled);
    assert_eq!(
        harness
            .root
            .read_character_build_state(owner.character, current.character_id)
            .await
            .map_err(debug)?,
        after
    );
    Ok(())
}

async fn seed_vocation(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    vocation: &str,
) -> TestResult {
    use crate::durability::character_build::{
        BuildCause, BuildChangeRequest, BuildOccurrence, convert_vocation,
    };
    use crate::durability::character_progression::CurrentCharacterGameplayFence;

    let item = admitted.item_fence.ok_or("current item fence")?;
    let root = owner.root;
    let revision = root
        .read_current_character(owner.character, item.character_id)
        .await
        .map_err(debug)?
        .revision;
    let fence = CurrentCharacterGameplayFence {
        character_id: item.character_id,
        game_session_id: item.game_session_id,
        connection_generation: item.connection_generation,
        character_lease_generation: item.character_lease_generation,
        runtime_scope: item.runtime_scope,
        scope_ownership_generation: item.scope_ownership_generation,
        expected_character_revision: revision,
    };
    let formula = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .and_then(|native| native.training_formula())
        .ok_or("native skill formula")?;
    let before = root
        .read_character_build_state(owner.character, item.character_id)
        .await
        .map_err(debug)?;
    let after = convert_vocation(formula, &before, vocation).map_err(debug)?;
    owner
        .revision_sequencer
        .acquire(item.character_id)
        .await
        .commit_build(
            root,
            owner.character,
            owner.holder,
            fence,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(78)).map_err(debug)?,
                cause: BuildCause::VocationChoice,
                before,
                after,
                pruned_stance: None,
            },
            formula,
            None,
        )
        .await
        .map_err(debug)?;
    Ok(())
}
