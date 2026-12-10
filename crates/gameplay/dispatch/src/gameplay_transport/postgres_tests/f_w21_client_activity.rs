use super::activity_runtime_fixtures::allocate_ready_instance;
use super::boss_activity_fixtures::{exchange_command, issue_content_and_reset};
use super::boss_difficulty_fixtures::exchange;
use super::fixture::{self, Harness, debug};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session, resume_same_session};
use super::nx4_npc_presence_fixtures::with_harness;
use super::{Dependencies, TestResult, reset};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    ChannelRuntimeV1, CharacterLease, MovementLocalPosition, RuntimeScopeRefV1,
};
use crate::gameplay_transport::activity_runtime::{ActivityRuntimeAssets, ActivityTemplateKey};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, OfferedCapability, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{AdmittedSession, FirstEntryOutcome};
use crate::gameplay_transport::{ComposedFreshAdmission, item_fence_of};
use oteryn_client_ui::boss_difficulty::{BossDifficultyPanel, Intent, apply_result, request};
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_protocol_oteryn::boss_difficulty::{self as wire, Reply, Request};
use oteryn_protocol_oteryn::{CommandStatus, boss_encounter};
use oteryn_session::GatedCommandResult;

const BOSS: &str = "oteryn:boss.phosphorus";
const CREATURE: &str = "oteryn:creature.rat";
const TEMPLATE: &str = "oteryn:room.native_activity_fixture";

#[test]
fn f_w21_client_start_receipt_matches_instance_and_timeout_return() -> TestResult {
    check(
        "f_w21_client_start_receipt_matches_instance_and_timeout_return",
        false,
    )
}

#[test]
fn f_w21_start_ack_loss_recovers_one_instance_and_the_same_receipt() -> TestResult {
    check(
        "f_w21_start_ack_loss_recovers_one_instance_and_the_same_receipt",
        true,
    )
}

