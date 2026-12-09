use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_source};
use super::fixture::{Harness, debug, id};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session, resume_same_session};
use super::parameter_spell_fixtures::{exchange, exchange_from};
use super::{
    ComposedFreshAdmission, Dependencies, TestResult, maintain_ready, prepare_current_session, run,
};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::durability::character_progression::{
    ExperienceAwardRequest, ExperienceRewardOccurrence,
};
use crate::foundation::{ChannelContentPin, CharacterLease, MovementFacing, MovementLocalPosition};
use crate::gameplay_transport::SeamRooms;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
    IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::last_position::AdmissionPosition;
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellCastIntent, SpellTarget};
use oteryn_protocol_oteryn::actor_spell_v2::{ParameterSpellCastIntent, PrivateSpellEffect};
use oteryn_protocol_oteryn::{CommandStatus, actor_spell_v2 as wire};
use std::{num::NonZeroU32, time::Duration};
use tokio::io::AsyncWriteExt;

fn at(x: i32, y: i32, floor: i16) -> MovementLocalPosition {
    MovementLocalPosition { x, y, floor }
}

#[test]
fn f_m11a_wire_levitate_up_pays_once_despite_duplicate() -> TestResult {
    check(
        "f_m11a_wire_levitate_up_pays_once_despite_duplicate",
        "up",
        at(1, 5, -6),
        MovementFacing::North,
        Expected::Cast(at(1, 4, -5)),
    )
}

#[test]
fn f_m11a_wire_levitate_down_pays_once_despite_duplicate() -> TestResult {
    check(
        "f_m11a_wire_levitate_down_pays_once_despite_duplicate",
        "down",
        at(1, 4, -5),
        MovementFacing::South,
        Expected::Cast(at(1, 5, -6)),
    )
}

#[test]
fn f_m11a_wire_bad_direction_returns_poff_without_moving_or_spending() -> TestResult {
    check(
        "f_m11a_wire_bad_direction_returns_poff_without_moving_or_spending",
        "sideways",
        at(1, 5, -6),
        MovementFacing::North,
        Expected::GeometryRefusal,
    )
}

#[test]
fn f_m11a_wire_missing_landing_returns_poff_without_spending() -> TestResult {
    check(
        "f_m11a_wire_missing_landing_returns_poff_without_spending",
        "up",
        at(1, 5, -6),
        MovementFacing::East,
        Expected::GeometryRefusal,
    )
}

#[test]
fn f_m11a_wire_floor_change_landing_returns_poff_without_spending() -> TestResult {
    // Crystal 201189f8 data/scripts/spells/support/levitate.lua:12 refuses floor-change landings.
    check(
        "f_m11a_wire_floor_change_landing_returns_poff_without_spending",
        "up",
        at(1, 5, -6),
        MovementFacing::West,
        Expected::GeometryRefusal,
    )
}

#[test]
fn f_m11a_wire_immovable_solid_landing_returns_poff_without_spending() -> TestResult {
    // Crystal 201189f8 data/scripts/spells/support/levitate.lua:12 requires ground
    // and refuses an immovable solid at the landing.
    check(
        "f_m11a_wire_immovable_solid_landing_returns_poff_without_spending",
        "up",
        at(-4, -3, -6),
        MovementFacing::North,
        Expected::GeometryRefusal,
    )
}

#[test]
fn f_m11a_wire_insufficient_mana_refuses_without_moving() -> TestResult {
    check(
        "f_m11a_wire_insufficient_mana_refuses_without_moving",
        "up",
        at(1, 5, -6),
        MovementFacing::North,
        Expected::InsufficientMana,
    )
}

#[test]
fn f_m11a_wire_support_cooldown_refuses_without_moving_or_spending() -> TestResult {
    check(
        "f_m11a_wire_support_cooldown_refuses_without_moving_or_spending",
        "up",
        at(1, 5, -6),
        MovementFacing::North,
        Expected::Cooldown,
    )
}

#[test]
fn f_m11a_wire_missing_relocation_authority_refuses_without_spending() -> TestResult {
    check(
        "f_m11a_wire_missing_relocation_authority_refuses_without_spending",
        "up",
        at(1, 5, -6),
        MovementFacing::North,
        Expected::MissingAuthority,
    )
}

#[test]
fn f_m11a_wire_up_from_floor_eight_refuses_across_surface_boundary() -> TestResult {
    // Crystal 201189f8 data/scripts/spells/support/levitate.lua:4.
    check(
        "f_m11a_wire_up_from_floor_eight_refuses_across_surface_boundary",
        "up",
        at(10, 10, 8),
        MovementFacing::North,
        Expected::SurfaceBoundary,
    )
}

