use super::appearance_change_postgres_fixtures::observer_visibility_tests as observer;
use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_source};
use super::fixture::{Harness, debug, id, join_two, run};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::item_look_fixtures::{read_frame, seed_main_backpack};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::{ContentActivationController, NativeEntryContentPin};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildCommitOutcome, BuildOccurrence, DurableBuildState,
    convert_vocation,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    AuthenticatedTransportRefV1, ChannelContentPin, CharacterLease, GameSessionId, MessageType,
    MovementLocalPosition, decode_wire_envelope,
};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES;
use crate::gameplay_transport::channel_journal::RunEnd;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
    IDLE_LIVENESS, ResumeAttempt, UseCommand, serve_admitted,
};
use crate::gameplay_transport::item_fence_of;
use crate::gameplay_transport::kill_reward::DrainOutcome;
use crate::spell::cast::CharacterCastFacts;
use oteryn_foundation::CancellationToken;
use oteryn_protocol_oteryn::actor_spell::SpellTargetPosition;
use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
use oteryn_protocol_oteryn::item_view::{
    STATE_DOMAIN_CHARACTER_INVENTORY, decode_character_inventory,
};
use oteryn_protocol_oteryn::presentation as cues;
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, UseIntent, UseTarget, decode_use_result,
    encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::ActorPosition;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, decode_snapshot_chunk,
    decode_state_delta, encode_client_command,
};
use sha2::Digest;
use std::sync::OnceLock;
use tokio::io::AsyncWriteExt;

const CASTER: MovementLocalPosition = MovementLocalPosition {
    x: 100,
    y: 100,
    floor: 7,
};
#[path = "client_e2e/c16c.rs"]
mod c16c;

const VICTIM: MovementLocalPosition = MovementLocalPosition {
    x: 101,
    y: 100,
    floor: 7,
};

// Crystal 201189f8 data/scripts/runes/convince_creature.lua:11-36 checks
// master, cap and mana before assigning. https://tibia.fandom.com/wiki/Rat
const RAT_MANA: u32 = 200;
const CAPS: &[u32] = &[4, 6, 11, 15, 18, 22, 23, 30, 91];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Case {
    ExactMana,
    BlackSkull,
    EmptyBlackSkull,
    EmptyLowMagic,
    EmptyLowLevel,
    EmptyCoolingDown,
    EmptyEligible,
    Cap,
    CapLowMana,
    CapLowMagic,
    LowMana,
    Controlled,
    Pz,
    Los,
    Animate,
    Occupied,
    MissingRevision,
    Stacked,
    ConvinceReplay,
    AnimateReplay,
    /// The rune on the body of a kill that lies in memory alone, at once.
    FreshKill,
    /// As [`Case::FreshKill`], after the body has its second look.
    AgedKill,
}

#[test]
fn convince_exact_entity_at_species_mana_and_last_summon_slot() -> TestResult {
    scenario(
        Case::ExactMana,
        "convince_exact_entity_at_species_mana_and_last_summon_slot",
    )
}

#[test]
fn black_skull_refuses_convince_without_payment() -> TestResult {
    scenario(
        Case::BlackSkull,
        "black_skull_refuses_convince_without_payment",
    )
}

#[test]
fn convince_checks_skull_and_magic_level_before_empty_tile() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario(Case::EmptyBlackSkull, "convince_empty_black_skull")?;
    scenario(Case::EmptyLowMagic, "convince_empty_low_magic")?;
    scenario(Case::EmptyEligible, "convince_empty_eligible")
}

#[test]
fn convince_checks_level_and_support_cooldown_before_empty_tile() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario(Case::EmptyLowLevel, "convince_empty_low_level")?;
    scenario(Case::EmptyCoolingDown, "convince_empty_cooling_down")
}

#[test]
fn convince_refuses_a_funded_cast_at_the_summon_cap() -> TestResult {
    scenario(
        Case::Cap,
        "convince_refuses_a_funded_cast_at_the_summon_cap",
    )
}

#[test]
fn convince_one_mana_short_preserves_creature_and_charge() -> TestResult {
    scenario(
        Case::LowMana,
        "convince_one_mana_short_preserves_creature_and_charge",
    )
}

#[test]
fn convince_reports_cap_before_insufficient_mana() -> TestResult {
    scenario(
        Case::CapLowMana,
        "convince_reports_cap_before_insufficient_mana",
    )
}

#[test]
fn convince_reports_magic_level_before_summon_cap() -> TestResult {
    scenario(
        Case::CapLowMagic,
        "convince_reports_magic_level_before_summon_cap",
    )
}

#[test]
fn convince_refuses_another_players_summon() -> TestResult {
    scenario(Case::Controlled, "convince_refuses_another_players_summon")
}

#[test]
fn convince_from_protection_zone_leaves_creature_unowned() -> TestResult {
    scenario(
        Case::Pz,
        "convince_from_protection_zone_leaves_creature_unowned",
    )
}

#[test]
fn convince_through_projectile_blocker_leaves_creature_unowned() -> TestResult {
    scenario(
        Case::Los,
        "convince_through_projectile_blocker_leaves_creature_unowned",
    )
}

#[test]
fn animate_corpse_tile_creates_owned_skeleton_and_retires_body() -> TestResult {
    scenario(
        Case::Animate,
        "animate_corpse_tile_creates_owned_skeleton_and_retires_body",
    )
}

#[test]
fn animate_without_open_spawn_tile_preserves_corpse_and_charge() -> TestResult {
    scenario(
        Case::Occupied,
        "animate_without_open_spawn_tile_preserves_corpse_and_charge",
    )
}

#[test]
fn animate_unknown_corpse_revision_preserves_corpse_and_charge() -> TestResult {
    scenario(
        Case::MissingRevision,
        "animate_unknown_corpse_revision_preserves_corpse_and_charge",
    )
}

