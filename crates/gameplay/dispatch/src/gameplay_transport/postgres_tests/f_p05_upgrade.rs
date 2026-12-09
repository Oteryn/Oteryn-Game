use std::future::Future;
use std::pin::Pin;

use super::cyclopedia_fixtures::support::exchange;
use super::fixture::{Harness, debug, id};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::ChannelContentPin;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority, UseCommand,
};
use crate::gameplay_transport::item_move::{EquipmentMove, EquipmentMoveResult};
use crate::gameplay_transport::item_view::ItemKey;
use crate::gameplay_transport::{ComposedFreshAdmission, item_fence_of};
use oteryn_gameplay_quests::quest::task_board;
use oteryn_protocol_oteryn::item_view::EquipmentSlot;
use oteryn_protocol_oteryn::{CommandStatus, task_board as wire};

#[test]
fn f_p05_malformed_upgrade_path_leaves_points_and_items_unchanged() -> TestResult {
    scenario(
        "f_p05_malformed_upgrade_path_leaves_points_and_items_unchanged",
        |owner, admitted, h| {
            Box::pin(async move {
                seed_ranks(h, 10_000, [0, 1, 2, 3]).await?;
                let before = snapshot(h).await?;
                // Zero-based path 4 is out of range. The encoder rejects it, so feed
                // the exact malformed frame a client could send directly.
                let (status, reply) = command(owner, admitted, &[8, 18, 16, 4, 26, 0]).await?;
                assert_eq!(status, CommandStatus::Rejected);
                assert!(reply.is_empty());
                assert_eq!(snapshot(h).await?, before);
                Ok(())
            })
        },
    )
}

#[test]
fn f_p05_maxed_upgrade_path_refuses_without_spending_points() -> TestResult {
    scenario(
        "f_p05_maxed_upgrade_path_refuses_without_spending_points",
        |owner, admitted, h| Box::pin(assert_refusal(owner, admitted, h, 10_000, 355, 6, 0)),
    )
}

#[test]
fn f_p05_upgrade_one_point_short_refuses_without_mutating_ranks() -> TestResult {
    scenario(
        "f_p05_upgrade_one_point_short_refuses_without_mutating_ranks",
        |owner, admitted, h| Box::pin(assert_refusal(owner, admitted, h, 4, 0, 4, 5)),
    )
}

#[test]
fn f_p05_upgrade_charges_donor_costs_at_rank_boundaries() -> TestResult {
    scenario(
        "f_p05_upgrade_charges_donor_costs_at_rank_boundaries",
        |owner, admitted, h| {
            Box::pin(async move {
                // Crystal 201189f8 src/io/iobountytasks.cpp:569-598,668-780
                // supplies 5 + 12 * old rank. Canary 47dfd51f
                // data/modules/scripts/taskboard/rules.lua:39-67,1188-1238
                // supplies the accepted curve at the 15, 55 and 355 boundaries.
                seed_ranks(h, 10_000, [0, 14, 54, 354]).await?;
                let items_before = item_state(h).await?;
                for (path, balance, next_cost, ranks) in [
                    (0, 9995, 17, [1, 14, 54, 354]),
                    (1, 9822, 185, [1, 15, 54, 354]),
                    (2, 9169, 665, [1, 15, 55, 354]),
                    (3, 4916, 0, [1, 15, 55, 355]),
                ] {
                    let reply = upgrade(owner, admitted, path).await?;
                    assert_eq!(reply.refusal, 0);
                    assert_eq!(reply.bounty_points, balance);
                    assert_eq!(reply.talisman.map(|value| value.level), ranks);
                    assert_eq!(reply.talisman[usize::from(path)].next_cost, next_cost);
                    assert_eq!(
                        ledger(h).await?,
                        (i64::try_from(balance)?, ranks.map(i64::from)),
                    );
                }
                assert_eq!(item_state(h).await?, items_before);
                Ok(())
            })
        },
    )
}