#[test]
fn f_m11a_wire_down_from_floor_seven_refuses_across_surface_boundary() -> TestResult {
    // Crystal 201189f8 data/scripts/spells/support/levitate.lua:4.
    check(
        "f_m11a_wire_down_from_floor_seven_refuses_across_surface_boundary",
        "down",
        at(10, 9, 7),
        MovementFacing::South,
        Expected::SurfaceBoundary,
    )
}

#[test]
fn f_m11a_wire_levitate_can_land_on_an_occupied_tile() -> TestResult {
    // Crystal 201189f8 data/scripts/spells/support/levitate.lua:13 uses FLAG_IGNOREBLOCKCREATURE.
    check(
        "f_m11a_wire_levitate_can_land_on_an_occupied_tile",
        "up",
        at(1, 5, -6),
        MovementFacing::North,
        Expected::OccupiedLanding(at(1, 4, -5)),
    )
}

#[test]
fn f_m11a_wire_solid_down_probe_refuses_even_with_ground_below() -> TestResult {
    // Crystal 201189f8 data/scripts/spells/support/levitate.lua:8-12 checks the
    // front cell's solid flag before considering the otherwise legal landing.
    check(
        "f_m11a_wire_solid_down_probe_refuses_even_with_ground_below",
        "down",
        at(-14, 8, -6),
        MovementFacing::East,
        Expected::GeometryRefusal,
    )
}

#[test]
fn f_m11a_wire_projectile_only_barrier_does_not_block_landing() -> TestResult {
    // Crystal 201189f8 data/scripts/spells/support/levitate.lua:12-13 checks
    // immovable solid and floor-change flags. Projectile collision is independent.
    check(
        "f_m11a_wire_projectile_only_barrier_does_not_block_landing",
        "up",
        at(1, 5, -6),
        MovementFacing::North,
        Expected::ProjectileOnlyLanding(at(1, 4, -5)),
    )
}

#[test]
fn f_m11a_lost_commit_ack_resumes_and_installs_the_relocation_once() -> TestResult {
    check(
        "f_m11a_lost_commit_ack_resumes_and_installs_the_relocation_once",
        "up",
        at(1, 5, -6),
        MovementFacing::North,
        Expected::Resume(at(1, 4, -5)),
    )
}

#[derive(Clone, Copy)]
enum Expected {
    Cast(MovementLocalPosition),
    OccupiedLanding(MovementLocalPosition),
    ProjectileOnlyLanding(MovementLocalPosition),
    Resume(MovementLocalPosition),
    GeometryRefusal,
    SurfaceBoundary,
    InsufficientMana,
    Cooldown,
    MissingAuthority,
}

impl Expected {
    fn disposition(self) -> SpellCastDisposition {
        match self {
            Self::Cast(_)
            | Self::OccupiedLanding(_)
            | Self::ProjectileOnlyLanding(_)
            | Self::Resume(_) => SpellCastDisposition::Cast,
            Self::GeometryRefusal | Self::SurfaceBoundary | Self::MissingAuthority => {
                SpellCastDisposition::Rejected
            }
            Self::InsufficientMana => SpellCastDisposition::NotEnoughMana,
            Self::Cooldown => SpellCastDisposition::CoolingDown,
        }
    }
}

fn check(
    name: &'static str,
    direction: &'static str,
    start: MovementLocalPosition,
    facing: MovementFacing,
    expected: Expected,
) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async move |admin| scenario(admin, name, direction, start, facing, expected).await)
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| format!("{name} thread panicked"))?
        .map_err(Into::into)
}