#[test]
fn animate_retires_only_the_top_decayed_corpse() -> TestResult {
    scenario(Case::Stacked, "animate_retires_only_the_top_decayed_corpse")
}

#[test]
fn convince_rejoins_after_lost_reply_and_transfers_once() -> TestResult {
    scenario(
        Case::ConvinceReplay,
        "convince_rejoins_after_lost_reply_and_transfers_once",
    )
}

#[test]
fn animate_rejoins_after_lost_reply_and_retires_corpse_once() -> TestResult {
    scenario(
        Case::AnimateReplay,
        "animate_rejoins_after_lost_reply_and_retires_corpse_once",
    )
}

// Migration 3324: the first body of a Rat (i5964) lies 10 s and cannot be moved, the next (i3994) can.
#[test]
fn animate_refuses_the_fresh_body_of_a_kill_in_memory() -> TestResult {
    scenario(
        Case::FreshKill,
        "animate_refuses_the_fresh_body_of_a_kill_in_memory",
    )
}

#[test]
fn animate_takes_the_aged_body_of_a_kill_in_memory() -> TestResult {
    scenario(
        Case::AgedKill,
        "animate_takes_the_aged_body_of_a_kill_in_memory",
    )
}

fn scenario(case: Case, name: &'static str) -> TestResult {
    scenario_with_client(case, name, false)
}