#[test]
fn f_p05_purchase_replays_after_lost_ack_and_fences_superseded_upgrade() -> TestResult {
    scenario_with_recovery(
        "f_p05_purchase_replays_after_lost_ack_and_fences_superseded_upgrade",
        true,
        |owner, admitted, h| {
            Box::pin(async move {
                use crate::durability::character_progression::{
                    CharacterProgressionError, CurrentCharacterGameplayFence,
                };
                use crate::durability::quest_state::QuestCause;
                use crate::durability::task_board::TaskBoardCommand;
                use crate::foundation::{CommandId, CommandRef};
                use crate::gameplay_transport::connection::{
                    ConnectionEnd, ControlLossResult, IDLE_LIVENESS, serve_admitted,
                };
                use crate::gameplay_transport::task_board::TASK_BOARD_LOST_ACK;
                use crate::gameplay_transport::tcp_tls::write_frame;
                use oteryn_gameplay_quests::quest::task_board::full::TaskBoardAction;
                use tokio::io::AsyncWriteExt;

                seed_purchase_gold(owner, h).await?;
                seed_ranks(h, 25, [0, 0, 0, 0]).await?;
                let purchase = request(17, 0)?;
                let before = *admitted;
                let command_id = before.continuity.next_command_id;
                let frame = oteryn_protocol_oteryn::encode_client_command(
                    before.continuity.connection_generation,
                    &oteryn_protocol_oteryn::ClientCommandValue {
                        command_id,
                        command_type: wire::COMMAND_TYPE_TASK_BOARD,
                        payload: &purchase,
                    },
                )
                .map_err(debug)?;
                let (mut server, mut client) = tokio::io::duplex(1 << 20);
                write_frame(&mut client, &frame).await?;
                client.shutdown().await?;
                let end = TASK_BOARD_LOST_ACK
                    .scope(
                        (),
                        serve_admitted(&mut server, before, owner, IDLE_LIVENESS),
                    )
                    .await;
                let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
                    return Err(format!("lost purchase acknowledgement ended with {end:?}").into());
                };
                drop(server);
                drop(client);
                let grant = purchase_proof(h).await?;
                let reference = CommandRef::new(lost.game_session_id, CommandId::new(command_id)?);
                let stale = owner
                    .current_quest_fence(lost.game_session_id)
                    .await
                    .map_err(|()| "original lease fence read")?
                    .ok_or("original lease fence")?;
                owner.root.await_ready().await?;
                assert_eq!(
                    owner
                        .lose_control_for_cause(lost, std::time::Duration::ZERO, None)
                        .await,
                    ControlLossResult::Recorded,
                );
                let (mut resumed, replay) = super::item_mutation_receipt::resume_replay_command(
                    owner,
                    lost,
                    reference,
                    wire::COMMAND_TYPE_TASK_BOARD,
                    &purchase,
                    before.continuity.server_sequence,
                )
                .await?;
                let reply = wire::full::decode_reply(&replay).map_err(debug)?;
                assert_eq!((reply.refusal, reply.bounty_points), (0, 25));
                assert_eq!(purchase_proof(h).await?, grant);
                let current = owner
                    .current_quest_fence(resumed.game_session_id)
                    .await
                    .map_err(|()| "resumed lease fence read")?
                    .ok_or("resumed lease fence")?;
                assert_ne!(stale.connection_generation, current.connection_generation);
                // A reconnect supersedes the transport. Independently exercise the
                // lease guard on the current transport with the previous lease number.
                let previous_lease = CurrentCharacterGameplayFence {
                    character_lease_generation: current
                        .character_lease_generation
                        .checked_sub(1)
                        .filter(|generation| *generation > 0)
                        .ok_or("previous lease generation")?,
                    ..current
                };
                let before_stale = snapshot(h).await?;
                for (fence, command) in [(stale, 900_005), (previous_lease, 900_006)] {
                    let result = h
                        .root
                        .commit_task_board(
                            owner.character,
                            owner.holder,
                            fence,
                            TaskBoardCommand {
                                cause: QuestCause::Command(CommandRef::new(
                                    fence.game_session_id,
                                    CommandId::new(command)?,
                                )),
                                action: TaskBoardAction::UpgradeTalisman { path: 0 },
                                payload_binding: request(18, 0)?,
                                fee_change: None,
                            },
                            owner
                                .shared_task_board_catalogue()
                                .ok_or("Task Board catalogue")?,
                            None,
                        )
                        .await;
                    assert!(
                        matches!(result, Err(CharacterProgressionError::AuthorityRejected)),
                        "{fence:?}: {result:?}"
                    );
                    assert_eq!(snapshot(h).await?, before_stale);
                }
                let accepted = upgrade(owner, &mut resumed, 0).await?;
                assert_eq!(
                    (
                        accepted.refusal,
                        accepted.bounty_points,
                        accepted.talisman[0].level
                    ),
                    (0, 20, 1)
                );
                assert_eq!(purchase_proof(h).await?, grant);
                Ok(())
            })
        },
    )
}