async fn scenario(
    admin: String,
    name: &str,
    direction: &str,
    start: MovementLocalPosition,
    facing: MovementFacing,
    expected: Expected,
) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, "f_m11a_wire", false, false).await?;
    let recovery = if matches!(expected, Expected::Resume(_)) {
        let recovery = RecoverySource::start(&h).await?;
        prepare_owned_session(&h).await?;
        Some(recovery)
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
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = production_generation_with_source(
        world,
        "content-1",
        Some(include_bytes!(
            "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
        )),
    )?;
    let active = controller.active().ok_or("active")?;
    let native = active.native_gameplay().ok_or("native")?;
    let bundle = if matches!(expected, Expected::SurfaceBoundary) {
        let channel = crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?;
        Some(crate::map::spell_tiles::tests::vertical_movement::world(
            world, channel,
        ))
    } else {
        None
    };
    let bundle_room = if let Some(bundle) = &bundle {
        let movement_cells = bundle
            .movement_cells(pin.qualified_room().movement_cells())
            .map_err(debug)?;
        Some(
            pin.qualified_room()
                .bundle_view(
                    movement_cells,
                    bundle.frame_binding_digest(world),
                    bundle.map_revision_digest(),
                    crate::content::NativeEntryStart {
                        x: 10,
                        y: 10,
                        floor: 6,
                    },
                )
                .ok_or("bundle room")?,
        )
    } else {
        None
    };
    let room = bundle_room.as_ref().unwrap_or(pin.qualified_room());
    let channel_pin = ChannelContentPin::from_activation(
        world,
        1,
        room.compiled().server_digest(),
        room.compiled().client_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let capacity = if matches!(expected, Expected::OccupiedLanding(_)) {
        4
    } else {
        2
    };
    let deps = Dependencies::with_content_and_capacity(
        channel_pin,
        room.clone(),
        native.spell_book().clone(),
        capacity,
    )?;
    let (actor, session) = (deps.actor, deps.admitted.game_session_id);
    let premium = if bundle.is_some() {
        use crate::gameplay_transport::spell_premium_coordinator::{
            SpellPremiumCoordinator, purchase_fixture,
        };
        let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
        h.root
            .latch_premium_activation(
                &activation.activation_id,
                activation.switch_over_us,
                activation.switch_over_us + 60_000_000,
            )
            .await
            .map_err(debug)?;
        Some(SpellPremiumCoordinator::new(
            consumer,
            Some(clock),
            Some(activation),
            Some(h.root.clone()),
        ))
    } else {
        None
    };
    let mut owner = deps.owner(&h, &authority);
    owner.premium_coordinator = premium.as_ref();
    if let Some(recovery) = &recovery {
        owner.evidence = &recovery.evidence;
    }
    owner.active_generation = Some(active);
    owner.movement_cells = room.movement_cells().into();
    let relocation_room = (!matches!(expected, Expected::MissingAuthority)).then_some(room);
    owner.rooms = SeamRooms::new(None, relocation_room);
    let mut admitted = deps.admitted;
    owner.admit_progression_session(&mut admitted).await;
    if bundle.is_some() {
        owner.admit_premium(id(40), session);
    }
    let capture_wire = matches!(expected, Expected::Cast(_)) || direction == "sideways";
    let requested = if capture_wire {
        &[4, 6, 7, 287, 608][..]
    } else {
        &[4, 6, 608]
    };
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), requested)
            .ok_or("parameter cast capability")?;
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
        let before = runtime.read_actor_position(actor).map_err(debug)?;
        runtime
            .borrow_movement_position()
            .commit_turn(before, facing)
            .map_err(debug)?;
        if let Expected::OccupiedLanding(cell) = expected {
            runtime
                .install_companion_policies(native.policies().clone())
                .map_err(debug)?;
            let species = "oteryn:creature.demon";
            let health = runtime
                .companion_policy(species)
                .map_err(debug)?
                .maximum_health;
            runtime
                .realize_activation_spawns(vec![(
                    vec![(cell.x, cell.y, cell.floor)],
                    60_000,
                    5_000,
                    species.into(),
                    u64::try_from(health)?,
                )])
                .map_err(debug)?;
            assert!(
                runtime
                    .position_occupied_by_other(actor, cell)
                    .map_err(debug)?
            );
        }
    }
    let formula = native.training_formula().ok_or("training")?;
    let build = convert_vocation(formula, &DurableBuildState::default(), "druid").map_err(debug)?;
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
    let progression = owner.progression_binding(session).ok_or("progression")?;
    h.root
        .commit_character_experience(
            &authority,
            &h.node,
            current_fence(&owner, session).await?,
            ExperienceAwardRequest {
                occurrence: ExperienceRewardOccurrence::from_bytes(id(91)).map_err(debug)?,
                amount: oteryn_simulation_determinism::ExactI64::new(98_800),
                context: progression.context.clone(),
                policy_revision: progression.policy_revision.clone(),
                reward_revision: progression.reward_revision.clone(),
                policy: progression.policy.clone(),
            },
        )
        .await
        .map_err(debug)?;
    {
        let runtime = deps.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        states
            .initialize(
                &runtime,
                actor,
                session,
                crate::spell::cast::CharacterCastFacts {
                    level: 20,
                    ..crate::gameplay_transport::actor_spell::tests::FACTS
                },
                (0, 0),
                owner.owner_now(),
            )
            .ok_or("caster")?;
        assert!(states.load_owned_build(&runtime, actor, session, &build));
        let state = states.get_mut(&runtime, actor, session).ok_or("caster")?;
        state
            .enable_owned_training(&build, formula)
            .map_err(debug)?;
        match expected {
            Expected::InsufficientMana => state.restore_saved_vitals(185, 49),
            Expected::Cooldown => {
                state.cooldowns.groups.insert(
                    "support".into(),
                    oteryn_simulation_determinism::SemanticTimeMicros::from_micros(u64::MAX),
                );
            }
            _ => {}
        }
    }
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice())
        .bind(room.frame_binding().digest().as_slice()).execute(&h.pool).await?;

    if let Expected::ProjectileOnlyLanding(destination) = expected {
        let target = {
            let runtime = deps.runtime.lock().await;
            crate::durability::native_world_items::SpellGroundTarget::for_native_tile_read(
                room,
                &runtime,
                destination,
            )
            .map_err(debug)?
        };
        seed_projectile_barrier(&h, native, &target).await?;
    }

    admitted.first_entry = FirstEntryOutcome::Positioned;
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(session)
            .await?
            .0;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);

    let spell = (1..=u32::try_from(deps.spells.source_len())?)
        .filter_map(NonZeroU32::new)
        .find(|index| {
            deps.spells
                .source_indexed(*index)
                .is_some_and(|(spell, enabled)| enabled && spell.name == "Levitate")
        })
        .ok_or("Levitate source index")?;
    let intent = ParameterSpellCastIntent {
        intent: SpellCastIntent {
            spell,
            target: SpellTarget::None,
            aim_at_target: false,
        },
        parameter: Some(direction.into()),
    };
    assert!(owner.track_restored(
        session,
        actor,
        &AdmissionPosition::FirstLogin,
        current_fence(&owner, session).await?,
    ));
    let payload = wire::encode_parameter_spell_cast_intent(&intent).map_err(debug)?;
    let kind = wire::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_PARAMETERS_V2;
    let before = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("initial vitals")?
        .1;
    if let Expected::Resume(destination) = expected {
        let committed = lose_ack_and_resume(&h, &owner, &mut admitted, &payload).await?;
        assert_eq!(read_position(&deps).await?, destination);
        let after = owner
            .observe_vitals(actor, session)
            .await
            .ok_or("resumed vitals")?
            .1;
        assert_eq!(after.mana, before.mana - 50);
        assert_eq!(receipts(&h, session).await?, vec![committed]);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        return Ok(());
    }
    let requests = [(kind, payload.clone()), (kind, payload.clone())];
    let results = if capture_wire {
        let destination = match expected {
            Expected::Cast(cell) => Some((cell, before.mana - 50)),
            _ => None,
        };
        exchange_with_wire_evidence(&owner, admitted, &payload, direction, destination).await?
    } else {
        exchange(&owner, &mut admitted, &requests, true, false)
            .await?
            .0
    };
    let [(status, response), (replay_status, replay)] = results.as_slice() else {
        return Err(format!("expected two replies, got {results:?}").into());
    };
    let result = wire::decode_parameter_spell_cast_result(response).map_err(debug)?;
    let disposition = expected.disposition();
    assert_eq!(result.disposition, disposition);
    assert_eq!(
        *status,
        if disposition == SpellCastDisposition::Rejected {
            CommandStatus::Rejected
        } else {
            CommandStatus::Accepted
        },
    );
    assert_eq!(*replay_status, CommandStatus::DuplicateReplay);
    assert_eq!(replay, response);
    let after = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("final vitals")?
        .1;
    let rows = receipts(&h, session).await?;
    if matches!(
        expected,
        Expected::Cast(_)
            | Expected::OccupiedLanding(_)
            | Expected::ProjectileOnlyLanding(_)
            | Expected::GeometryRefusal
            | Expected::SurfaceBoundary
    ) {
        let [(stored_intent, stored_reply, _)] = rows.as_slice() else {
            return Err(format!("expected one PostgreSQL receipt, found {}", rows.len()).into());
        };
        assert_eq!(stored_intent, &payload);
        assert_eq!(stored_reply, response);
    } else {
        assert!(rows.is_empty());
    }
    match expected {
        Expected::Cast(destination)
        | Expected::OccupiedLanding(destination)
        | Expected::ProjectileOnlyLanding(destination) => {
            let feedback = result.feedback.ok_or("success feedback")?;
            // Crystal 201189f8 data/scripts/spells/support/levitate.lua:30,43.
            // Current Tibia Levitate cost and directions: https://tibia.fandom.com/wiki/Levitate
            assert_eq!(feedback.effect, PrivateSpellEffect::Teleport);
            assert_eq!(feedback.text, "");
            assert_eq!(after.mana, before.mana - 50);
            let cost: serde_json::Value =
                serde_json::from_slice(rows[0].2.as_deref().ok_or("cost receipt")?)?;
            assert_eq!(cost["mana_before"], before.mana);
            assert_eq!(cost["mana_after"], after.mana);
            assert_eq!(read_position(&deps).await?, destination);
            if matches!(expected, Expected::OccupiedLanding(_)) {
                assert!(
                    deps.runtime
                        .lock()
                        .await
                        .position_occupied_by_other(actor, destination)
                        .map_err(debug)?
                );
            }
            assert_eq!(owner.write_due_last_positions(true).await, 0);
            let saved: (i32, i32, i16, i32) = sqlx::query_as(
                "SELECT tile_x, tile_y, tile_floor, mana FROM game_character_last_positions
             WHERE character_id=encode($1,'hex')::uuid",
            )
            .bind(id(41).as_slice())
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(
                saved,
                (
                    destination.x,
                    destination.y,
                    destination.floor,
                    i32::try_from(after.mana)?
                )
            );
            let AdmissionPosition::Stored(relogin) = owner
                .read_admission_position(current_fence(&owner, session).await?)
                .await
                .map_err(|()| "admission position read")?
            else {
                return Err("admission did not read the saved position".into());
            };
            let cell = relogin.record.cell;
            assert_eq!(at(cell.x, cell.y, cell.floor), destination);
            assert_eq!(
                relogin.record.vitals.ok_or("saved vitals")?.mana(),
                after.mana
            );
        }
        Expected::GeometryRefusal | Expected::SurfaceBoundary => {
            assert!(rows[0].2.is_none());
            let feedback = result.feedback.ok_or("geometry refusal feedback")?;
            assert_eq!(feedback.effect, PrivateSpellEffect::Poff);
            assert_eq!(feedback.text, "Sorry, not possible.");
            assert_eq!(after, before);
            assert_eq!(read_position(&deps).await?, start);
        }
        _ => {
            assert!(result.feedback.is_none());
            assert_eq!(after, before);
            assert_eq!(read_position(&deps).await?, start);
        }
    }
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await?;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn seed_projectile_barrier(
    h: &Harness,
    native: &crate::content::native_gameplay::NativeGameplayState,
    target: &crate::durability::native_world_items::SpellGroundTarget,
) -> TestResult {
    let policy = native
        .item_policy_for_source_id(10181)
        .ok_or("projectile barrier")?;
    assert_eq!(
        oteryn_gameplay_items::native_world_items::source_barrier_collision(policy),
        Some((false, true)),
    );
    let definition = &policy.record().production_definition;
    let cost = serde_json::to_vec(&serde_json::json!({
        "version": 1, "before_revision": 0, "after_revision": 1,
        "caster_before": vec![1; 32], "caster_after": vec![2; 32],
        "mana_before": 100, "mana_after": 50, "soul_before": 0, "soul_after": 0,
        "cooldowns_before": [], "cooldowns_after": [["spell:fixture", 1000000]],
    }))?;
    let mut tx = h.pool.begin().await?;
    // Seed the same durable source barrier representation as vertical_move_fixtures.
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_spell_item_receipts(
            transaction_id,event_id,game_session_id,command_id,character_id,world_id,channel_id,
            ownership_generation,spell_family,spell_production_key,spell_revision,catalog_digest,
            binding,intent,cost,cost_binding,operation_count,occurred_at_unix_ms
         ) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,
            999,encode($4,'hex')::uuid,encode($5,'hex')::uuid,encode($6,'hex')::uuid,
            1,'Spell','fixture:levitate_barrier','r1',$7,sha256($8),$8,$9,sha256($9),1,1)",
    )
    .bind(id(120).as_slice())
    .bind(id(121).as_slice())
    .bind(id(50).as_slice())
    .bind(id(41).as_slice())
    .bind(id(42).as_slice())
    .bind(id(43).as_slice())
    .bind(native.source_digest().as_slice())
    .bind(b"levitate-barrier".as_slice())
    .bind(&cost)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,
            definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,$4,1,1,encode($5,'hex')::uuid)",
    )
    .bind(id(130).as_slice()).bind(id(42).as_slice()).bind(&definition.production_key)
    .bind(&definition.revision_ref).bind(id(120).as_slice()).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_spell_item_lines(transaction_id,ordinal,operation_kind,item_instance_id,
            definition_family,definition_production_key,definition_revision,quantity_before,
            quantity_after,state_revision_before,world_id,channel_id,spatial_position,map_revision,
            content_revision,placement_context,content_generation_digest,blocks_movement,
            blocks_projectile,immovable_block_solid)
         VALUES(encode($1,'hex')::uuid,1,1,encode($2,'hex')::uuid,'Item',$3,$4,0,1,0,
            encode($5,'hex')::uuid,encode($6,'hex')::uuid,$7,$8,$9,$10,$11,false,true,false)",
    )
    .bind(id(120).as_slice())
    .bind(id(130).as_slice())
    .bind(&definition.production_key)
    .bind(&definition.revision_ref)
    .bind(id(42).as_slice())
    .bind(id(43).as_slice())
    .bind(&target.spatial_position)
    .bind(&target.map_revision)
    .bind(&target.content_revision)
    .bind(&target.placement_context)
    .bind(native.source_digest().as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_item_ground_locations(item_instance_id,world_id,channel_id,
            runtime_scope_ownership_generation,spatial_position,corpse_ref,map_revision,
            content_revision,native_room_placement_context,stack_ordinal)
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,$4,$5,$6,$7,$8,1)",
    )
    .bind(id(130).as_slice()).bind(id(42).as_slice()).bind(id(43).as_slice())
    .bind(&target.spatial_position).bind(b"levitate-barrier".as_slice())
    .bind(&target.map_revision).bind(&target.content_revision).bind(&target.placement_context)
    .execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_spell_item_audit_outbox(event_id,transaction_id,occurred_at_unix_ms,
            expires_at_unix_ms,envelope,envelope_sha256)
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,7776000001,$3,sha256($3))",
    )
    .bind(id(121).as_slice())
    .bind(id(120).as_slice())
    .bind(b"levitate-barrier".as_slice())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