fn check(name: &'static str, lose_ack: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name(name.into())
        .stack_size(64 << 20)
        .spawn(move || scenario(lose_ack).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "W21 client activity case panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn scenario(lose_ack: bool) -> TestResult {
    reset();
    with_harness("w21_client_activity", true, async |h| {
        let evidence = RecoverySource::start(h).await?;
        prepare_owned_session(h).await?;
        let world = fixture::fence(1)?.runtime_scope.world_id();
        let (controller, source) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
        let (_, instance_pin) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
        let instance_room = instance_pin.qualified_room().clone();
        let room = source.qualified_room().clone();
        let pin = source.into_channel_pin();
        let deps = Dependencies::with_content(
            pin.clone(),
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut owner = deps.owner(h, &authority);
        owner.evidence = &evidence.evidence;
        owner.active_generation = controller.active();
        owner.rooms = crate::gameplay_transport::composed_test_owner::test_rooms(Some(&deps.room), Some(&deps.room));

        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let store = FreshAdmissionStore::from_root(h.root.clone());
        admitted.item_fence =
            item_fence_of(store.current_session_at(admitted.game_session_id).await?.0);
        let fence = admitted.item_fence.ok_or("source fence")?;
        // Both fixture rooms use the entry-room overlay. Only offer the
        // capabilities this transport scenario exercises.
        static FIXTURE_OFFERS: std::sync::OnceLock<Vec<OfferedCapability>> =
            std::sync::OnceLock::new();
        let supported = [
            9,
            boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1,
            wire::CAPABILITY_BOSS_DIFFICULTY_V1,
        ];
        let offers = FIXTURE_OFFERS.get_or_init(|| {
            BUNDLE_WORLD_OFFERED_CAPABILITIES
                .iter()
                .copied()
                .filter(|offer| supported.contains(&offer.id))
                .collect()
        });
        owner.required_capabilities =
            crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
                &[],
                fence.runtime_scope,
                fence.scope_ownership_generation.get(),
                "policy-1",
                offers,
            )
            .map_err(debug)?;
        let requested = SelectedCapabilities::select(offers, &supported)
            .ok_or("boss difficulty capability not offered")?;
        // The fixture supplies the initial admitted carrier. Bind its selection
        // to the qualified bundle's policy so the real resume can revalidate it.
        admitted.continuity.selected_capabilities = owner
            .required_capabilities
            .authenticate_resume_support(&supported, requested)
            .map_err(debug)?
            .selected();
        assert!(
            admitted
                .continuity
                .selected_capabilities
                .contains(wire::CAPABILITY_BOSS_DIFFICULTY_V1)
        );
        let source_cell = {
            let mut runtime = owner.runtime.lock().await;
            runtime
                .bind_attacker_lease(
                    deps.actor,
                    admitted.game_session_id,
                    CharacterLease::new(
                        crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                            .map_err(debug)?,
                        fence.character_lease_generation,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
            runtime
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            runtime
                .read_actor_position(deps.actor)
                .map_err(debug)?
                .position()
        };
        deps.initialize(&owner).await;
        owner
            .register_current_runtime()
            .await
            .map_err(|_| "register origin")?;
        owner
            .activity_runtimes
            .remember(admitted)
            .map_err(|_| "remember origin")?;
        issue_content_and_reset(h, &pin).await?;
        let instance = register_room(
            h,
            &owner,
            source_cell,
            &instance_room,
            instance_pin.into_channel_pin(),
        )
        .await?;

        let mut panel = BossDifficultyPanel {
            selected: true,
            boss_key: BOSS.into(),
            ..Default::default()
        };
        let opened = client_action(&owner, &mut admitted, &mut panel, Intent::Open).await?;
        assert!(apply_result(&mut panel, &opened));
        assert_eq!(panel.difficulty, 1);
        let context = panel.context.ok_or("server window context")?;
        panel.difficulty = 28;
        let preview = client_action(&owner, &mut admitted, &mut panel, Intent::Preview).await?;
        assert!(apply_result(&mut panel, &preview));
        assert_eq!(
            (panel.context, panel.difficulty, panel.pending),
            (Some(context), 28, false)
        );

        panel.difficulty = 1;
        let source = admitted;
        let started = client_action(&owner, &mut admitted, &mut panel, Intent::Start).await?;
        assert_eq!(started.status, CommandStatus::Accepted);
        assert_ne!(admitted.game_session_id, source.game_session_id);
        assert_eq!(
            admitted.item_fence.ok_or("instance fence")?.runtime_scope,
            instance
        );
        let RuntimeScopeRefV1::Instance { instance_id, .. } = instance else {
            return Err("fixture room must be an instance".into());
        };
        let (scope, difficulty, handoff): (Vec<u8>, i16, Vec<u8>) = sqlx::query_as(
            "SELECT uuid_send(instance_id), difficulty, uuid_send(admission) FROM game_boss_room_activities WHERE boss_key=$1",
        ).bind(BOSS).fetch_one(&h.pool).await?;
        assert_eq!(scope, instance_id);
        assert_eq!(difficulty, 1);

        let cooldown = cooldown_receipt(h, &handoff).await?;
        if lose_ack {
            // The client receives no Start result. Reconnect using the pre-switch session.
            assert!(panel.pending);
            assert_eq!((panel.context, panel.difficulty), (Some(context), 1));
            assert!(request(&mut panel, Intent::Start).is_none());
            let committed = admitted;
            admitted = resume_same_session(
                &owner,
                source.game_session_id,
                &RecoverySource::token(201)?,
                201,
                &supported,
            )
            .await?;
            assert_eq!(admitted.game_session_id, committed.game_session_id);
            assert_eq!(
                admitted.continuity.connection_generation,
                committed.continuity.connection_generation + 1
            );
            assert_eq!(
                admitted
                    .item_fence
                    .ok_or("resumed fixture fence")?
                    .runtime_scope,
                instance
            );
            let outcome = owner
                .retry_native_activity(source, started.command_id, BOSS)
                .await
                .map_err(|_| "recover the committed Start")?;
            let Some(crate::gameplay_transport::native_activity::NativeActivityOutcome::Committed(
                receipt,
            )) = outcome
            else {
                return Err("expected the original admission receipt".into());
            };
            assert_eq!(receipt.handoff_id.as_slice(), handoff);
            assert_eq!(
                sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_boss_room_activities")
                    .fetch_one(&h.pool)
                    .await?,
                1
            );
            assert_eq!(cooldown_receipt(h, &handoff).await?, cooldown);
            for action in [
                Request::Start {
                    context,
                    difficulty: 1,
                },
                Request::Cancel { context },
            ] {
                assert!(matches!(
                    owner
                        .boss_difficulty_wire(
                            source,
                            started.command_id + 1,
                            &wire::encode_request(&action).map_err(debug)?
                        )
                        .await,
                    crate::gameplay_transport::guild_intent::GuildReply::Rejected
                ));
            }
        }
        assert!(apply_result(&mut panel, &started));
        assert_eq!(panel.reply, Some(Reply::Closed { context }));
        assert_eq!(
            (panel.context, panel.difficulty, panel.pending),
            (None, 1, false)
        );
        assert_eq!(
            item_fence_of(store.current_session_at(admitted.game_session_id).await?.0),
            admitted.item_fence
        );

        let return_command = if lose_ack {
            let destination = owner
                .resolve_runtime_view(admitted)
                .await
                .map_err(|_| "resolve recovered room")?
                .ok_or("recovered room owner")?;
            defeat_and_replay_reward(h, &destination, admitted, instance_id).await?;
            boss_encounter::COMMAND_TYPE_BOSS_DEFEATED
        } else {
            boss_encounter::COMMAND_TYPE_BOSS_TIMEOUT
        };
        tokio::time::timeout(std::time::Duration::from_secs(20), async {
            loop {
                let due: bool = sqlx::query_scalar(
                    "SELECT (CASE WHEN $2 THEN exit_deadline ELSE deadline END) <= floor(extract(epoch FROM clock_timestamp())*1000)::bigint FROM game_boss_room_activities WHERE boss_key=$1",
                ).bind(BOSS).bind(lose_ack).fetch_one(&h.pool).await?;
                if due {
                    return Ok::<(), sqlx::Error>(());
                }
            }
        }).await??;
        let (_, reply, scope) =
            exchange_command(&owner, &mut admitted, BOSS, true, return_command).await?;
        assert!(matches!(
            reply,
            boss_encounter::BossActivityReply::Accepted {
                deadline_unix_ms: None,
                ..
            }
        ));
        assert_eq!(
            scope.ok_or("return scope barrier")?.session,
            *admitted.game_session_id.as_bytes()
        );
        assert_eq!(
            admitted.item_fence.ok_or("returned fence")?.runtime_scope,
            fence.runtime_scope
        );
        assert_eq!(
            item_fence_of(store.current_session_at(admitted.game_session_id).await?.0),
            admitted.item_fence
        );
        assert!(panel.context.is_none());
        Ok(())
    })
}

async fn client_action(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    panel: &mut BossDifficultyPanel,
    intent: Intent,
) -> TestResult<GatedCommandResult> {
    let command = request(panel, intent).ok_or("client difficulty action")?;
    assert_eq!(
        (command.capability, command.kind),
        (
            wire::CAPABILITY_BOSS_DIFFICULTY_V1,
            wire::COMMAND_TYPE_BOSS_DIFFICULTY
        )
    );
    assert!(panel.pending);
    let command_id = admitted.continuity.next_command_id;
    let (status, payload) = exchange(owner, admitted, command_id, &command.payload).await?;
    Ok(GatedCommandResult {
        command_id,
        status,
        server_sequence: admitted.continuity.server_sequence,
        payload,
    })
}

async fn cooldown_receipt(h: &Harness, handoff: &[u8]) -> TestResult<(Vec<u8>, i64)> {
    let charged: (Vec<u8>, i64) = sqlx::query_as(
        "SELECT uuid_send(admission), available_at FROM game_character_boss_cooldowns WHERE boss_key=$1",
    ).bind(BOSS).fetch_one(&h.pool).await?;
    assert_eq!(charged.0, handoff);
    Ok(charged)
}

async fn defeat_and_replay_reward(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    instance_id: [u8; 16],
) -> TestResult {
    use crate::foundation::runtime_actor_spell_types::{
        OwnerCombatBatch, OwnerCombatChange, OwnerCombatEffect, SpellOccurrenceBinding,
    };
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::kill_reward::{DrainOutcome, KillSink, record_batch_kills};

    let fence = admitted.item_fence.ok_or("current Instance fence")?;
    let actor = admitted.runtime_actor.ok_or("current Instance actor")?;
    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("active native room content")?;
    let boss = native
        .policies()
        .policies()
        .iter()
        .find(|policy| policy.definition_key == CREATURE)
        .ok_or("qualified fixture creature")?;
    let now = owner.owner_now();
    let batch = {
        let runtime = owner.runtime.lock().await;
        let target = runtime
            .visible_entities()
            .creatures
            .first()
            .ok_or("living fixture boss")?
            .actor;
        OwnerCombatBatch {
            caster: actor,
            attacker: crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                .map_err(debug)?,
            current_lease_generation: fence.character_lease_generation,
            command: CommandRef::new(admitted.game_session_id, CommandId::new(91).map_err(debug)?),
            occurrence: SpellOccurrenceBinding {
                id: "boss-activity:ordinary-lethal".into(),
                revisions: ["r1"; 5].map(str::to_owned),
            },
            binding: b"boss-activity-ordinary-lethal".to_vec(),
            anchor: None,
            now_us: Some(now),
            now_ms: now.get() / 1_000,
            effects: vec![OwnerCombatEffect {
                target,
                sub_ordinal: 0,
                change: OwnerCombatChange::Damage {
                    target_atom: runtime.creature_spell_target_atom(target).map_err(debug)?,
                    magnitude: boss.maximum_health,
                },
            }],
            deferred: None,
        }
    };
    let read_mints = || {
        sqlx::query_scalar::<_, Vec<u8>>(
            "SELECT uuid_send(item_instance_id) FROM game_item_mint_receipts WHERE death_instance_id=encode($1,'hex')::uuid ORDER BY item_instance_id",
        ).bind(instance_id.as_slice()).fetch_all(&h.pool)
    };
    let mut minted = Vec::new();
    for first in [true, false] {
        {
            let mut runtime = owner.runtime.lock().await;
            let staged = runtime.stage_spell_batch(&batch).map_err(debug)?;
            let receipt = runtime.commit_spell_batch(staged).map_err(debug)?;
            assert_eq!(receipt.applied, first);
            let attack = owner.states.attack.lock().await;
            record_batch_kills(
                &mut runtime,
                KillSink {
                    prey: None,
                    activity: &[],
                    queue: attack.kills(),
                    rewards: native.reward_table(),
                    charms: None,
                },
                &receipt,
                now.get() / 1_000,
            );
            assert!(attack.kills().has_session(admitted.game_session_id));
        }
        assert_eq!(
            owner.drain_kill_rewards(admitted.game_session_id).await,
            DrainOutcome::Drained
        );
        if first {
            minted = read_mints().await?;
            assert!(
                minted.len() > 1,
                "the first defeat mints corpse and ordinary loot"
            );
        } else {
            assert_eq!(
                read_mints().await?,
                minted,
                "replaying the defeat mints nothing twice"
            );
        }
    }
    let highest: i16 = sqlx::query_scalar(
        "SELECT highest_defeated FROM game_character_boss_difficulty_records WHERE character_id=encode($1,'hex')::uuid AND boss_key=$2",
    ).bind(fence.character_id.as_bytes().as_slice()).bind(BOSS).fetch_one(&h.pool).await?;
    assert_eq!(highest, 1);
    Ok(())
}

async fn register_room<'room>(
    h: &Harness,
    owner: &ComposedFreshAdmission<'room, '_, '_>,
    source_cell: MovementLocalPosition,
    instance_room: &'room crate::content::QualifiedNativeEntryRoom,
    pin: ChannelContentPin,
) -> TestResult<RuntimeScopeRefV1> {
    let instance = allocate_ready_instance(h, 88).await?;
    let world = instance.world_id();
    let policy = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("native creature content")?
        .policies()
        .policies()
        .iter()
        .find(|policy| policy.definition_key == CREATURE && policy.reward_boss == Some(false))
        .ok_or("source-qualified rat for isolated activity fixture")?;
    let assignment = h
        .root
        .read_runtime_scope_assignment(instance)
        .await
        .map_err(debug)?
        .ok_or("allocated Instance")?;
    let mut runtime = ChannelRuntimeV1::from_committed_scope_assignment(
        instance,
        h.node.fact().node_id(),
        h.node.fact().registration_revision(),
        assignment.ownership_generation,
        assignment.source_revision,
        &assignment.decision_identity,
        4,
        pin.clone(),
    )
    .map_err(debug)?;
    let reference =
        crate::world_runtime::ReferenceContentGeneration::from_content(instance_room.door())
            .map_err(debug)?;
    let generation =
        crate::foundation::ScopeOwnershipGeneration::new(assignment.ownership_generation)
            .map_err(debug)?;
    let door_fence = crate::world_runtime::ScopeContentGenerationFence::for_test(
        instance, generation, reference,
    );
    let door = crate::world_runtime::bind_native_entry_door(
        instance_room.door(),
        &door_fence,
        instance,
        generation,
    )
    .map_err(debug)?;
    let start = instance_room.entry_start();
    let entry = MovementLocalPosition {
        x: start.x,
        y: start.y,
        floor: start.floor,
    };
    let cells = instance_room.movement_cells();
    let boss_cell = (-8_i32..=8)
        .flat_map(|dy| (-8_i32..=8).map(move |dx| (dx, dy)))
        .map(|(dx, dy)| MovementLocalPosition {
            x: start.x + dx,
            y: start.y + dy,
            floor: start.floor,
        })
        .find(|cell| {
            *cell != entry
                && crate::gameplay_transport::respawn_cell_admissible(
                    cells.index(),
                    cells.scope(),
                    world,
                    pin.server_artifact_digest(),
                    door.blocking_cells(),
                    *cell,
                )
        })
        .ok_or("a second actual qualified walkable cell")?;

    runtime
        .install_companion_policies(
            crate::foundation::CompiledCreaturePolicies::from_active_artifact(
                pin.server_artifact_digest(),
                vec![policy.as_ref().clone()],
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    runtime
        .realize_native_qualification_spawn(pin, CREATURE, boss_cell)
        .map_err(debug)?;

    sqlx::query("INSERT INTO game_boss_room_catalogue(boss_key,content_revision,boss_creature_key,minimum_players,maximum_players,minimum_level,cooldown_seconds,time_limit_seconds,lever_positions,room_template_key,reward_key,enabled,template_revision,entry_positions,exit_position,boss_position,after_kill_seconds) VALUES($1,'content-1',$2,1,1,1,60,5,$3,$4,'fixture:reward',true,'fixture-r1',$5,$6,$7,1)")
        .bind(BOSS).bind(CREATURE).bind(serde_json::json!([cell_json(source_cell)]))
        .bind(TEMPLATE).bind(serde_json::json!([cell_json(entry)]))
        .bind(cell_json(source_cell)).bind(cell_json(boss_cell)).execute(&h.pool).await?;
    owner
        .register_activity_runtime(
            ActivityTemplateKey {
                key: TEMPLATE.into(),
                revision: "fixture-r1".into(),
            },
            &assignment,
            runtime,
            door,
            ActivityRuntimeAssets {
                movement_cells: cells.into(),
                rooms: crate::gameplay_transport::composed_test_owner::test_rooms(Some(instance_room), Some(instance_room)),
            },
        )
        .await
        .map_err(|_| "register genuine destination owner")?;

    Ok(instance)
}

fn cell_json(cell: MovementLocalPosition) -> serde_json::Value {
    serde_json::json!({"x": cell.x, "y": cell.y, "floor": cell.floor})
}