#[test]
fn f_p05_minted_and_equipped_talisman_doubles_bestiary_but_not_bounty_credit() -> TestResult {
    scenario(
        "f_p05_minted_and_equipped_talisman_doubles_bestiary_but_not_bounty_credit",
        |owner, admitted, h| {
            Box::pin(async move {
                seed_ranks(h, 25, [0, 0, 0, 355]).await?;
                let (item, reply) = buy_and_equip(owner, admitted, h).await?;
                assert_eq!(
                    (reply.talisman[3].level, reply.talisman[3].bonus),
                    (355, 10_000)
                );
                seed_active_bounty(h, false).await?;

                assert_eq!(
                    live_bounty_bonuses(owner, admitted).await?,
                    [300, 0, 0, 10_000]
                );
                kill_rat(owner, admitted, 1).await?;
                assert_eq!(kill_progress(owner, admitted, h).await?, (1, 2));

                assert_eq!(
                    owner
                        .move_equipment(
                            admitted.runtime_actor.ok_or("attacker")?,
                            item_command(admitted, 900_003),
                            EquipmentMove::Unequip {
                                item: ItemKey::Instance(item),
                                from: EquipmentSlot::Ammo,
                            }
                        )
                        .await,
                    EquipmentMoveResult::Committed,
                );
                assert_eq!(live_bounty_bonuses(owner, admitted).await?, [0; 4]);
                kill_rat(owner, admitted, 2).await?;
                assert_eq!(kill_progress(owner, admitted, h).await?, (2, 3));
                Ok(())
            })
        },
    )
}