type WireReply = (CommandStatus, Vec<u8>);

async fn exchange_with_wire_evidence(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    payload: &[u8],
    direction: &str,
    expected: Option<(MovementLocalPosition, u32)>,
) -> TestResult<Vec<WireReply>> {
    use super::item_look_fixtures::read_frame;
    use crate::gameplay_transport::tcp_tls::write_frame;
    use oteryn_protocol_oteryn::{
        ClientCommandValue, MessageType, actor_spell, decode_command_result, decode_state_delta,
        decode_wire_envelope, encode_client_command, world_spatial,
        world_spatial_entities::{WorldSpatialDeltaView, decode_world_spatial_delta_view},
    };
    use std::fmt::Write as _;

    let continuity = admitted.continuity;
    let selected = continuity.selected_capabilities.as_slice();
    let command_id = continuity.next_command_id;
    let command = encode_client_command(
        continuity.connection_generation,
        &ClientCommandValue {
            command_id,
            command_type: wire::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_PARAMETERS_V2,
            payload,
        },
    )
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async { serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await };
    let driving = async {
        let mut initial = Vec::new();
        loop {
            let frame = read_frame(&mut client).await?;
            let kind = decode_wire_envelope(&frame).map_err(debug)?.message_type();
            initial.push(frame);
            if kind == MessageType::SnapshotCommit {
                break;
            }
        }

        write_frame(&mut client, &command).await?;
        let mut frames = Vec::new();
        let mut reply = None;
        let mut mana = None;
        let mut position = None;
        while reply.is_none() || expected.is_some() && (mana.is_none() || position.is_none()) {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            match envelope.message_type() {
                MessageType::CommandResult => {
                    let value = decode_command_result(envelope.payload()).map_err(debug)?;
                    assert_eq!(value.command_id, command_id);
                    if let Some((destination, paid_mana)) = expected {
                        // Crystal 201189f8 data/scripts/spells/support/levitate.lua:30
                        // emits Teleport after the move. At reply time the current owner
                        // must already hold the destination and the paid vitals.
                        let actor = admitted.runtime_actor.ok_or("wire caster")?;
                        let position = owner
                            .runtime
                            .lock()
                            .await
                            .read_actor_position(actor)
                            .map_err(debug)?;
                        assert_eq!(position.position(), destination);
                        let vitals = owner
                            .observe_vitals(actor, admitted.game_session_id)
                            .await
                            .ok_or("wire reply vitals")?;
                        assert_eq!(vitals.1.mana, paid_mana);
                    }
                    assert!(
                        reply
                            .replace((value.status, value.payload.to_vec()))
                            .is_none()
                    );
                }
                MessageType::StateDelta => {
                    let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                    match delta.domain_id {
                        actor_spell::STATE_DOMAIN_ACTOR_VITALS => {
                            mana = Some(
                                actor_spell::decode_actor_vitals(delta.payload)
                                    .map_err(debug)?
                                    .mana,
                            );
                        }
                        world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY => {
                            position = Some(
                                match decode_world_spatial_delta_view(
                                    selected,
                                    delta.delta_type,
                                    delta.payload,
                                )
                                .map_err(debug)?
                                {
                                    WorldSpatialDeltaView::OwnActor(value) => value.actor_position,
                                    WorldSpatialDeltaView::Entities(value) => value.actor_position,
                                },
                            );
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
            frames.push(frame);
        }
        if let Some((cell, paid_mana)) = expected {
            assert_eq!(
                position,
                Some(world_spatial::ActorPosition {
                    x: cell.x,
                    y: cell.y,
                    floor: -cell.floor
                })
            );
            assert_eq!(mana, Some(paid_mana));
        } else {
            assert_eq!((position, mana), (None, None));
        }

        write_frame(&mut client, &command).await?;
        let replay = loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::CommandResult {
                let value = decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(value.command_id, command_id);
                break (value.status, value.payload.to_vec());
            }
        };
        client.shutdown().await?;

        if let Some(directory) = std::env::var_os("OTERYN_M11A_CAPTURE_DIR") {
            let hex = |bytes: &[u8]| -> Result<String, std::fmt::Error> {
                let mut encoded = String::with_capacity(bytes.len() * 2);
                for byte in bytes {
                    write!(encoded, "{byte:02x}")?;
                }
                Ok(encoded)
            };
            let capture = serde_json::json!({
                "character_id": hex(&id(41))?,
                "metadata": {
                    "game_session_id": hex(admitted.game_session_id.as_bytes())?,
                    "world_id": hex(admitted.world_id.as_bytes())?,
                    "channel_id": hex(admitted.channel_id.as_bytes())?,
                    "connection_generation": continuity.connection_generation,
                    "current_server_sequence": continuity.server_sequence,
                    "next_command_id": command_id,
                    "schema_revision": 1,
                    "selected_capabilities": selected,
                },
                "command": { "kind": wire::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_PARAMETERS_V2, "payload": hex(payload)? },
                "initial": initial.iter().map(|frame| hex(frame)).collect::<Result<Vec<_>, _>>()?,
                "frames": frames.iter().map(|frame| hex(frame)).collect::<Result<Vec<_>, _>>()?,
            });
            std::fs::write(
                std::path::Path::new(&directory).join(format!("m11a-{direction}.json")),
                serde_json::to_vec(&capture)?,
            )?;
        }
        Ok(vec![reply.ok_or("initial Levitate reply")?, replay])
    };
    let (end, result) = tokio::time::timeout(
        Duration::from_secs(45),
        super::fixture::join_two(serving, driving),
    )
    .await?;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
        "{end:?}"
    );
    result
}

async fn lose_ack_and_resume(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    payload: &[u8],
) -> TestResult<Receipt> {
    use super::item_look_fixtures::read_frame;
    use crate::gameplay_transport::tcp_tls::write_frame;
    use oteryn_protocol_oteryn::{
        ClientCommandValue, MessageType, decode_wire_envelope, encode_client_command,
    };

    let session = admitted.game_session_id;
    let command_id = admitted.continuity.next_command_id;
    let generation = admitted.continuity.connection_generation;
    let command_type = wire::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_PARAMETERS_V2;
    let request = encode_client_command(
        generation,
        &ClientCommandValue {
            command_id,
            command_type,
            payload,
        },
    )
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let mut blocker = h.pool.begin().await?;
    sqlx::query("LOCK TABLE game_spell_parameter_results IN SHARE MODE")
        .execute(&mut *blocker)
        .await?;
    let blocker_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *blocker)
        .await?;
    let ((end, withheld), committed) = {
        let serving = serve_admitted(&mut server, *admitted, owner, IDLE_LIVENESS);
        tokio::pin!(serving);
        let writer_at_receipt = async {
            loop {
                let frame = read_frame(&mut client).await?;
                if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                    == MessageType::SnapshotCommit
                {
                    break;
                }
            }
            write_frame(&mut client, &request).await?;
            loop {
                let waiting: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM pg_stat_activity
                     WHERE datname=current_database() AND $1=ANY(pg_blocking_pids(pid))
                       AND query LIKE 'INSERT INTO game_spell_parameter_results%')",
                )
                .bind(blocker_pid)
                .fetch_one(&h.pool)
                .await?;
                if waiting {
                    return Ok::<_, Box<dyn std::error::Error>>(());
                }
                tokio::task::yield_now().await;
            }
        };
        tokio::select! {
            end = &mut serving => return Err(format!("Levitate ended before its receipt write: {end:?}").into()),
            ready = tokio::time::timeout(Duration::from_secs(15), writer_at_receipt) => ready??,
        }
        // The join also uses durability transactions. Arm the fault only once
        // the Levitate writer is blocked at its own INSERT.
        let serving = crate::durability::with_stalled_commit_response(&mut serving);
        let disconnect_after_commit = async {
            blocker.rollback().await?;
            loop {
                let rows = receipts(h, session).await?;
                if let [receipt] = rows.as_slice() {
                    assert_eq!(receipt.0, payload);
                    assert!(receipt.2.is_some());
                    let receipt = receipt.clone();
                    client.shutdown().await?;
                    return Ok::<_, Box<dyn std::error::Error>>(receipt);
                }
                assert!(rows.is_empty());
                tokio::task::yield_now().await;
            }
        };
        tokio::time::timeout(
            Duration::from_secs(45),
            super::fixture::join_two(serving, disconnect_after_commit),
        )
        .await?
    };
    let committed = committed?;
    assert!(
        withheld,
        "the database committed while its acknowledgement was stalled"
    );
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("expected connection loss, got {end:?}").into());
    };
    drop(server);
    let mut remaining = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut client, &mut remaining).await?;
    assert!(
        remaining.is_empty(),
        "the interrupted cast must not publish a reply or deltas"
    );

    maintain_ready(&h.root).await?;
    assert_eq!(
        owner.lose_control(lost, Duration::ZERO, None).await,
        ControlLossResult::Recorded
    );
    *admitted = resume_same_session(
        owner,
        session,
        &RecoverySource::token(67)?,
        68,
        lost.continuity.selected_capabilities.as_slice(),
    )
    .await?;
    assert_eq!(admitted.runtime_actor, lost.runtime_actor);
    assert_eq!(admitted.continuity.connection_generation, generation + 1);
    let actor = admitted.runtime_actor.ok_or("resumed actor")?;
    let before = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?;
    let vitals = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("resumed vitals")?;
    assert_stale_request_is_silent(owner, *admitted, &request).await?;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?,
        before
    );
    assert_eq!(owner.observe_vitals(actor, session).await, Some(vitals));
    assert_eq!(receipts(h, session).await?, vec![committed.clone()]);

    let requests = [(command_type, payload.to_vec())];
    let (replies, _) = exchange_from(owner, admitted, &requests, false, false, command_id).await?;
    assert_eq!(
        replies,
        vec![(CommandStatus::DuplicateReplay, committed.1.clone())]
    );
    assert_eq!(
        wire::decode_parameter_spell_cast_result(&committed.1)
            .map_err(debug)?
            .disposition,
        SpellCastDisposition::Cast,
    );
    Ok(committed)
}