fn scenario_with_client(case: Case, name: &'static str, client: bool) -> TestResult {
    if std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL").is_err() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async move |admin| run_case(admin, case, client).await).map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| format!("{name} panicked"))??;
    println!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn run_case(admin: String, case: Case, client: bool) -> TestResult {
    let harness = Harness::create_with_admission_seed(
        admin,
        "f_c16c",
        // Only a Character with the progression of the real content settles a kill in memory.
        !matches!(case, Case::FreshKill | Case::AgedKill),
        false,
    )
    .await?;
    super::kill_reward_e2e_fixtures::scenario_thread::with_fixture(harness, async |harness| {
        run_fixture(harness, case, client).await
    })
    .await
}

async fn run_fixture(harness: &Harness, case: Case, client: bool) -> TestResult {
    let level = if case == Case::EmptyLowLevel {
        let mut tx = harness.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        let updated = sqlx::query(
            "UPDATE game_character_progression_state SET level=15 WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(id(41).as_slice())
        .execute(&mut *tx)
        .await?;
        assert_eq!(updated.rows_affected(), 1);
        tx.commit().await?;
        15
    } else {
        50
    };
    let animate = matches!(
        case,
        Case::Animate
            | Case::Occupied
            | Case::MissingRevision
            | Case::Stacked
            | Case::AnimateReplay
            | Case::FreshKill
            | Case::AgedKill
    );
    let from_kill = matches!(case, Case::FreshKill | Case::AgedKill);
    let empty = matches!(
        case,
        Case::EmptyBlackSkull
            | Case::EmptyLowMagic
            | Case::EmptyLowLevel
            | Case::EmptyCoolingDown
            | Case::EmptyEligible
    );
    let replay = matches!(case, Case::ConvinceReplay | Case::AnimateReplay);
    let expected = match case {
        Case::ExactMana
        | Case::Animate
        | Case::Stacked
        | Case::ConvinceReplay
        | Case::AnimateReplay
        | Case::AgedKill => UseDisposition::Committed,
        Case::BlackSkull | Case::EmptyBlackSkull => UseDisposition::NotPossible,
        Case::EmptyEligible => UseDisposition::NoTarget,
        Case::EmptyCoolingDown => UseDisposition::Exhausted,
        Case::MissingRevision
        | Case::LowMana
        | Case::CapLowMagic
        | Case::EmptyLowMagic
        | Case::EmptyLowLevel => UseDisposition::RequirementNotMet,
        Case::Pz => UseDisposition::ProtectionZone,
        Case::Cap
        | Case::CapLowMana
        | Case::Controlled
        | Case::Los
        | Case::Occupied
        | Case::FreshKill => UseDisposition::TargetIllegal,
    };
    let committed = expected == UseDisposition::Committed;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    static CONTENT: OnceLock<Result<(ContentActivationController, NativeEntryContentPin), String>> =
        OnceLock::new();
    let (controller, pin) = CONTENT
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
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let recovery = if replay {
        let source = RecoverySource::start(harness).await?;
        prepare_owned_session(harness).await?;
        Some(source)
    } else {
        prepare_current_session(harness).await?;
        None
    };
    if case == Case::Controlled {
        harness.seed_pvp_target().await?;
        observer::admit(harness).await?;
    }
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let entry_room = pin.qualified_room();
    use crate::map::spell_tiles::tests as terrain;
    let (map, start, target_position) = match case {
        Case::Pz | Case::Los => {
            let (from, to) = if case == Case::Pz { (2, 1) } else { (1, 5) };
            (
                terrain::world(),
                MovementLocalPosition {
                    x: from,
                    y: 0,
                    floor: 7,
                },
                MovementLocalPosition {
                    x: to,
                    y: 0,
                    floor: 7,
                },
            )
        }
        Case::Occupied => (
            terrain::movement_arena::rectangle((100, 100), (101, 100), -7),
            CASTER,
            VICTIM,
        ),
        _ => (terrain::movement_arena::world(), CASTER, VICTIM),
    };
    let cells = map
        .movement_cells(entry_room.movement_cells())
        .map_err(debug)?;
    let room = entry_room
        .bundle_view(
            cells.clone(),
            map.frame_binding_digest(world),
            map.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: start.x,
                y: start.y,
                floor: start.floor,
            },
        )
        .ok_or("bundle utility rune room")?;
    let channel_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let dependencies = Dependencies::with_content_and_capacity(
        channel_pin.clone(),
        entry_room.clone(),
        native.spell_book().clone(),
        8,
    )?;
    let (actor, session) = (dependencies.actor, dependencies.admitted.game_session_id);
    let victim;
    let target_actor;
    let mut decoy = None;
    {
        let mut runtime = dependencies.runtime.lock().await;
        // Keep the selected creature ordinary across the Forge population tick.
        let mut policy = native
            .policies()
            .policies()
            .iter()
            .find(|policy| policy.definition_key == "oteryn:creature.rat")
            .ok_or("target creature policy")?
            .as_ref()
            .clone();
        policy.forge_difficulty = None;

        let target_key = policy.definition_key.clone();
        // Install both actual Skeleton variants from the live manifest.
        let skeletons = native
            .policies()
            .policies()
            .iter()
            .filter(|p| p.display_name.eq_ignore_ascii_case("Skeleton"));
        let mut policies = vec![policy];
        policies.extend(skeletons.map(|p| p.as_ref().clone()));
        assert_eq!(
            policies.len(),
            3,
            "both Skeleton variants must be installed"
        );
        let policies =
            crate::content::creature_policy::CompiledCreaturePolicies::from_active_artifact(
                native.source_digest(),
                policies,
            )
            .map_err(debug)?;
        runtime
            .install_companion_policies(policies)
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
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        runtime
            .realize_native_qualification_spawn(
                channel_pin.clone(),
                &target_key,
                if empty {
                    MovementLocalPosition {
                        y: VICTIM.y + 1,
                        ..VICTIM
                    }
                } else {
                    target_position
                },
            )
            .map_err(debug)?;
        if case == Case::ExactMana {
            let first = runtime.visible_entities().creatures[0].actor;
            runtime
                .realize_native_qualification_spawn_for_source(
                    1,
                    channel_pin,
                    &target_key,
                    MovementLocalPosition {
                        y: VICTIM.y + 1,
                        ..VICTIM
                    },
                )
                .map_err(debug)?;
            let second = runtime
                .visible_entities()
                .creatures
                .into_iter()
                .find(|creature| creature.actor != first)
                .ok_or("second Rat")?;
            assert!(first.actor_local_id() < second.actor.actor_local_id());
            let before = runtime.read_actor_position(second.actor).map_err(debug)?;
            runtime
                .borrow_movement_position()
                .commit_cardinal(before, VICTIM)
                .map_err(debug)?;
            decoy = Some(first);
        }
        let creature = runtime
            .visible_entities()
            .creatures
            .into_iter()
            .find(|creature| Some(creature.actor) != decoy)
            .ok_or("selected target")?;
        target_actor = creature.actor;
        let owned = match case {
            Case::ExactMana => 1,
            Case::Cap | Case::CapLowMana | Case::CapLowMagic => 2,
            _ => 0,
        };
        for x in (102..).take(owned) {
            runtime
                .create_companion(
                    actor,
                    session,
                    "oteryn:creature.rat",
                    MovementLocalPosition { x, ..VICTIM },
                    None,
                    None,
                    0,
                )
                .map_err(debug)?;
        }
        victim = EntityRef {
            identity: creature.actor.placement_identity(),
            generation: creature.generation,
        };
    }
    let mut owner = dependencies.owner(harness, &authority);
    owner.emit = |_, line| {
        eprintln!(
            "utility rune owner: {} {} {:?}",
            line.module, line.event, line.code
        )
    };
    owner.active_generation = Some(active);
    owner.required_capabilities = crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
        &[11, 30], crate::foundation::RuntimeScopeRefV1::channel(world, dependencies.admitted.channel_id),
        1, "policy-1", BUNDLE_WORLD_OFFERED_CAPABILITIES).map_err(debug)?;
    super::quest_world_callbacks_fixtures::scenario::install_rooms(&mut owner, &room, false);
    owner.movement_cells = (&cells).into();
    if let Some(recovery) = &recovery {
        owner.evidence = &recovery.evidence;
    }
    let old_master = if case == Case::Controlled {
        let controller = observer::initialize(&dependencies, &owner).await?;
        let controller_session = GameSessionId::decode(&id(110)).map_err(debug)?;
        let mut runtime = owner.runtime.lock().await;
        let target = runtime.companion_snapshot(target_actor).map_err(debug)?;
        runtime
            .compare_assign_companion(controller, controller_session, &target)
            .map_err(debug)?;
        Some((controller, controller_session))
    } else {
        None
    };
    let rune_target = target_position;
    let wire_victim = {
        let runtime = owner.runtime.lock().await;
        owner
            .wire_position_frame(&runtime)
            .and_then(|frame| frame.project(rune_target))
            .ok_or("project utility-rune victim")?
    };

    let mut admitted = dependencies.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let (current, _) = FreshAdmissionStore::from_root(harness.root.clone())
        .current_session_at(session)
        .await?;
    admitted.item_fence = item_fence_of(current);
    if from_kill {
        bind_progression(&owner, harness, &mut admitted).await?;
    }
    let formula = native.training_formula().ok_or("training formula")?;
    let druid = convert_vocation(formula, &DurableBuildState::default(), "druid").map_err(debug)?;
    assert!(matches!(
        harness
            .root
            .commit_character_build(
                &authority,
                &harness.node,
                current_fence(&owner, session).await?,
                BuildChangeRequest {
                    occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                    cause: BuildCause::VocationChoice,
                    before: DurableBuildState::default(),
                    after: druid.clone(),
                    pruned_stance: None,
                },
                formula
            )
            .await
            .map_err(debug)?,
        BuildCommitOutcome::Committed(_)
    ));
    let magic_level = if matches!(case, Case::CapLowMagic | Case::EmptyLowMagic) {
        4
    } else {
        10
    };
    let trained = DurableBuildState::new(druid.vocation(), (magic_level, 0), druid.skills())
        .map_err(debug)?;
    harness
        .root
        .commit_character_build(
            &authority,
            &harness.node,
            current_fence(&owner, session).await?,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(91)).map_err(debug)?,
                cause: BuildCause::Training,
                before: druid,
                after: trained.clone(),
                pruned_stance: None,
            },
            formula,
        )
        .await
        .map_err(debug)?;
    admitted.continuity.selected_capabilities = if replay {
        owner
            .required_capabilities
            .authenticate_support(CAPS)
            .map_err(debug)?
            .selected()
    } else {
        let selected =
            crate::gameplay_transport::connection::fresh_capability_selection(&owner, CAPS)
                .await
                .ok_or("native rune capability selection")?;
        assert!(selected.contains(cues::CAPABILITY_PRESENTATION_V1));
        selected
    };
    // Fixture data only. Admission, source policy, caster facts and payment below
    // are read by the real current owners, with all normal runtime fences.
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&harness.pool).await?;
    let source_key = if animate {
        "oteryn:item.tibia.i3203"
    } else {
        "oteryn:item.tibia.i3177"
    };
    seed_main_backpack(harness, &[(source_key, 3)]).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(room.frame_binding().digest().as_slice()).execute(&harness.pool).await?;

    harness
        .root
        .initialize_familiar_group(
            &authority,
            &harness.node,
            current_fence(&owner, session).await?,
        )
        .await
        .map_err(debug)?;
    let _clock = (case == Case::EmptyCoolingDown).then(|| owner.freeze_owner_clock_for_test());
    if animate {
        sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,'policy-1')")
            .bind(id(42).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,'policy-1',1,20,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'utility-runes-fixture')")
            .bind(id(42).as_slice()).execute(&harness.pool).await?;
        let address = {
            let mut runtime = owner.runtime.lock().await;
            if case != Case::Occupied && !from_kill {
                let before = runtime.read_actor_position(target_actor).map_err(debug)?;
                runtime
                    .borrow_movement_position()
                    .commit_cardinal(before, MovementLocalPosition { x: 102, ..VICTIM })
                    .map_err(debug)?;
            }
            crate::durability::native_world_items::SpellGroundTarget::for_native_tile_read(
                &room, &runtime, VICTIM,
            )
            .map_err(debug)?
        };
        let revision = if case == Case::MissingRevision {
            "absent-r1"
        } else {
            "definition-r1"
        };
        if !from_kill {
            seed_corpse(harness, &address, 180, 100, revision).await?;
        }
        if case == Case::Stacked {
            seed_corpse(harness, &address, 190, 101, revision).await?;
        }
    }
    {
        let runtime = dependencies.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        assert!(
            states
                .initialize(
                    &runtime,
                    actor,
                    session,
                    CharacterCastFacts {
                        level,
                        max_mana: match case {
                            Case::ExactMana | Case::Cap => RAT_MANA,
                            Case::CapLowMana | Case::LowMana | Case::Pz => RAT_MANA - 1,
                            _ => 2000,
                        },
                        magic_level: u32::from(magic_level),
                        ..crate::gameplay_transport::actor_spell::tests::FACTS
                    },
                    (0, 0),
                    owner.owner_now()
                )
                .is_some()
        );
        assert!(states.load_owned_build(&runtime, actor, session, &trained));
        let state = states
            .get_mut(&runtime, actor, session)
            .ok_or("present caster")?;
        state
            .enable_owned_training(&trained, formula)
            .map_err(debug)?;
        if case == Case::EmptyCoolingDown {
            state.cooldowns.groups.insert(
                "support".into(),
                owner.owner_now().checked_add(1_000_000).map_err(debug)?,
            );
        }
    }

    if matches!(case, Case::BlackSkull | Case::EmptyBlackSkull) {
        sqlx::query(
            "INSERT INTO game_character_pvp_state(character_id,world_id,skull,skull_until)
             VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,2,clock_timestamp()+interval '1 day')",
        )
        .bind(id(41).as_slice())
        .bind(id(42).as_slice())
        .execute(&harness.pool)
        .await?;
    }

    let killed = if from_kill {
        let killed = kill_in_memory(&mut owner, harness, &room, admitted, victim).await?;
        if case == Case::AgedKill {
            age_in_memory(&owner, killed.corpse).await?;
        }
        assert_eq!(
            shown_body(&owner, killed.corpse).await?,
            if case == Case::AgedKill {
                AGED_BODY
            } else {
                FRESH_BODY
            }
        );
        assert_only_in_memory(&owner, harness, killed.corpse).await?;
        // The clock of the stored items had its pass a moment ago, as it has every second.
        owner
            .states
            .spell_states
            .lock()
            .await
            .next_item_deadline_pass_us = u64::MAX / 2;
        Some(killed)
    } else {
        None
    };

    let before = {
        let runtime = owner.runtime.lock().await;
        owner
            .states
            .spell_states
            .lock()
            .await
            .get(&runtime, actor, session)
            .ok_or("caster")?
            .vitals()
    };
    match case {
        Case::ExactMana | Case::Cap => assert_eq!(before.mana, RAT_MANA),
        Case::CapLowMana | Case::LowMana | Case::Pz => assert_eq!(before.mana, RAT_MANA - 1),
        _ => (),
    }
    if client {
        c16c::exercise(&owner, admitted, victim, committed).await?;
        let actual: (i64, i64) = sqlx::query_as(
            "SELECT quantity, (SELECT count(*) FROM game_spell_direct_companion_acquisition_receipts WHERE master_game_session_id=encode($2,'hex')::uuid AND actor_local_id=$3 AND creature_key='oteryn:creature.rat')
             FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
        )
        .bind(id(71).as_slice())
        .bind(session.as_bytes().as_slice())
        .bind(i64::from(target_actor.actor_local_id()))
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(actual, if committed { (2, 1) } else { (3, 0) });
        return Ok(());
    }
    let cue = if committed && !replay {
        let runtime = owner.runtime.lock().await;
        Some(
            owner
                .wire_position_frame(&runtime)
                .and_then(|frame| frame.project(if animate { VICTIM } else { start }))
                .ok_or("project rune appearance")?,
        )
    } else {
        None
    };
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let casting = async {
        let mut source = None;
        let snapshot_sequence = loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::SnapshotChunk {
                for domain in decode_snapshot_chunk(envelope.payload()).map_err(debug)?.1 {
                    if domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY {
                        let inventory =
                            decode_character_inventory(domain.payload).map_err(debug)?;
                        let entry = inventory.entries.first().ok_or("initial rune stack")?;
                        assert_eq!(entry.count.get(), 3);
                        source = Some(entry.handle);
                    }
                }
            }
            if envelope.message_type() == MessageType::SnapshotCommit {
                break envelope.server_sequence();
            }
        };
        let intent = UseIntent {
            target: UseTarget::Item(source.ok_or("rune handle")?),
            use_with: if animate || empty { None } else { Some(victim) },
            use_with_map_item: None,
            use_with_position: if animate || empty {
                Some(SpellTargetPosition {
                    x: wire_victim.x,
                    y: wire_victim.y,
                    floor: wire_victim.floor,
                })
            } else {
                None
            },
        };
        let command_id = admitted.continuity.next_command_id;
        send_use(
            &mut client,
            admitted.continuity.connection_generation,
            command_id,
            &intent,
        )
        .await?;
        let status = if expected == UseDisposition::Rejected {
            CommandStatus::Rejected
        } else {
            CommandStatus::Accepted
        };
        read_use(
            &mut client,
            command_id,
            (!replay).then_some((status, expected)),
            cue,
        )
        .await?;
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>((intent, snapshot_sequence))
    };
    let stop = CancellationToken::new();
    let served = async {
        let served = tokio::time::timeout(
            std::time::Duration::from_secs(60),
            join_two(serving, casting),
        )
        .await;
        stop.cancel();
        served
    };
    let (end, result) = if from_kill {
        // The rune waits until the saver has stored the body.
        let (served, saved) = join_two(served, Box::pin(owner.run_list_saver(&stop))).await;
        let served = served?;
        assert_eq!(saved, RunEnd::Saved);
        served
    } else {
        served.await?
    };
    let (intent, snapshot_sequence) = result?;
    let ConnectionEnd::AdmittedThenDisconnected(retained) = end else {
        return Err(format!("unexpected first connection end: {end:?}").into());
    };
    if replay {
        let original_id = admitted.continuity.next_command_id;
        assert_eq!(retained.continuity.next_command_id, original_id + 1);
        assert_eq!(
            owner
                .lose_control(retained, std::time::Duration::ZERO, None)
                .await,
            ControlLossResult::Recorded
        );
        let token = RecoverySource::token(2)?;
        let successor = owner
            .resume(ResumeAttempt {
                game_session_id: session,
                recovery_material: token.as_bytes(),
                transport: AuthenticatedTransportRefV1::decode(&[2; 16]).map_err(debug)?,
                last_applied_server_sequence: snapshot_sequence,
                supported_capabilities: CAPS,
            })
            .await
            .map_err(debug)?;
        let old = admitted.item_fence.ok_or("original item fence")?;
        let current = successor.item_fence.ok_or("resumed item fence")?;
        assert_eq!(
            current.connection_generation.get(),
            old.connection_generation.get() + 1
        );
        let refused = owner
            .use_rune(
                actor,
                UseCommand {
                    game_session_id: session,
                    command_id: successor.continuity.next_command_id,
                    item_fence: Some(old),
                },
                intent.clone(),
                Some(crate::gameplay_transport::item_view::ItemKey::Instance(id(
                    71,
                ))),
                true,
                false,
            )
            .await
            .ok_or("stale controller refusal")?;
        assert_eq!(refused.disposition, UseDisposition::Rejected);

        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let serving = async {
            let end = serve_admitted(&mut server, successor, &owner, IDLE_LIVENESS).await;
            drop(server);
            end
        };
        let repeating = async {
            send_use(
                &mut client,
                current.connection_generation.get(),
                original_id,
                &intent,
            )
            .await?;
            read_use(
                &mut client,
                original_id,
                Some((CommandStatus::DuplicateReplay, UseDisposition::Committed)),
                None,
            )
            .await?;
            client.shutdown().await?;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (end, result) = tokio::time::timeout(
            std::time::Duration::from_secs(60),
            join_two(serving, repeating),
        )
        .await?;
        result?;
        let ConnectionEnd::AdmittedThenDisconnected(repeated) = end else {
            return Err(format!("unexpected resumed connection end: {end:?}").into());
        };
        assert_eq!(repeated.continuity.next_command_id, original_id + 1);
    }
    let runtime = owner.runtime.lock().await;
    let after = owner
        .states
        .spell_states
        .lock()
        .await
        .get(&runtime, actor, session)
        .ok_or("caster")?
        .vitals();
    assert_eq!(
        after.mana,
        before.mana - if committed && !animate { RAT_MANA } else { 0 }
    );
    let owned = runtime
        .positioned_actor_census()
        .map_err(debug)?
        .iter()
        .filter(|(_, _, s)| s.is_none())
        .filter_map(|(a, _, _)| runtime.companion_snapshot(*a).ok())
        .filter(|s| {
            s.state
                .master
                .is_some_and(|m| m.actor == actor && m.session == session)
        })
        .collect::<Vec<_>>();
    assert_eq!(
        owned.len(),
        usize::from(committed)
            + match case {
                Case::ExactMana => 1,
                Case::Cap | Case::CapLowMana | Case::CapLowMagic => 2,
                _ => 0,
            }
    );
    if animate && committed {
        assert_eq!(
            owned[0].state.policy.definition_key,
            "oteryn:creature.skeleton"
        );
        assert_eq!(owned[0].state.policy.definition_revision, "definition-r1");
        assert_eq!(
            runtime
                .read_actor_position(owned[0].actor)
                .map_err(debug)?
                .position(),
            VICTIM
        );
    }
    if !animate {
        let target = runtime.companion_snapshot(target_actor).map_err(debug)?;
        assert_eq!(
            target
                .state
                .master
                .map(|master| (master.actor, master.session)),
            committed.then_some((actor, session)).or(old_master)
        );
    }
    if let Some(decoy) = decoy {
        assert!(
            runtime
                .companion_snapshot(decoy)
                .map_err(debug)?
                .state
                .master
                .is_none()
        );
    }
    drop(runtime);
    let quantity: i64 = sqlx::query_scalar(
        "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(71).as_slice())
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(quantity, if committed { 2 } else { 3 });
    if let Some(killed) = &killed {
        assert_corpse_item(harness, killed.corpse, !committed).await?;
        let body: String = sqlx::query_scalar(
            "SELECT definition_production_key FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
        )
        .bind(killed.corpse.as_slice())
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(body, if committed { AGED_BODY } else { FRESH_BODY });
        for item in &killed.loot {
            let lifecycle: i16 = sqlx::query_scalar(
                "SELECT lifecycle FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
            )
            .bind(item.as_slice())
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!(lifecycle, if committed { 2 } else { 1 });
        }
    } else if animate {
        assert_corpse(harness, 180, !committed || case == Case::Stacked).await?;
        if case == Case::Stacked {
            assert_corpse(harness, 190, false).await?;
        }
    }
    let receipt_sql = if animate {
        "SELECT actor_local_id, master_actor_local_id, creature_key FROM game_spell_companion_acquisition_receipts
         WHERE master_game_session_id=encode($1,'hex')::uuid"
    } else {
        "SELECT actor_local_id, master_actor_local_id, creature_key FROM game_spell_direct_companion_acquisition_receipts
         WHERE master_game_session_id=encode($1,'hex')::uuid"
    };
    let receipts: Vec<(i64, i64, String)> = sqlx::query_as(receipt_sql)
        .bind(session.as_bytes().as_slice())
        .fetch_all(&harness.pool)
        .await?;
    if committed {
        let (creature, species) = if animate {
            (owned[0].actor, "oteryn:creature.skeleton")
        } else {
            (target_actor, "oteryn:creature.rat")
        };
        assert_eq!(
            receipts,
            [(
                i64::from(creature.actor_local_id()),
                i64::from(actor.actor_local_id()),
                species.into()
            )]
        );
    } else {
        assert!(receipts.is_empty());
    }
    drop(owner);
    drop(authority);
    drop(seal);
    Ok(())
}

async fn send_use(
    peer: &mut tokio::io::DuplexStream,
    generation: u64,
    command_id: u64,
    intent: &UseIntent,
) -> TestResult {
    let payload = encode_item_use_intent(intent).map_err(debug)?;
    let frame = encode_client_command(
        generation,
        &ClientCommandValue {
            command_id,
            command_type: COMMAND_TYPE_USE_INTENT,
            payload: &payload,
        },
    )?;
    peer.write_u32(u32::try_from(frame.len())?).await?;
    peer.write_all(&frame).await?;
    Ok(())
}

async fn read_use(
    peer: &mut tokio::io::DuplexStream,
    command_id: u64,
    expected: Option<(CommandStatus, UseDisposition)>,
    appearance: Option<ActorPosition>,
) -> TestResult {
    let mut got_result = false;
    let mut got_appearance = appearance.is_none();
    while !got_result || !got_appearance {
        let frame = read_frame(peer).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        assert_ne!(envelope.message_type(), MessageType::ProtocolError);
        if envelope.message_type() == MessageType::LivenessProbe {
            let probe = oteryn_protocol_oteryn::decode_liveness_probe(envelope.payload())?;
            let ack = oteryn_protocol_oteryn::encode_liveness_ack(
                envelope.connection_generation(),
                probe,
                envelope.server_sequence(),
            )?;
            peer.write_u32(u32::try_from(ack.len())?).await?;
            peer.write_all(&ack).await?;
        }

        if envelope.message_type() == MessageType::CommandResult {
            assert!(!got_result);
            if let Some((status, disposition)) = expected {
                let result = decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(result.command_id, command_id);
                assert_eq!(
                    result.status,
                    status,
                    "answer {:?}",
                    decode_use_result(result.payload)
                );
                assert_eq!(
                    decode_use_result(result.payload).map_err(debug)?,
                    disposition
                );
            }
            got_result = true;
        }
        if let Some(wanted) = appearance
            && envelope.message_type() == MessageType::StateDelta
        {
            let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
            if delta.domain_id == cues::STATE_DOMAIN_WORLD_PRESENTATION {
                for event in cues::decode_presentation_batch(delta.payload).map_err(debug)? {
                    if let cues::PresentationEventKind::MagicEffect {
                        position,
                        effect_id: 13,
                        ..
                    } = event.kind
                    {
                        assert!(!got_appearance);
                        assert_eq!(position, wanted);
                        got_appearance = true;
                    }
                }
            }
        }
    }
    Ok(())
}

const FRESH_BODY: &str = "oteryn:item.tibia.i5964";
const AGED_BODY: &str = "oteryn:item.tibia.i3994";

struct Killed {
    corpse: [u8; 16],
    loot: Vec<[u8; 16]>,
}

/// The real progression binding, at the level that the rune asks for.
async fn bind_progression(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    admitted: &mut AdmittedSession,
) -> TestResult {
    owner.admit_progression_session(admitted).await;
    assert_eq!(admitted.first_entry, FirstEntryOutcome::Positioned);
    assert!(
        owner
            .progression_binding(admitted.game_session_id)
            .is_some()
    );
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let updated = sqlx::query(
        "UPDATE game_character_progression_state SET level=50,total_experience=1847300 WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .execute(&mut *tx)
    .await?;
    assert_eq!(updated.rows_affected(), 1);
    tx.commit().await?;
    Ok(())
}

/// The player kills the Rat with normal swings while the background save is on.
async fn kill_in_memory(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    room: &crate::content::QualifiedNativeEntryRoom,
    player: AdmittedSession,
    victim: EntityRef,
) -> TestResult<Killed> {
    let session = player.game_session_id;
    let actor = player.runtime_actor.ok_or("fighting actor")?;
    owner
        .open_list(true)
        .await
        .ok_or("one list for one Channel")?;
    {
        let runtime = owner.runtime.lock().await;
        assert_eq!(
            owner.states.attack.lock().await.set_target(
                &runtime,
                Some(room),
                actor,
                session,
                owner.owner_now(),
                Some(victim),
                1,
            ),
            AttackIntentDisposition::Ok
        );
    }
    let mut swings = 0;
    loop {
        owner.refresh_attack_weapon(actor, session).await;
        owner.drain_auto_attacks().await;
        if owner
            .states
            .attack
            .lock()
            .await
            .kills()
            .has_session(session)
        {
            break;
        }
        swings += 1;
        assert!(swings < 64, "the Rat dies to normal swings");
        owner.clock_origin -= std::time::Duration::from_secs(3);
    }
    let mut drains = 0;
    while owner.drain_kill_rewards(session).await != DrainOutcome::Drained {
        drains += 1;
        assert!(drains < 8, "the kill settles");
        owner.root.maintain_ready_once().await.map_err(debug)?;
    }
    let journal = owner.states.journal.get().ok_or("the list is on")?;
    let held = journal.held_corpses();
    let [body] = held.as_slice() else {
        return Err(format!("one body in memory, not {}", held.len()).into());
    };
    let killed = Killed {
        corpse: body.copy.corpse,
        loot: (body.copy.entries.iter())
            .map(|entry| entry.item.item_instance_id)
            .collect(),
    };
    assert_only_in_memory(owner, h, killed.corpse).await?;
    Ok(killed)
}

async fn assert_only_in_memory(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    corpse: [u8; 16],
) -> TestResult {
    let journal = owner.states.journal.get().ok_or("the list is on")?;
    assert_eq!(journal.held_corpses_len(), 1);
    let stored: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(corpse.as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(stored, 0);
    Ok(())
}

async fn shown_body(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    corpse: [u8; 16],
) -> TestResult<String> {
    let runtime = owner.runtime.lock().await;
    let shown = runtime.visible_corpse_item(corpse).ok_or("the body")?;
    assert_eq!(shown.position, VICTIM);
    Ok(shown.item.production_key)
}

async fn age_in_memory(owner: &ComposedFreshAdmission<'_, '_, '_>, corpse: [u8; 16]) -> TestResult {
    tokio::time::timeout(std::time::Duration::from_secs(30), async {
        loop {
            owner.drain_due_corpses().await;
            if shown_body(owner, corpse).await? != FRESH_BODY {
                return Ok::<_, Box<dyn std::error::Error>>(());
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    })
    .await?
}

async fn assert_corpse(h: &Harness, item: u8, live: bool) -> TestResult {
    assert_corpse_item(h, id(item), live).await
}

async fn assert_corpse_item(h: &Harness, item: [u8; 16], live: bool) -> TestResult {
    let state: (i16, i64, bool) = sqlx::query_as(
        "SELECT i.lifecycle,i.quantity,g.item_instance_id IS NOT NULL
         FROM game_item_instances i LEFT JOIN game_item_ground_locations g USING(item_instance_id)
         WHERE i.item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(item.as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(state, if live { (1, 1, true) } else { (2, 0, false) });
    Ok(())
}

// Crystal 201189f8 data/scripts/runes/animate_dead_rune.lua:4-17 uses
// the top down movable corpse and retires it only after placing a Skeleton.
async fn seed_corpse(
    h: &Harness,
    target: &crate::durability::native_world_items::SpellGroundTarget,
    item: u8,
    ordinal: i64,
    revision: &str,
) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$4,$5,1,1,encode($3,'hex')::uuid)")
        .bind(id(item).as_slice()).bind(id(42).as_slice()).bind(id(item + 1).as_slice()).bind("oteryn:item.tibia.i3994").bind(revision).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_ground_locations(item_instance_id,world_id,channel_id,runtime_scope_ownership_generation,spatial_position,corpse_ref,map_revision,content_revision,native_room_placement_context,stack_ordinal) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,$4,$5,$6,$7,$8,$9)")
        .bind(id(item).as_slice()).bind(id(42).as_slice()).bind(id(43).as_slice()).bind(&target.spatial_position).bind(id(item + 2).as_slice()).bind(&target.map_revision).bind(&target.content_revision).bind(&target.placement_context).bind(ordinal).execute(&mut *tx).await?;
    let wire = corpse_mint_envelope(target, item)?;
    let digest = sha2::Sha256::digest(&wire);
    sqlx::query(
        "INSERT INTO game_item_mint_receipts(death_scope_kind,death_scope_key,death_world_id,
          death_channel_id,death_scope_ownership_generation,death_actor_local_id,
          death_actor_local_generation,loot_table_family,loot_table_production_key,
          loot_table_revision_ref,loot_purpose_key,draw_ordinal,intent_binding,transaction_id,
          event_id,item_instance_id,occurred_at,envelope_sha256,committed_at,
          corpse_top_damage_character_id,materialized_at)
         VALUES(1,game_item_death_scope_key(encode($1,'hex')::uuid,1::smallint,
          encode($2,'hex')::uuid,NULL),encode($1,'hex')::uuid,encode($2,'hex')::uuid,
          1,$3,1,'Item','oteryn:item.tibia.i5964','definition-r1','CORPSE_MATERIALIZATION',
          0,$4,encode($5,'hex')::uuid,encode($6,'hex')::uuid,encode($7,'hex')::uuid,
          1,$8,1,encode($9,'hex')::uuid,
          floor(extract(epoch FROM clock_timestamp())*1000)::bigint-10000)",
    )
    .bind(id(42).as_slice())
    .bind(id(43).as_slice())
    .bind(i64::from(item))
    .bind(vec![1_u8; 33])
    .bind(id(item + 1).as_slice())
    .bind(id(item + 3).as_slice())
    .bind(id(item).as_slice())
    .bind(digest.as_slice())
    .bind(id(41).as_slice())
    .execute(&mut *tx)
    .await?;
    // Refusal diagnostics read the target's real collision provenance. A receipt alone
    // classifies a body as a corpse but cannot qualify current collision flags.
    sqlx::query(
        "INSERT INTO game_item_mint_reservations(death_scope_kind,death_scope_key,death_world_id,
          death_channel_id,death_scope_ownership_generation,death_actor_local_id,
          death_actor_local_generation,loot_table_family,loot_table_production_key,
          loot_table_revision_ref,loot_purpose_key,draw_ordinal,intent_binding,transaction_id,
          event_id,item_instance_id,occurred_at,envelope,fence_scope_ownership_generation,
          fence_holder_node_id,fence_holder_registration_revision,work_units_used,reserved_at,
          type2_schema_revision,type2_pre_activation)
         SELECT death_scope_kind,death_scope_key,death_world_id,death_channel_id,
          death_scope_ownership_generation,death_actor_local_id,death_actor_local_generation,
          loot_table_family,loot_table_production_key,loot_table_revision_ref,loot_purpose_key,
          draw_ordinal,intent_binding,transaction_id,event_id,item_instance_id,occurred_at,$2,
          1,encode($3,'hex')::uuid,1,2,1,1,true
         FROM game_item_mint_receipts WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(item).as_slice())
    .bind(&wire)
    .bind(id(1).as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_item_audit_outbox(event_id,transaction_id,transaction_ordinal,
          transaction_count,event_type_id,schema_revision,retention_profile_id,item_instance_id,
          occurred_at,expires_at,envelope,envelope_sha256,publication_state)
         SELECT event_id,transaction_id,1,1,2,1,'DUR03_ONE_ITEM_DURABLE_AUDIT_RETENTION_V1',
          item_instance_id,occurred_at,occurred_at+7776000000,$2,envelope_sha256,1
         FROM game_item_mint_receipts WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(item).as_slice())
    .bind(&wire)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

fn corpse_mint_envelope(
    target: &crate::durability::native_world_items::SpellGroundTarget,
    item: u8,
) -> TestResult<Vec<u8>> {
    use crate::durability::item_mint_audit::{
        CreatureDeathOccurrenceRefV1, MintEventIdentity, OneItemGroundV1, OneItemMintV1,
        OneItemProvenanceV1, OneItemStateV1, OneItemTypedDefinitionRevisionV1, Type2EventTuple,
        encode_mint_event,
    };
    let world_id = id(42).to_vec();
    let channel_id = id(43).to_vec();
    let definition = OneItemTypedDefinitionRevisionV1 {
        family: "Item".into(),
        production_key: "oteryn:item.tibia.i5964".into(),
        revision_ref: "definition-r1".into(),
    };
    encode_mint_event(
        MintEventIdentity {
            event_id: id(item + 3),
            transaction_id: id(item + 1),
            occurred_at_unix_ms: 1,
            server_build_id: "c16c-fixture",
        },
        OneItemMintV1 {
            after: Some(OneItemStateV1 {
                item_instance_id: id(item).to_vec(),
                world_id: world_id.clone(),
                definition: Some(definition.clone()),
                quantity: 1,
                lifecycle: 1,
                key_number: 0,
            }),
            destination: Some(OneItemGroundV1 {
                world_id: world_id.clone(),
                channel_id: channel_id.clone(),
                spatial_position: target.spatial_position.clone(),
                corpse_ref: id(item + 2).to_vec(),
                map_revision: target.map_revision.clone(),
                content_revision: target.content_revision.clone(),
                native_room_placement_context: target.placement_context.clone(),
                runtime_scope_ownership_generation: 1,
                instance_id: None,
            }),
            source: Some(OneItemProvenanceV1 {
                typed_cause: "loot_mint".into(),
                death_occurrence: Some(CreatureDeathOccurrenceRefV1 {
                    world_id,
                    channel_id,
                    scope_ownership_generation: 1,
                    actor_local_id: u32::from(item),
                    actor_local_generation: 1,
                    instance_id: None,
                }),
                loot_table: Some(definition),
                loot_purpose_key: "CORPSE_MATERIALIZATION".into(),
                draw_ordinal: 0,
                content_revision: target.content_revision.clone(),
                ruleset_revision: "ruleset-1".into(),
                sim_revision: "sim-1".into(),
            }),
            before_semantically_absent: true,
            corpse_container_entry: None,
        },
        Type2EventTuple::V1,
    )
    .map_err(|error| format!("corpse MINT audit: {error:?}").into())
}