async fn buy_and_equip(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult<([u8; 16], wire::full::Reply)> {
    seed_purchase_gold(owner, h).await?;
    let (status, bytes) = command(owner, admitted, &request(17, 0)?).await?;
    assert_eq!(status, CommandStatus::Accepted);
    let reply = wire::full::decode_reply(&bytes).map_err(debug)?;
    assert_eq!(reply.refusal, 0);
    let item = purchase_proof(h).await?;
    let actor = admitted.runtime_actor.ok_or("attacker")?;
    // The combat fixture stays in Thalom's open hunting cells. Prepare the
    // carried item through the fenced depot-search withdrawal writer.
    {
        use crate::durability::item_loop_move::DepotSearchRetrieval;
        use crate::foundation::{CommandId, CommandRef};
        use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
        let permit = owner
            .optional_spell_lane_permit()
            .await
            .ok_or("withdrawal lane")?;
        let native = owner
            .active_generation
            .ok_or("active generation")?
            .native_gameplay()
            .ok_or("native gameplay")?;
        let withdrawal = owner
            .root
            .commit_depot_search_retrieval(
                &permit,
                owner.character,
                owner.holder,
                admitted.item_fence.ok_or("withdrawal fence")?,
                CommandRef::new(admitted.game_session_id, CommandId::new(900_001)?),
                &NativeItemWeights(native).for_admission(owner),
                51_978,
                false,
            )
            .await?;
        assert_eq!(withdrawal, Ok(DepotSearchRetrieval::Retrieved(1)));
    }
    assert_eq!(
        owner
            .move_equipment(
                actor,
                item_command(admitted, 900_002),
                EquipmentMove::Equip {
                    item: ItemKey::Instance(item),
                    to: EquipmentSlot::Ammo
                },
            )
            .await,
        EquipmentMoveResult::Committed,
    );
    assert_eq!(
        upgrade(owner, admitted, 0).await?.refusal,
        0,
        "initial damage upgrade"
    );
    Ok((item, reply))
}

fn item_command(admitted: &AdmittedSession, command_id: u64) -> UseCommand {
    UseCommand {
        game_session_id: admitted.game_session_id,
        command_id,
        item_fence: admitted.item_fence,
    }
}

async fn seed_active_bounty(h: &Harness, elite: bool) -> TestResult {
    use oteryn_gameplay_quests::quest::task_board::full::{
        BountyStatus, BountyTask, TaskBoardData,
    };
    let body: serde_json::Value = sqlx::query_scalar("SELECT body FROM game_character_task_boards")
        .fetch_one(&h.pool)
        .await?;
    let mut board: TaskBoardData = serde_json::from_value(body)?;
    board.bounty.state = BountyStatus::Active;
    board.bounty.active = Some(BountyTask {
        content_generation: None,
        rarity_bonus_raised_grade: None,
        race: RAT.to_owned(),
        current: 0,
        required: 25,
        elite,
        dust: 0,
        experience: 1850,
        points: 25,
        grade: 0,
        difficulty: 0,
        slot: 0,
    });
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_character_task_boards SET body=$1")
        .bind(serde_json::to_value(board)?)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

#[test]
fn f_p05_elite_scales_talisman_damage_before_calculating_life_leech() -> TestResult {
    scenario(
        "f_p05_elite_scales_talisman_damage_before_calculating_life_leech",
        |owner, admitted, h| {
            Box::pin(async move {
                seed_ranks(h, 10_000, [14, 55, 0, 0]).await?;
                buy_and_equip(owner, admitted, h).await?;
                seed_active_bounty(h, true).await?;
                let (first_damage, first_leech) = elite_spell_hit(owner, admitted, 1).await?;
                assert_eq!((first_damage, first_leech), (104, 24));

                let damage = upgrade(owner, admitted, 0).await?;
                assert_eq!(
                    (
                        damage.refusal,
                        damage.bounty_points,
                        damage.talisman[0].bonus
                    ),
                    (0, 9642, 1025)
                );
                let leech = upgrade(owner, admitted, 1).await?;
                assert_eq!(
                    (leech.refusal, leech.bounty_points, leech.talisman[1].bonus),
                    (0, 8977, 2010)
                );
                assert_eq!(ledger(h).await?, (8977, [16, 56, 0, 0]));
                let (second_damage, second_leech) = elite_spell_hit(owner, admitted, 2).await?;
                assert_eq!((second_damage, second_leech), (105, 25));
                Ok(())
            })
        },
    )
}

async fn elite_spell_hit(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    source: u16,
) -> TestResult<(i64, u32)> {
    use crate::foundation::runtime_actor_spell_types::{OwnerCombatEffect, SpellOccurrenceBinding};
    use crate::foundation::{CommandId, CommandRef, MovementLocalPosition};
    use crate::gameplay_transport::actor_spell::{
        commit_owner_batch, stage_player_batch, tests::wound,
    };
    use crate::gameplay_transport::item_spell_augments::leech_projection;
    use crate::gameplay_transport::task_board::bounty_talisman::{
        apply_spell_bonuses_with_leech, hit_bonuses,
    };
    use crate::spell::combat_batch::{OwnerCombatBatch, OwnerCombatChange};
    use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};

    let caster = admitted.runtime_actor.ok_or("caster")?;
    let session = admitted.game_session_id;
    let lease = admitted.item_fence.ok_or("caster lease")?;
    let _permit = owner
        .optional_spell_lane_permit()
        .await
        .ok_or("spell lane")?;
    let snapshot = owner
        .bounty_talisman_for_session(session)
        .await
        .map_err(debug)?;
    assert!(snapshot.elite(RAT));
    let mut runtime = owner.runtime.lock().await;
    let pin = runtime.content_pin().clone();
    let root = GameplayDecisionRoot::from_bytes(pin.server_artifact_digest());
    let target = runtime
        .realize_native_qualification_spawn_for_source(
            source,
            pin,
            RAT,
            MovementLocalPosition {
                x: i32::from(source),
                y: 10,
                floor: -7,
            },
        )
        .map_err(debug)?
        .actor;
    runtime
        .set_test_creature_health(target, 1000)
        .map_err(debug)?;
    let mut states = owner.states.spell_states.lock().await;
    wound(&mut states, caster, session, 10);
    let occurrence = (0..10_000_u64)
        .find_map(|index| {
            let mut bytes = [0; 16];
            bytes[..8].copy_from_slice(&index.to_be_bytes());
            let occurrence = DecisionOccurrenceId::from_bytes(bytes);
            hit_bonuses(&snapshot, RAT, &root, occurrence, 0)
                .is_some_and(|[damage, life]| damage != 0 && life != 0)
                .then_some(occurrence)
        })
        .ok_or("a hit triggering both talisman effects")?;

    let now = owner.owner_now();
    let mut batch = OwnerCombatBatch {
        caster,
        attacker: crate::foundation::CharacterId::decode(lease.character_id.as_bytes())
            .map_err(debug)?,
        current_lease_generation: lease.character_lease_generation,
        command: CommandRef::new(session, CommandId::new(u64::from(source))?),
        occurrence: SpellOccurrenceBinding {
            id: format!("p05-elite:{source}"),
            revisions: ["rules:1", "content:1", "world:1", "formula:1", "sim:1"].map(str::to_owned),
        },
        binding: source.to_be_bytes().to_vec(),
        anchor: None,
        now_us: Some(now),
        now_ms: now.get() / 1000,
        effects: vec![
            OwnerCombatEffect {
                target,
                sub_ordinal: 0,
                change: OwnerCombatChange::Damage {
                    target_atom: RAT.into(),
                    magnitude: 127,
                },
            },
            OwnerCombatEffect {
                target: caster,
                sub_ordinal: 1,
                change: OwnerCombatChange::Heal {
                    target_atom: crate::spell::combat_execution::actor_atom(caster),
                    magnitude: 0,
                },
            },
        ],
        deferred: None,
    };
    let charms =
        crate::content::charm_source::CanonicalCharmCatalogue::embedded().map_err(debug)?;
    let mut inputs = leech_projection::capture(
        &runtime,
        &states,
        &charms,
        &batch,
        (300, 0),
        None,
        &root,
        occurrence,
    )
    .map_err(debug)?;
    // Crystal 201189f8 src/creatures/combat/combat.cpp:918-923 applies
    // Talisman damage before committing damage. Canary 47dfd51f
    // data/modules/scripts/taskboard/rules.lua:1215-1238 supplies the procs.
    // https://www.tibia.com/news/?subtopic=newsarchive&id=9085 sets the
    // 25% Elite penalty. Leech uses that scaled damage with the combined
    // skill and rounds up.
    let leech = apply_spell_bonuses_with_leech(
        &runtime,
        &mut batch,
        &snapshot,
        &root,
        occurrence,
        &mut inputs,
        (&states, None),
    )
    .ok_or("combat modifiers")?;
    let physical = runtime.stage_spell_batch(&batch).map_err(debug)?;
    let mut player = stage_player_batch(&runtime, &states, &batch, None).map_err(debug)?;
    player
        .stage_item_spell_leech(&runtime, &physical, &inputs, &leech)
        .map_err(debug)?;
    let receipt =
        commit_owner_batch(&mut runtime, &mut states, physical, Some(player)).map_err(debug)?;
    assert!(receipt.applied);
    let hit = receipt.effects[0]
        .health
        .as_ref()
        .ok_or("rat hit receipt")?;
    let health = states
        .get(&runtime, caster, session)
        .ok_or("caster vitals")?
        .health;
    Ok((hit.health_before - hit.health_after, health - 10))
}

const RAT: &str = "oteryn:creature.rat";

async fn live_bounty_bonuses(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult<[i64; 4]> {
    let _permit = owner
        .optional_spell_lane_permit()
        .await
        .ok_or("spell lane")?;
    Ok(owner
        .bounty_talisman_for_session(admitted.game_session_id)
        .await
        .map_err(debug)?
        .bonuses(RAT))
}

async fn kill_rat(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    source: u16,
) -> TestResult {
    use crate::foundation::MovementLocalPosition;
    use crate::gameplay_transport::kill_reward::DrainOutcome;
    use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
    use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
    use oteryn_simulation_determinism::SemanticTimeMicros;

    let room = owner.rooms().gate_auto_attack().ok_or("combat room")?;
    let actor = admitted.runtime_actor.ok_or("attacker")?;
    let session = admitted.game_session_id;
    assert!(
        owner.progression_binding(session).is_some(),
        "kill progression owner"
    );
    // As in the existing Task Board kill scenario, a trained fist makes the
    // minimum real swing lethal after the rat's defence and armor.
    let mut skills = [(10, 0); 7];
    skills[0] = (1_000, 0);
    let build = crate::durability::character_build::DurableBuildState::new(
        "monk",
        (
            crate::gameplay_transport::actor_spell::tests::FACTS
                .magic_level
                .try_into()?,
            0,
        ),
        skills,
    )
    .map_err(debug)?;
    let now = owner.owner_now();
    {
        let mut runtime = owner.runtime.lock().await;
        assert!(
            owner
                .states
                .spell_states
                .lock()
                .await
                .load_owned_build(&runtime, actor, session, &build,)
        );
        let pin = runtime.content_pin().clone();
        runtime
            .realize_native_qualification_spawn_for_source(
                source,
                pin,
                RAT,
                MovementLocalPosition {
                    x: 1,
                    y: 11,
                    floor: -7,
                },
            )
            .map_err(debug)?;
        let rat = runtime
            .visible_entities()
            .creatures
            .into_iter()
            .find(|creature| {
                runtime
                    .companion_snapshot(creature.actor)
                    .is_ok_and(|snapshot| snapshot.state.policy.definition_key == RAT)
            })
            .ok_or("visible rat")?;
        assert_eq!(
            owner.states.attack.lock().await.set_target(
                &runtime,
                Some(room),
                actor,
                session,
                now,
                Some(EntityRef {
                    identity: rat.actor.placement_identity(),
                    generation: rat.generation
                }),
                u64::from(source),
            ),
            AttackIntentDisposition::Ok
        );
    }
    for slot in 0..64 {
        owner.refresh_attack_weapon(actor, session).await;
        owner
            .drain_auto_attacks_at(SemanticTimeMicros::from_micros(
                now.get() + 3_000_000 * slot,
            ))
            .await;
        if owner
            .states
            .attack
            .lock()
            .await
            .kills()
            .has_session(session)
        {
            for _ in 0..8 {
                if owner.drain_kill_rewards(session).await == DrainOutcome::Drained {
                    return Ok(());
                }
            }
            return Err("queued rat kill did not settle".into());
        }
    }
    Err("eligible rat survived the attack sequence".into())
}

async fn kill_progress(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult<(u32, i64)> {
    let (status, reply) = command(owner, admitted, &request(4, 0)?).await?;
    assert_eq!(status, CommandStatus::Accepted);
    let board = wire::full::decode_reply(&reply).map_err(debug)?;
    assert_eq!(board.refusal, 0);
    let persisted: serde_json::Value = sqlx::query_scalar(
        "SELECT body FROM game_character_task_boards WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?;
    let persisted: task_board::full::TaskBoardData = serde_json::from_value(persisted)?;
    assert_eq!(
        persisted
            .bounty
            .active
            .ok_or("durable active bounty")?
            .current,
        board.bounty.current
    );
    let kill_count = sqlx::query_scalar(
        "SELECT kill_count FROM game_character_bestiary_progress WHERE character_id=encode($1,'hex')::uuid AND race_key=$2",
    ).bind(id(41).as_slice()).bind(RAT).fetch_one(&h.pool).await?;
    Ok((board.bounty.current, kill_count))
}

async fn seed_purchase_gold(owner: &ComposedFreshAdmission<'_, '_, '_>, h: &Harness) -> TestResult {
    super::item_look_fixtures::seed_main_backpack(h, &[("oteryn:item.tibia.i3035", 50)]).await?;
    let native = owner
        .active_generation
        .ok_or("active generation")?
        .native_gameplay()
        .ok_or("native gameplay")?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for source in [2854, 3035] {
        let policy = native
            .item_policy_for_source_id(source)
            .ok_or("item policy")?;
        let definition = &policy.record().production_definition;
        sqlx::query("UPDATE game_item_instances SET definition_revision_ref=$2 WHERE definition_production_key=$1")
            .bind(&definition.production_key).bind(&definition.revision_ref).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn purchase_proof(h: &Harness) -> TestResult<[u8; 16]> {
    let grants: Vec<(Vec<u8>, i64)> = sqlx::query_as(
        "SELECT uuid_send(g.item_instance_id),i.quantity FROM game_task_board_item_grants g JOIN game_item_character_inbox_locations l USING(item_instance_id) JOIN game_item_instances i USING(item_instance_id) WHERE g.source_item_id=51978",
    ).fetch_all(&h.pool).await?;
    assert_eq!(grants.len(), 1, "one live Inbox grant");
    assert_eq!(grants[0].1, 1);
    let fees: Vec<i64> =
        sqlx::query_scalar("SELECT fee_gold_units FROM game_task_board_fee_proofs")
            .fetch_all(&h.pool)
            .await?;
    assert_eq!(fees, [5000]);
    let remaining: i64 = sqlx::query_scalar(
        "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(71).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(remaining, 0);
    grants[0].0.as_slice().try_into().map_err(Into::into)
}

async fn assert_refusal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    points: i64,
    rank: u16,
    refusal: u8,
    next_cost: u16,
) -> TestResult {
    seed_ranks(h, points, [i64::from(rank), 1, 2, 3]).await?;
    let before = snapshot(h).await?;
    let reply = upgrade(owner, admitted, 0).await?;
    assert_eq!(reply.refusal, refusal);
    assert_eq!(reply.bounty_points, u64::try_from(points)?);
    assert_eq!(reply.talisman.map(|value| value.level), [rank, 1, 2, 3]);
    assert_eq!(reply.talisman[0].next_cost, next_cost);
    assert_eq!(snapshot(h).await?, before);
    Ok(())
}

async fn command(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    payload: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let next = admitted.continuity.next_command_id;
    exchange(
        owner,
        admitted,
        next,
        wire::COMMAND_TYPE_TASK_BOARD,
        payload,
    )
    .await
}

async fn upgrade(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    path: u16,
) -> TestResult<wire::full::Reply> {
    let request = request(18, path)?;
    let (status, reply) = command(owner, admitted, &request).await?;
    assert_eq!(status, CommandStatus::Accepted);
    wire::full::decode_reply(&reply).map_err(debug)
}

fn request(action: u8, selection: u16) -> TestResult<Vec<u8>> {
    wire::full::encode_request(&wire::full::Request {
        action,
        selection,
        race: String::new(),
    })
    .map_err(debug)
}

async fn seed_ranks(h: &Harness, points: i64, ranks: [i64; 4]) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for (key, value) in [(task_board::BOUNTY_POINTS, points)]
        .into_iter()
        .chain(task_board::TALISMAN_PATHS.into_iter().zip(ranks))
    {
        sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision) SELECT character_id,$2,$3,$4,character_revision FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid ON CONFLICT(character_id,track_key) DO UPDATE SET value=EXCLUDED.value")
            .bind(id(41).as_slice()).bind(key).bind(task_board::QUEST).bind(value).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn ledger(h: &Harness) -> TestResult<(i64, [i64; 4])> {
    let values: Vec<i64> = sqlx::query_scalar(
        "SELECT t.value FROM unnest($2::text[]) WITH ORDINALITY k(key,ordinal) JOIN game_character_quest_tracks t ON t.track_key=k.key WHERE t.character_id=encode($1,'hex')::uuid ORDER BY k.ordinal",
    )
    .bind(id(41).as_slice())
    .bind([task_board::BOUNTY_POINTS, task_board::TALISMAN_DAMAGE, task_board::TALISMAN_LIFE_LEECH, task_board::TALISMAN_LOOT, task_board::TALISMAN_BESTIARY].as_slice())
    .fetch_all(&h.pool)
    .await?;
    let [points, damage, leech, loot, bestiary] =
        <[i64; 5]>::try_from(values).map_err(|_| "incomplete durable talisman ledger")?;
    Ok((points, [damage, leech, loot, bestiary]))
}

async fn item_state(h: &Harness) -> TestResult<(serde_json::Value, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT COALESCE(jsonb_agg(to_jsonb(i) ORDER BY item_instance_id),'[]'::jsonb) FROM game_item_instances i), (SELECT count(*) FROM game_task_board_item_grants), (SELECT count(*) FROM game_task_board_fee_proofs)",
    )
    .fetch_one(&h.pool)
    .await?)
}

async fn snapshot(h: &Harness) -> TestResult<impl PartialEq + std::fmt::Debug + use<>> {
    Ok((ledger(h).await?, item_state(h).await?))
}

// Box the exercise so compilation emits the large shared connection/bootstrap
// future once for the file instead of once for each PostgreSQL case.
type Exercise = for<'borrow, 'runtime, 'fence, 'seal> fn(
    &'borrow ComposedFreshAdmission<'runtime, 'fence, 'seal>,
    &'borrow mut AdmittedSession,
    &'borrow Harness,
) -> Pin<
    Box<dyn Future<Output = TestResult> + 'borrow>,
>;

fn scenario(name: &'static str, exercise: Exercise) -> TestResult {
    scenario_with_recovery(name, false, exercise)
}

fn scenario_with_recovery(
    name: &'static str,
    with_recovery: bool,
    exercise: Exercise,
) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "f_p05_upgrade", false, false).await?;
        prepare_current_session(&h).await?;
        let recovery = if with_recovery {
            Some(super::house_transfer_fixtures::RecoverySource::start(&h).await?)
        } else {
            None
        };
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = super::fixture::fence(1)?.runtime_scope.world_id();
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_source(
                world,
                "content-1",
                Some(include_bytes!(
                    "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
                )),
            )?;
        let generation = controller.active().ok_or("active generation")?;
        let room = pin.qualified_room().clone();
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            room.map_revision_digest(),
            (2, 11, -7),
        );
        super::boss_activity_fixtures::issue_content_and_reset(&h, &channel_pin).await?;
        // The combat parity case keeps two targets alive across the rank change.
        let deps = Dependencies::with_content_and_capacity(
            channel_pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
            6,
        )?;
        let mut owner = deps.owner(&h, &authority);
        owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&deps.room));
        owner.active_generation = Some(generation);
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
        let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
            .map_err(debug)?;
        owner.quest_catalogue = Some(std::sync::Arc::new(
            task_board::extend(lowered.catalogue()).map_err(debug)?,
        ));
        let mut admitted = deps.admitted;
        let current = FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(admitted.game_session_id)
            .await?
            .0;
        let item = item_fence_of(current).ok_or("admitted item fence")?;
        {
            let mut runtime = owner.runtime.lock().await;
            runtime
                .bind_attacker_lease(
                    deps.actor,
                    admitted.game_session_id,
                    crate::foundation::CharacterLease::new(
                        crate::foundation::CharacterId::decode(item.character_id.as_bytes())
                            .map_err(debug)?,
                        item.character_lease_generation,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
            use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
            generation
                .native_gameplay()
                .ok_or("native gameplay")?
                .install_companion_policies(&mut runtime)
                .map_err(debug)?;
            runtime
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
        }
        admitted.item_fence = Some(item);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[
                1,
                wire::CAPABILITY_TASK_BOARD_V1,
                wire::full::CAPABILITY_WEEKLY_RESULTS_V1,
            ],
        )
        .ok_or("Task Board capability selection")?;
        deps.initialize(&owner).await;
        owner.admit_progression_session(&mut admitted).await;
        assert_eq!(admitted.first_entry, FirstEntryOutcome::Positioned);
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&h.pool).await?;
        owner
            .refresh_quest_session(admitted.game_session_id, true)
            .await;
        // Establish a real quest revision before seeding retained rank tracks.
        // Quest track rows require a committed revision above the creation root.
        for elite in [true, false] {
            let id = admitted.continuity.next_command_id;
            let (status, bytes) = exchange(
                &owner,
                &mut admitted,
                id,
                wire::full::COMMAND_ELITE_BOUNTY,
                &request(19, u16::from(elite))?,
            )
            .await?;
            assert_eq!(status, CommandStatus::Accepted);
            let reply = wire::full::decode_reply(&bytes).map_err(debug)?;
            assert_eq!((reply.refusal, reply.bounty.elite), (0, elite));
        }
        exercise(&owner, &mut admitted, &h).await?;
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        println!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}