async fn assert_stale_request_is_silent(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    predecessor_request: &[u8],
) -> TestResult {
    use super::item_look_fixtures::read_frame;
    use crate::gameplay_transport::tcp_tls::write_frame;
    use oteryn_protocol_oteryn::{MessageType, decode_wire_envelope};
    use tokio::io::AsyncReadExt;

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async move { serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await };
    let driving = async {
        loop {
            let frame = read_frame(&mut client).await?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        write_frame(&mut client, predecessor_request).await?;
        let mut published = Vec::new();
        client.read_to_end(&mut published).await?;
        assert!(
            published.is_empty(),
            "the predecessor generation published after resume"
        );
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    let (end, checked) = tokio::time::timeout(
        Duration::from_secs(10),
        super::fixture::join_two(serving, driving),
    )
    .await?;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
        "{end:?}"
    );
    checked
}

type Receipt = (Vec<u8>, Vec<u8>, Option<Vec<u8>>);

async fn receipts(
    h: &Harness,
    session: crate::foundation::GameSessionId,
) -> TestResult<Vec<Receipt>> {
    Ok(sqlx::query_as(
        "SELECT p.intent, p.result, r.cost FROM game_spell_parameter_results p
         LEFT JOIN game_spell_item_receipts r ON r.transaction_id=p.cost_transaction_id
         WHERE p.game_session_id=encode($1,'hex')::uuid",
    )
    .bind(session.as_bytes().as_slice())
    .fetch_all(&h.pool)
    .await?)
}

async fn read_position(deps: &Dependencies) -> TestResult<MovementLocalPosition> {
    Ok(deps
        .runtime
        .lock()
        .await
        .read_actor_position(deps.actor)
        .map_err(debug)?
        .position())
}
