//! C18b cursor cast acceptance, spatial refusals, targeting priority and reconnect.
use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_source};
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::{ContentActivationController, NativeEntryContentPin};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::durability::character_progression::{
    ExperienceAwardRequest, ExperienceRewardOccurrence,
};
use crate::foundation::{ChannelContentPin, CharacterLease, WorldId};
use crate::gameplay_transport::actor_spell::TrainingSave;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    ConnectionEnd, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
    ResumeAttempt, serve_admitted,
};
use crate::gameplay_transport::item_fence_of;
use crate::gameplay_transport::spell_character_facts::{CastFactsLoad, load_character_cast_facts};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};

use super::e2e_eqp_wire::{assert_no_result, read_result, send_command};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::parameter_spell_fixtures::exchange;
use super::source_boss_handoff_fixtures::with_step_peer;
use crate::foundation::AuthenticatedTransportRefV1;
use actor_spell::SpellCastDisposition;
use oteryn_protocol_oteryn::{
    CommandStatus, actor_spell, attack, world_spatial_entities::EntityRef,
};
use std::sync::OnceLock;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

// Crystal 201189f8 data/scripts/spells/attack/scorch.lua:56-63.
const SCORCH_MANA: i64 = 8;
const RAT_HEALTH: u64 = 10_000;
const CAPABILITIES: &[u32] = &[6, 7];

// All cases qualify the same immutable world. Each still creates its own runtime and database.
type QualifiedWorld = (ContentActivationController, NativeEntryContentPin);
static WORLD: OnceLock<Result<QualifiedWorld, String>> = OnceLock::new();

#[derive(Clone, Copy)]
enum Case {
    OffFloor,
    Diagonal,
    OutsideView,
    Duplicate,
    Resume,
    Area,
    Wall,
    Range,
    Empty,
    Held,
}

#[test]
fn off_floor_cursor_refuses_without_spending_or_harming() -> TestResult {
    run_case(
        "off_floor_cursor_refuses_without_spending_or_harming",
        Case::OffFloor,
    )
}

#[test]
fn diagonal_cursor_wave_hits_east_and_reloads_mana_training() -> TestResult {
    run_case(
        "diagonal_cursor_wave_hits_east_and_reloads_mana_training",
        Case::Diagonal,
    )
}

#[test]
fn cursor_beyond_view_keeps_facing_and_hits_south() -> TestResult {
    run_case(
        "cursor_beyond_view_keeps_facing_and_hits_south",
        Case::OutsideView,
    )
}

#[test]
fn duplicate_cursor_command_keeps_the_first_impact_and_spends_once() -> TestResult {
    run_case(
        "duplicate_cursor_command_keeps_the_first_impact_and_spends_once",
        Case::Duplicate,
    )
}

#[test]
fn resumed_cursor_cast_replays_the_lost_result_and_fences_the_old_generation() -> TestResult {
    run_case(
        "resumed_cursor_cast_replays_the_lost_result_and_fences_the_old_generation",
        Case::Resume,
    )
}

#[test]
fn area_cursor_hits_the_center_and_edge_but_misses_the_corner() -> TestResult {
    run_case(
        "area_cursor_hits_the_center_and_edge_but_misses_the_corner",
        Case::Area,
    )
}

#[test]
fn area_cursor_behind_a_wall_refuses_without_spending_or_harming() -> TestResult {
    run_case(
        "area_cursor_behind_a_wall_refuses_without_spending_or_harming",
        Case::Wall,
    )
}

#[test]
fn area_cursor_one_tile_outside_range_refuses_without_spending_or_harming() -> TestResult {
    run_case(
        "area_cursor_one_tile_outside_range_refuses_without_spending_or_harming",
        Case::Range,
    )
}

#[test]
fn barrage_cursor_on_an_empty_tile_requires_a_held_target() -> TestResult {
    run_case(
        "barrage_cursor_on_an_empty_tile_requires_a_held_target",
        Case::Empty,
    )
}

#[test]
fn barrage_prefers_the_held_target_over_the_diagonal_cursor_tile() -> TestResult {
    run_case(
        "barrage_prefers_the_held_target_over_the_diagonal_cursor_tile",
        Case::Held,
    )
}

