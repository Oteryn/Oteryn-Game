use super::atelier_fixtures::fixture as atelier;
use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_pin};
use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session_request};
use super::parameter_spell_fixtures::exchange;
use super::party_buffs_fixtures::initialize_build;
use super::{Dependencies, TestResult, tutorial_vitals_fixture};
use crate::durability::character_progression::{
    ExperienceAwardRequest, ExperienceRewardOccurrence,
};
use crate::durability::character_wheel::{
    WheelChangeFacts, WheelChangeRequest, WheelCommitOutcome, WheelDomain, WheelOccurrence,
    WheelSlots,
};
use crate::durability::npc_purchase::PurchaseOutcome;
use crate::foundation::{AuthenticatedTransportRefV1, CharacterLease};
use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
use crate::gameplay_transport::connection::{
    ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority, ResumeAttempt,
};
use crate::gameplay_transport::spell_premium_coordinator::purchase_fixture;
use oteryn_gameplay_progression::wheel_gem_data::WheelGemData;
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::battle_instinct_status::{
    BattleInstinctStatus, CAPABILITY_BATTLE_INSTINCT_STATUS_V1,
    COMMAND_TYPE_BATTLE_INSTINCT_STATUS_QUERY,
};
use oteryn_protocol_oteryn::skill_display::{
    CAPABILITY_SKILL_DISPLAY_V1, COMMAND_TYPE_SKILL_DISPLAY_QUERY, SkillDisplay,
};
use oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES;
use oteryn_simulation_determinism::ExactI64;
use std::{sync::Arc, time::Duration};

#[test]
fn framed_battle_instinct_survives_resume_and_expires_at_premium_loss() -> TestResult {
    run_case(
        "framed_battle_instinct_survives_resume_and_expires_at_premium_loss",
        false,
    )
}

#[test]
fn battle_instinct_skill_display_increases_club_sword_axe_and_shielding_only() -> TestResult {
    run_case(
        "battle_instinct_skill_display_increases_club_sword_axe_and_shielding_only",
        true,
    )
}

fn run_case(name: &'static str, compare_skills: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async move |admin| Box::pin(exercise(admin, name, compare_skills)).await)
                .map_err(|err| err.to_string())
        })?
        .join()
        .map_err(|_| "Battle Instinct worker panicked")??;
    Ok(())
}