fn run_case(name: &'static str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async move |admin| scenario(admin, case).await).map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "C18b case panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn scenario(admin: String, case: Case) -> TestResult {
    use SpellCastDisposition::{Cast, Rejected, TargetIllegal, TargetRequired};
    let (tag, dx, dy, disposition) = match case {
        Case::OffFloor => ("f_c18b_floor", 2, 2, TargetIllegal),
        // Tibia Winter Update 2026 test-server forum thread 567 (Xolurr / Elefor):
        // east and west take priority when the cursor is on a diagonal.
        Case::Diagonal => ("f_c18b_diagonal", 2, 2, Cast),
        Case::OutsideView => ("f_c18b_facing", 10, 0, Cast),
        Case::Duplicate => ("f_c18b_duplicate", 2, 2, Cast),
        Case::Resume => ("f_c18b_resume", 2, 2, Cast),
        Case::Area => ("f_c18b_area", 1, 1, Cast),
        // The pinned Thalom ray from (2, 11) to (8, 12) crosses the wall at (6, 11).
        Case::Wall => ("f_c18b_wall", 6, 1, Rejected),
        Case::Range => ("f_c18b_range", 8, 0, Rejected),
        Case::Empty => ("f_c18b_empty", 1, 1, TargetRequired),
        Case::Held => ("f_c18b_held", 6, 4, Cast),
    };
    let aimed = matches!(
        case,
        Case::OffFloor | Case::Diagonal | Case::OutsideView | Case::Duplicate | Case::Resume
    );
    let (vocation, spell_key, experience, mana, weapon) = if aimed {
        (
            "sorcerer",
            "candidate:spell/scorch",
            6_000_000,
            SCORCH_MANA,
            None,
        )
    } else if matches!(case, Case::Empty | Case::Held) {
        (
            "paladin",
            "candidate:spell/divine_barrage",
            6_000_000,
            175,
            Some("oteryn:item.tibia.i3277"),
        )
    } else {
        // Crystal 201189f8 data/scripts/spells/attack/thousand_fist_blows.lua:73-80.
        (
            "monk",
            "candidate:spell/thousand_fist_blows",
            30_000_000,
            145,
            Some("oteryn:item.tibia.i50157"),
        )
    };
    let start = if matches!(case, Case::Range | Case::Held) {
        (-12, -12, -7) // Clear eight-tile sightline in Thalom.
    } else {
        (2, 11, -7)
    };
    // Offsets from the caster and whether the creature on each tile must take damage.
    let placements: &[(i32, i32, bool)] = match case {
        Case::OffFloor | Case::Empty => &[(1, 0, false), (0, 1, false)],
        Case::Diagonal | Case::Duplicate | Case::Resume => &[(1, 0, true), (0, 1, false)],
        Case::OutsideView => &[(1, 0, false), (0, 1, true)],
        Case::Wall => &[(6, 1, false), (1, 0, false)],
        Case::Range => &[(7, 0, false), (1, 0, false)],
        // Crystal 201189f8 src/creatures/combat/spells.cpp:1158-1206 resolves the
        // held creature before placing the spell's area.
        Case::Held => &[(1, 0, true), (6, 4, false)],
        // Crystal 201189f8 data/scripts/spells/attack/thousand_fist_blows.lua:3-15 centers the area
        // on the selected tile. The current 5×5 shape is shown in the preview at
        // https://www.tibiawiki.com.br/wiki/Thousand_Fist_Blows.
        Case::Area => &[(1, 1, true), (-1, 1, true), (-1, 3, false)],
    };
    let h = Harness::create_with_admission_seed(admin, tag, false, false).await?;
    let recovery = if matches!(case, Case::Resume) {
        let source = RecoverySource::start(&h).await?;
        prepare_owned_session(&h).await?;
        Some(source)
    } else {
        prepare_current_session(&h).await?;
        None
    };
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = WORLD
        .get_or_init(|| {
            production_generation_with_source(
            world,
            "content-1",
            Some(include_bytes!(
                "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
            )),
        ).map_err(|error| error.to_string())
        })
        .as_ref()
        .map_err(String::as_str)?;
    let active = controller.active().ok_or("active")?;
    let native = active.native_gameplay().ok_or("native")?;
    let room = pin.qualified_room().clone();
    let cp = ChannelContentPin::from_activation(
        world,
        1,
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        start,
    );
    let mut deps =
        Dependencies::with_content_and_capacity(cp, room.clone(), native.spell_book().clone(), 8)?;
    deps.combat_room = Some(room);
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = Some(active);
    if let Some(recovery) = &recovery {
        owner.evidence = &recovery.evidence;
    }
    owner.premium_coordinator = Some(&premium);
    let mut admitted = deps.admitted;
    let actor = deps.actor;
    let session = admitted.game_session_id;
    owner.admit_premium(id(40), session);
    owner.admit_progression_session(&mut admitted).await;
    let progression = owner.progression_binding(session).ok_or("progression")?;
    let formula = native.training_formula().ok_or("training")?;
    let build =
        convert_vocation(formula, &DurableBuildState::default(), vocation).map_err(debug)?;
    h.root
        .commit_character_build(
            &authority,
            &h.node,
            current_fence(&owner, session).await?,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                cause: BuildCause::VocationChoice,
                before: DurableBuildState::default(),
                after: build.clone(),
                pruned_stance: None,
            },
            formula,
        )
        .await
        .map_err(debug)?;
    h.root
        .commit_character_experience(
            &authority,
            &h.node,
            current_fence(&owner, session).await?,
            ExperienceAwardRequest {
                occurrence: ExperienceRewardOccurrence::from_bytes(id(91)).map_err(debug)?,
                amount: oteryn_simulation_determinism::ExactI64::new(experience),
                context: progression.context.clone(),
                policy_revision: progression.policy_revision.clone(),
                reward_revision: progression.reward_revision.clone(),
                policy: progression.policy.clone(),
            },
        )
        .await
        .map_err(debug)?;
    let CastFactsLoad::Ready { facts, .. } = load_character_cast_facts(
        &h.root,
        &authority,
        current_fence(&owner, session).await?.character_id,
    )
    .await
    else {
        return Err("durable caster facts".into());
    };
    assert!(i64::from(facts.max_mana) >= mana, "max mana");
    let caster;
    let mut targets = Vec::new();
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(
                    crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                    2,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        caster = runtime
            .read_actor_position(actor)
            .map_err(debug)?
            .position();
        let position = runtime.read_actor_position(actor).map_err(debug)?;
        runtime
            .borrow_movement_position()
            .commit_turn(position, crate::foundation::MovementFacing::South)
            .map_err(debug)?;
        runtime
            .install_companion_policies(native.policies().clone())
            .map_err(debug)?;
        let health = runtime
            .companion_policy("oteryn:creature.rat")
            .map_err(debug)?
            .maximum_health;

        let points: Vec<_> = placements
            .iter()
            .map(|&(x, y, _)| (caster.x + x, caster.y + y, caster.floor))
            .collect();
        runtime
            .realize_activation_spawns(vec![(
                points.clone(),
                60_000,
                5_000,
                "oteryn:creature.rat".into(),
                u64::try_from(health)?,
            )])
            .map_err(debug)?;
        let visible = runtime.visible_entities();
        for (x, y, floor) in points {
            let target = visible
                .creatures
                .iter()
                .find(|creature| {
                    let p = creature.position;
                    (p.x, p.y, p.floor) == (x, y, floor)
                })
                .ok_or("rat at fixture tile")?;
            runtime
                .set_test_creature_health(target.actor, i64::try_from(RAT_HEALTH)?)
                .map_err(debug)?;
            targets.push((
                target.actor,
                EntityRef {
                    identity: target.actor.placement_identity(),
                    generation: target.generation,
                },
            ));
        }
        let mut states = owner.states.spell_states.lock().await;
        assert!(
            states
                .initialize(&runtime, actor, session, facts, (0, 0), owner.owner_now())
                .is_some()
        );
        assert!(states.load_owned_build(&runtime, actor, session, &build));
        states
            .get_mut(&runtime, actor, session)
            .ok_or("caster")?
            .enable_owned_training(&build, formula)
            .map_err(debug)?;
    }
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&h.pool).await?;
    {
        let mut tx = h.pool.begin().await?;
        // Fixture custody only, as in the crosshair cases.
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        // Combat mode 1 is Attack; the attack formulas refuse an unknown mode.
        sqlx::query("UPDATE game_character_equipment_state SET combat_mode=1 WHERE character_id=encode($1,'hex')::uuid")
            .bind(id(41).as_slice())
            .execute(&mut *tx)
            .await?;

        if let Some(weapon) = weapon {
            sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,'definition-r1',1,1,encode($1,'hex')::uuid)")
                .bind(id(112).as_slice()).bind(id(42).as_slice()).bind(weapon).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_character_equipment_slots(character_id,world_id,slot,item_instance_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,5,encode($3,'hex')::uuid,encode($3,'hex')::uuid)")
                .bind(id(41).as_slice()).bind(id(42).as_slice()).bind(id(112).as_slice()).execute(&mut *tx).await?;
        }
        tx.commit().await?;
    }
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
    h.root
        .initialize_familiar_group(&authority, &h.node, current_fence(&owner, session).await?)
        .await
        .map_err(debug)?;
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(session)
            .await?
            .0;
    admitted.item_fence = item_fence_of(current);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), CAPABILITIES)
            .ok_or("cursor capabilities")?;
    if matches!(case, Case::Held) {
        let (_, held) = targets.first().ok_or("held target")?;
        assert_eq!(
            owner
                .select_attack_target(
                    actor,
                    session,
                    admitted.continuity.next_command_id,
                    Some(*held)
                )
                .await,
            attack::AttackIntentDisposition::Ok
        );
    }
    let spell = (1..=deps.spells.source_len())
        .find_map(|i| {
            std::num::NonZeroU32::new(u32::try_from(i).ok()?).filter(|i| {
                deps.spells
                    .source_indexed(*i)
                    .is_some_and(|(s, active)| active && s.key == spell_key)
            })
        })
        .ok_or("spell index")?;
    let before = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("before vitals")?
        .1
        .mana;

    let training = || async {
        sqlx::query_scalar::<_, i64>("SELECT mana_spent FROM game_character_build_state WHERE character_id=encode($1,'hex')::uuid")
            .bind(id(41).as_slice()).fetch_one(&h.pool).await
    };
    let training_before = training().await?;
    let health = || async {
        let runtime = deps.runtime.lock().await;
        targets
            .iter()
            .map(|(actor, _)| runtime.live_creature_health(*actor).ok_or("rat survives"))
            .collect::<Result<Vec<_>, _>>()
    };
    let position = |dx, dy, off_floor| actor_spell::SpellTargetPosition {
        x: caster.x + dx,
        y: caster.y + dy,
        floor: caster.floor.abs() + i16::from(off_floor),
    };
    let command = |dx, dy, off_floor| {
        let intent = actor_spell::SpellCastIntent {
            spell,
            target: actor_spell::SpellTarget::Position(position(dx, dy, off_floor)),
            // The pinned source room takes the legacy cursor encoding. Bundle rooms can
            // negotiate the dedicated aim-mode field.
            aim_at_target: aimed,
        };
        let payload = actor_spell::encode_spell_cast_intent(&intent);
        (
            actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
            payload,
        )
    };
    let original = command(dx, dy, matches!(case, Case::OffFloor));
    let encoded = actor_spell::encode_spell_cast_result(disposition);
    if matches!(case, Case::Resume) {
        let ordinal = admitted.continuity.next_command_id;
        let predecessor = admitted.continuity.connection_generation;
        let (kind, payload) = original;
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        send_command(&mut client, predecessor, ordinal, kind, &payload).await?;
        send_command(&mut client, predecessor, ordinal, kind, &payload).await?;
        client.shutdown().await?;
        let end = tokio::time::timeout(
            Duration::from_secs(45),
            serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS),
        )
        .await?;
        let ConnectionEnd::AdmittedThenDisconnected(ended) = end else {
            return Err(format!("cast before resume ended with {end:?}").into());
        };
        drop(client); // Leave the committed result unread.
        drop(server);
        assert_eq!(ended.continuity.next_command_id, ordinal + 1);
        assert_eq!(
            owner.save_spell_training(actor, session, true).await,
            TrainingSave::Saved
        );
        assert_eq!(training().await? - training_before, mana);
        let committed_health = health().await?;

        assert_eq!(
            owner.lose_control(ended, Duration::ZERO, None).await,
            ControlLossResult::Recorded
        );
        let token = RecoverySource::token(71)?;
        admitted = owner
            .resume(ResumeAttempt {
                game_session_id: session,
                recovery_material: token.as_bytes(),
                transport: AuthenticatedTransportRefV1::decode(&[71; 16]).map_err(debug)?,
                last_applied_server_sequence: admitted.continuity.server_sequence,
                supported_capabilities: CAPABILITIES,
            })
            .await
            .map_err(debug)?;
        let generation = admitted.continuity.connection_generation;
        let next = admitted.continuity.next_command_id;
        assert_eq!(generation, predecessor + 1);
        assert_eq!(next, ordinal + 1);

        let (kind, payload) = command(0, 2, false);
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        send_command(&mut client, generation, ordinal, kind, &payload).await?;
        send_command(&mut client, predecessor, next, kind, &payload).await?;
        client.shutdown().await?;
        let end = tokio::time::timeout(
            Duration::from_secs(45),
            serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS),
        )
        .await?;
        drop(server);
        assert_eq!(
            read_result(
                &mut client,
                generation,
                ordinal,
                CommandStatus::DuplicateReplay
            )
            .await?,
            encoded
        );
        assert_no_result(&mut client, next).await?;
        let ConnectionEnd::AdmittedThenClosed(
            stale,
            oteryn_protocol_oteryn::FoundationProtocolError::StaleConnectionGeneration,
        ) = end
        else {
            return Err(format!("stale generation ended with {end:?}").into());
        };
        assert_eq!(stale.continuity.next_command_id, next);
        assert_eq!(
            health().await?,
            committed_health,
            "resume and stale input preserve the original impact"
        );
    } else if matches!(case, Case::Area) {
        // Use the same client session call as the native click handler.
        with_step_peer(&owner, admitted, async |mut peer| {
            let target = actor_spell::SpellTarget::Position(position(dx, dy, false));
            let reply = peer.cast_spell(spell, target, false).await?;
            assert_eq!(reply.command_id, admitted.continuity.next_command_id);
            assert_eq!(
                (reply.status, reply.disposition),
                (CommandStatus::Accepted, Cast)
            );
            let vitals = reply.actor_vitals_delta.ok_or("cast vitals delta")?;
            assert_eq!(i64::from(before) - i64::from(vitals.value.mana), mana);
            Ok(())
        })
        .await?;
    } else {
        let duplicate = matches!(case, Case::Duplicate);
        let mut commands = vec![original];
        let status = if disposition == Rejected {
            CommandStatus::Rejected
        } else {
            CommandStatus::Accepted
        };
        let mut expected = vec![(status, encoded.clone())];
        if duplicate {
            commands.push(command(0, 2, false));
            expected.push((CommandStatus::DuplicateReplay, encoded));
        }
        let (results, _) = exchange(&owner, &mut admitted, &commands, duplicate, false).await?;
        assert_eq!(results, expected, "exact wire disposition for {tag}");
    }

    let after = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("after vitals")?
        .1
        .mana;
    let debit = if disposition == Cast { mana } else { 0 };
    assert_eq!(i64::from(before) - i64::from(after), debit);
    // Below a level boundary the cast installs live training. Checkpoint it through the
    // Character owner, then check the durable total even on paths that must leave it unchanged.
    let expected_save = if disposition == Cast && !matches!(case, Case::Resume) {
        TrainingSave::Saved
    } else {
        TrainingSave::NotApplicable
    };
    assert_eq!(
        owner.save_spell_training(actor, session, true).await,
        expected_save
    );
    assert_eq!(training().await? - training_before, debit);
    if matches!(case, Case::Diagonal) {
        h.root.await_ready().await?;
        let character = current_fence(&owner, session).await?.character_id;
        let reloaded = h
            .root
            .read_character_build_state(&authority, character)
            .await
            .map_err(debug)?;
        assert_eq!(
            reloaded.magic(),
            (build.magic().0, build.magic().1 + u64::try_from(mana)?)
        );
    }
    for (hp, &(x, y, hit)) in health().await?.into_iter().zip(placements) {
        if hit {
            assert!(hp < RAT_HEALTH, "rat at offset ({x}, {y}) should be hit");
        } else {
            assert_eq!(
                hp, RAT_HEALTH,
                "rat at offset ({x}, {y}) should be unharmed"
            );
        }
    }
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}