async fn exercise(admin: String, name: &str, compare_skills: bool) -> TestResult {
    let h =
        Harness::create_with_admission_seed(admin, "f_c11_battle_instinct", false, false).await?;
    let recovery = RecoverySource::start(&h).await?;
    let admission = prepare_owned_session_request(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (generation, pin) = production_generation_with_pin(world, "content-1")?;
    let active = generation.active().ok_or("active native generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    tutorial_vitals_fixture::publish_native_activation(&h, &pin).await?;
    let room = pin.qualified_room().clone();
    let deps = Dependencies::with_content_and_capacity(
        pin.into_channel_pin(),
        room,
        native.spell_book().clone(),
        24,
    )?;
    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = Some(active);
    owner.evidence = &recovery.evidence;
    let (premium, expire) = purchase_fixture::expiring_travel(id(40), &h.root).await?;
    owner.premium_coordinator = Some(&premium);
    let mut admitted = deps.admitted;
    let session = admitted.game_session_id;
    let actor = deps.actor;
    owner.admit_progression_session(&mut admitted).await;
    let (_, build) = initialize_build(&owner, session, "knight", 90).await?;
    let binding = owner
        .progression_binding(session)
        .ok_or("progression binding")?;
    let initial = current_fence(&owner, session).await?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &initial.item_fence(),
            active.identity().server_artifact_digest(),
            admission.operation(),
        )
        .await
        .map_err(debug)?;
    owner
        .revision_sequencer
        .acquire(initial.character_id)
        .await
        .commit_experience(
            &h.root,
            &authority,
            &h.node,
            initial,
            ExperienceAwardRequest {
                occurrence: ExperienceRewardOccurrence::from_bytes(id(191)).map_err(debug)?,
                amount: ExactI64::new(40_000_000_000),
                context: binding.context.clone(),
                policy_revision: binding.policy_revision.clone(),
                reward_revision: binding.reward_revision.clone(),
                policy: binding.policy.clone(),
            },
            None,
        )
        .await
        .map_err(debug)?;
    let fence = current_fence(&owner, session).await?;
    let purchase = atelier::prepare(&h).await?;
    assert!(matches!(
        owner
            .revision_sequencer
            .acquire(fence.character_id)
            .await
            .commit_npc_purchase(&h.root, &authority, &h.node, fence, purchase, &premium)
            .await
            .map_err(debug)?,
        PurchaseOutcome::Committed(_)
    ));
    let data = WheelGemData::embedded().map_err(debug)?;
    let rules = Arc::new(data.wheel_ruleset()?);
    let mut points = [0; 36];
    for (point, slot) in points.iter_mut().zip(rules.slots()) {
        if slot.domain == WheelDomain::Green {
            *point = slot.capacity;
        }
    }
    let fence = current_fence(&owner, session).await?;
    assert!(matches!(
        owner
            .revision_sequencer
            .acquire(fence.character_id)
            .await
            .commit_wheel(
                &h.root,
                &authority,
                &h.node,
                fence,
                WheelChangeRequest {
                    occurrence: WheelOccurrence::from_bytes(id(192)).map_err(debug)?,
                    expected_wheel_revision: 0,
                    slots: WheelSlots::new(points).map_err(debug)?,
                    vessels: None,
                },
                Arc::clone(&rules),
                WheelChangeFacts { at_temple: true },
                &premium
            )
            .await
            .map_err(debug)?,
        WheelCommitOutcome::Committed(_)
    ));
    owner.wheel_ruleset = Some(rules);
    owner.admit_wheel_session(session).await;
    let fence = current_fence(&owner, session).await?;
    let crate::gameplay_transport::CastFactsLoad::Ready { facts, .. } =
        crate::gameplay_transport::load_character_cast_facts(
            &h.root,
            &authority,
            fence.character_id,
        )
        .await
    else {
        return Err("Knight cast facts".into());
    };
    let position = {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(
                    crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                        .map_err(debug)?,
                    fence.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        runtime
            .install_companion_policies(native.policies().clone())
            .map_err(debug)?;
        let mut states = owner.states.spell_states.lock().await;
        assert!(
            states
                .initialize(&runtime, actor, session, facts, (0, 0), owner.owner_now())
                .is_some()
        );
        assert!(states.load_owned_build(&runtime, actor, session, &build));
        // Leave the entry edge so the fixture has all eight adjacent squares.
        let placed = runtime.read_actor_position(actor).map_err(debug)?;
        let mut one_east = placed.position();
        one_east.x += 1;
        let moved = runtime
            .borrow_movement_position()
            .commit_cardinal(placed, one_east)
            .map_err(debug)?;
        let mut one_south = moved.position();
        one_south.y += 1;
        runtime
            .borrow_movement_position()
            .commit_cardinal(moved, one_south)
            .map_err(debug)?
            .position()
    };
    admitted.item_fence = Some(fence.item_fence());
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let supported: &[u32] = if compare_skills {
        &[
            CAPABILITY_BATTLE_INSTINCT_STATUS_V1,
            CAPABILITY_SKILL_DISPLAY_V1,
        ]
    } else {
        &[
            CAPABILITY_WORLD_SPATIAL_ENTITIES,
            CAPABILITY_BATTLE_INSTINCT_STATUS_V1,
        ]
    };
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        &[
            OfferedCapability {
                id: CAPABILITY_WORLD_SPATIAL_ENTITIES,
                requires: &[],
            },
            OfferedCapability {
                id: CAPABILITY_BATTLE_INSTINCT_STATUS_V1,
                requires: &[],
            },
            OfferedCapability {
                id: CAPABILITY_SKILL_DISPLAY_V1,
                requires: &[],
            },
        ],
        supported,
    )
    .ok_or("Battle Instinct negotiation")?;
    let neighbors = (-1..=1)
        .flat_map(|dx| (-1..=1).map(move |dy| (dx, dy)))
        .filter(|offset| *offset != (0, 0))
        .collect::<Vec<_>>();
    let mut creatures = Vec::new();
    // https://www.tibiawiki.com.br/wiki/Roda_do_Destino describes Knight Battle
    // Instinct: +1 melee and +6 shielding at five adjacent foes, up to eight.
    let rounds = [
        (
            4,
            BattleInstinctStatus {
                active: true,
                melee: 0,
                shielding: 0,
            },
        ),
        (
            5,
            BattleInstinctStatus {
                active: true,
                melee: 1,
                shielding: 6,
            },
        ),
        (
            8,
            BattleInstinctStatus {
                active: true,
                melee: 4,
                shielding: 24,
            },
        ),
        (
            8,
            BattleInstinctStatus {
                active: true,
                melee: 4,
                shielding: 24,
            },
        ),
        (
            4,
            BattleInstinctStatus {
                active: true,
                melee: 0,
                shielding: 0,
            },
        ),
        (
            8,
            BattleInstinctStatus {
                active: true,
                melee: 4,
                shielding: 24,
            },
        ),
        (8, BattleInstinctStatus::default()),
    ];
    let mut baseline: Option<(
        oteryn_protocol_oteryn::skill_progress::SkillProgressSnapshot,
        [u32; 8],
    )> = None;
    for (round, (count, expected)) in rounds.into_iter().enumerate() {
        if round == 3 {
            let predecessor = admitted;
            assert_eq!(
                owner.lose_control(predecessor, Duration::ZERO, None).await,
                ControlLossResult::Recorded
            );
            let recovery_token = RecoverySource::token(2)?;
            admitted = owner
                .resume(ResumeAttempt {
                    game_session_id: session,
                    recovery_material: recovery_token.as_bytes(),
                    transport: AuthenticatedTransportRefV1::decode(&[2; 16]).map_err(debug)?,
                    last_applied_server_sequence: predecessor.continuity.server_sequence,
                    supported_capabilities: &[
                        CAPABILITY_WORLD_SPATIAL_ENTITIES,
                        CAPABILITY_BATTLE_INSTINCT_STATUS_V1,
                    ],
                })
                .await
                .map_err(debug)?;
            assert_eq!(admitted.runtime_actor, Some(actor));
            assert_eq!(admitted.continuity.connection_generation, 2);
            assert!(
                owner
                    .battle_instinct_status_query(predecessor, 1000)
                    .await
                    .is_none()
            );
        }
        {
            let mut runtime = deps.runtime.lock().await;
            for removed in creatures.drain(count.min(creatures.len())..) {
                runtime.remove_test_actor(removed).map_err(debug)?;
            }
            for &(dx, dy) in &neighbors[creatures.len()..count] {
                let mut at = position;
                at.x += dx;
                at.y += dy;
                let creature = runtime
                    .admit_pinned_monster_lab_creature(at, "oteryn:creature.rat", 20)
                    .map_err(debug)?;
                runtime
                    .install_creature_policy(creature, "oteryn:creature.rat")
                    .map_err(debug)?;
                creatures.push(creature);
            }
        }
        if !expected.active {
            expire();
        }
        let mut commands = vec![(COMMAND_TYPE_BATTLE_INSTINCT_STATUS_QUERY, vec![])];
        if compare_skills {
            commands.push((COMMAND_TYPE_SKILL_DISPLAY_QUERY, vec![]));
        }
        let (results, _) = exchange(&owner, &mut admitted, &commands, false, false).await?;
        let Some((status, payload)) = results.first() else {
            return Err("Battle Instinct reply".into());
        };
        assert_eq!(*status, CommandStatus::Accepted);
        assert_eq!(
            BattleInstinctStatus::decode(payload),
            Some(expected),
            "{count} adjacent creatures"
        );
        if compare_skills {
            let [_, (status, payload)] = results.as_slice() else {
                return Err("one Skill Display reply".into());
            };
            assert_eq!(*status, CommandStatus::Accepted);
            let observed = SkillDisplay::decode(payload).ok_or("Skill Display payload")?;
            let live = observed.current_levels.ok_or("live skill levels")?;
            if let Some((trained, original)) = baseline {
                assert_eq!(observed.trained, trained);
                // Crystal 201189f8 src/creatures/players/player.cpp:7424–7433:
                // Battle Instinct applies to club/sword/axe and shielding. Fist
                // only receives its independent Wheel dedication bonus.
                let boost = [0, 0, 1, 1, 1, 0, 6, 0];
                assert_eq!(live, std::array::from_fn(|i| original[i] + boost[i]));
                break;
            }
            baseline = Some((observed.trained, live));
        }
    }
    drop(owner);
    drop(authority);
    drop(seal);
    drop(recovery);
    h.cleanup().await?;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}
