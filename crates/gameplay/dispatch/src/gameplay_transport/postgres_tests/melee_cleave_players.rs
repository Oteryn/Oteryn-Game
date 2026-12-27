//! A worn CLEAVE melee swing hits the player beside a creature target, and reads that
//! player's PvP legality from PostgreSQL with no owner guard held.
//!
//! Geometry: the attacker stands at (2,11), the primary rat at (1,11), the victim on the
//! flank (1,12). The other flank, (1,10), is a protection-zone stair.
use super::appearance_change_postgres_fixtures::observer_visibility_tests as observer;
use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_source};
use super::fixture::{Harness, debug, id, run};
use super::pvp_live_fixtures::wait_for_login_protection_to_expire;
use super::{Dependencies, TestResult, prepare_current_session};

use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::durability::character_progression::{
    ExperienceAwardRequest, ExperienceRewardOccurrence,
};
use crate::foundation::{
    ChannelContentPin, CharacterLease, ExactActorRef, GameSessionId, MovementLocalPosition,
};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::attack::creature_blow::{CreatureBlow, SpellBlow};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::pvp_live::faults::{EquipmentCheckpoint, pause_equipment};
use crate::player_lethal::PlayerHitKind;

use oteryn_gameplay_combat_rules::resolution::MeleeSkill;
use oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence;
use oteryn_protocol_oteryn::attack::{AttackIntentDisposition, FightModes};
use oteryn_protocol_oteryn::pvp_expert::{ExpertFightModes, ExpertMode};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

use std::time::Duration;

const DEADLINE: Duration = Duration::from_secs(30);
const PRIMARY_HEALTH: u32 = 10_000;
const ATTACKER_CHARACTER: u8 = 41;
const VICTIM_CHARACTER: u8 = 101;
const VICTIM_SESSION: u8 = 110;
const FLOOR: i16 = -7;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    Legal,
    Refused,
    Gone,
    Dead,
    Protected,
    /// The master stands two tiles from the player it attacks; its summon stands beside.
    Companion,
    /// The same under optional PvP.
    CompanionRefused,
    /// The summon's spells of the kinds that no armour element names.
    CompanionSpells,
}

struct Fight {
    attacker: (ExactActorRef, GameSessionId),
    victim: (ExactActorRef, GameSessionId),
    rat: ExactActorRef,
}

#[test]
fn melee_cleave_damages_a_legal_player_flank_once_per_swing() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::item_look_fixtures::large_stack(|| scenario(Case::Legal))
}

#[test]
fn melee_cleave_spares_a_player_that_may_not_be_hit() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::item_look_fixtures::large_stack(|| scenario(Case::Refused))
}

#[test]
fn melee_cleave_keeps_the_swing_when_the_player_leaves_during_the_read() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::item_look_fixtures::large_stack(|| scenario(Case::Gone))
}

#[test]
fn melee_cleave_keeps_the_swing_when_the_player_dies_during_the_read() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::item_look_fixtures::large_stack(|| scenario(Case::Dead))
}

#[test]
fn melee_cleave_keeps_the_swing_when_the_player_enters_a_protection_zone_during_the_read()
-> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::item_look_fixtures::large_stack(|| scenario(Case::Protected))
}

#[test]
fn a_summon_hits_the_player_its_master_attacks_and_the_harm_is_the_masters() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::item_look_fixtures::large_stack(|| scenario(Case::Companion))
}

#[test]
fn a_summon_spares_a_player_its_master_may_not_hit() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::item_look_fixtures::large_stack(|| scenario(Case::CompanionRefused))
}

#[test]
fn the_life_drain_of_a_summon_hurts_the_player_its_master_attacks() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::item_look_fixtures::large_stack(|| scenario(Case::CompanionSpells))
}

/// The two-player channel of `pvp_live_fixtures`, plus a sword, a rat and worn cleave.
fn scenario(case: Case) -> TestResult {
    // One mechanic uses one database bootstrap at a time on the owner's shared cluster.
    static CASES: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _case = CASES
        .lock()
        .map_err(|_| "cleave test bootstrap gate poisoned")?;
    run(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "melee_cleave_players", false, false)
            .await?;
        prepare_current_session(&h).await?;
        h.seed_pvp_target().await?;
        observer::admit(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let source = include_bytes!(
            "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
        );
        let (controller, pin) =
            production_generation_with_source(world, "content-1", Some(source.as_slice()))?;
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
            (2, 11, FLOOR),
        );
        // Two players, a rat and spawn admission headroom.
        let mut deps = Dependencies::with_content_and_capacity(
            cp,
            room.clone(),
            native.spell_book().clone(),
            7,
        )?;
        deps.combat_room = Some(room);
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        let mut admitted = deps.admitted;
        let actor = deps.actor;
        let session = admitted.game_session_id;
        owner.admit_progression_session(&mut admitted).await;
        let progression = owner.progression_binding(session).ok_or("progression")?;
        let formula = native.training_formula().ok_or("formula")?;
        let base_build =
            convert_vocation(formula, &DurableBuildState::default(), "druid").map_err(debug)?;
        h.root
            .commit_character_build(
                &authority,
                &h.node,
                current_fence(&owner, session).await?,
                BuildChangeRequest {
                    occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                    cause: BuildCause::VocationChoice,
                    before: DurableBuildState::default(),
                    after: base_build.clone(),
                    pruned_stance: None,
                },
                formula,
            )
            .await
            .map_err(debug)?;
        // A trained sword keeps every drawn hit well above the rat's armor.
        let mut skills = base_build.skills();
        skills[MeleeSkill::Sword.index()] = (40, 0);
        let build = DurableBuildState::new(base_build.vocation(), base_build.magic(), skills)
            .map_err(debug)?;
        h.root
            .commit_character_build(
                &authority,
                &h.node,
                current_fence(&owner, session).await?,
                BuildChangeRequest {
                    occurrence: BuildOccurrence::from_bytes(id(92)).map_err(debug)?,
                    cause: BuildCause::Training,
                    before: base_build,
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
            let mut runtime = deps.runtime.lock().await;
            runtime
                .initialize_first_entry_position(actor)
                .map_err(debug)?;
            runtime
                .bind_attacker_lease(
                    actor,
                    session,
                    CharacterLease::new(
                        crate::foundation::CharacterId::decode(&id(ATTACKER_CHARACTER))
                            .map_err(debug)?,
                        2,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
            let mut states = owner.states.spell_states.lock().await;
            assert!(
                states
                    .initialize(
                        &runtime,
                        actor,
                        session,
                        crate::spell::cast::CharacterCastFacts {
                            // As in `illegal_cleave`: no drawn swing here ends at zero.
                            level: 100,
                            vocation: crate::spell::Vocation::from_key("druid")
                                .ok_or("fixture vocation")?,
                            ..crate::gameplay_transport::actor_spell::tests::FACTS
                        },
                        (0, 0),
                        owner.owner_now()
                    )
                    .is_some()
            );
            assert!(states.load_owned_build(&runtime, actor, session, &build));
            states
                .get_mut(&runtime, actor, session)
                .ok_or("attacker state")?
                .enable_owned_training(&build, formula)
                .map_err(debug)?;
        }
        let victim = observer::initialize(&deps, &owner).await?;
        let victim_session = GameSessionId::decode(&id(VICTIM_SESSION)).map_err(debug)?;
        let mut victim_admitted = admitted;
        victim_admitted.game_session_id = victim_session;
        victim_admitted.runtime_actor = Some(victim);
        owner.admit_progression_session(&mut victim_admitted).await;
        walk(&owner, victim, &[(1, 11), (1, 12)]).await?;

        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1),(encode($2,'hex')::uuid,1)")
            .bind(id(ATTACKER_CHARACTER).as_slice()).bind(id(VICTIM_CHARACTER).as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(pin.identity().server_artifact_digest().as_slice())
            .bind(pin.identity().client_artifact_digest().as_slice())
            .bind(pin.frame_binding().digest().as_slice())
            .execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,'policy-1')")
            .bind(id(42).as_slice()).execute(&h.pool).await?;
        // Optional PvP refuses an unrelated player in the legality read; open PvP allows it.
        let world_type: i16 = if matches!(case, Case::Refused | Case::CompanionRefused) {
            1
        } else {
            2
        };
        sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,'policy-1',$2,8,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'melee-cleave-fixture')")
            .bind(id(42).as_slice()).bind(world_type).execute(&h.pool).await?;

        // Test custody provisioning only: the sword the attack owner reads.
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item','oteryn:item.tibia.i3264','definition-r1',1,1,encode($1,'hex')::uuid)")
            .bind(id(112).as_slice()).bind(id(42).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_character_equipment_slots(character_id,world_id,slot,item_instance_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,6,encode($3,'hex')::uuid,encode($3,'hex')::uuid)")
            .bind(id(ATTACKER_CHARACTER).as_slice()).bind(id(42).as_slice()).bind(id(112).as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;

        wait_for_login_protection_to_expire(&h.pool, session).await?;

        let (rat, rat_entity) = {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .install_companion_policies(native.policies().clone())
                .map_err(debug)?;
            let health = u64::try_from(
                runtime
                    .companion_policy("oteryn:creature.rat")
                    .map_err(debug)?
                    .maximum_health,
            )?;
            runtime
                .realize_activation_spawns(vec![(
                    vec![(1, 11, FLOOR)],
                    60_000,
                    0,
                    "oteryn:creature.rat".into(),
                    health,
                )])
                .map_err(debug)?;
            let visible = runtime.visible_entities();
            let rat = visible.creatures.first().ok_or("rat")?;
            (
                rat.actor,
                EntityRef {
                    identity: rat.actor.placement_identity(),
                    generation: rat.generation,
                },
            )
        };
        assert_eq!(
            owner
                .expert_fight_modes(
                    actor,
                    session,
                    1,
                    ExpertFightModes {
                        modes: FightModes {
                            secure: false,
                            ..FightModes::DEFAULT
                        },
                        expert: ExpertMode::RedFist,
                    },
                )
                .await
                .map_err(debug)?,
            AttackIntentDisposition::Ok
        );
        assert_eq!(
            owner
                .select_attack_target(actor, session, 2, Some(rat_entity))
                .await,
            AttackIntentDisposition::Ok
        );
        {
            // The installed value a worn CLEAVE_PERCENT 100 item projects.
            let runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            states
                .get_mut(&runtime, actor, session)
                .ok_or("attacker state")?
                .install_equipped_offence(EquippedOffence {
                    cleave: 10_000,
                    ..Default::default()
                });
        }
        let fight = Fight {
            attacker: (actor, session),
            victim: (victim, victim_session),
            rat,
        };
        let result = match case {
            Case::Legal => legal_cleave(&h, &owner, &fight).await,
            Case::Companion | Case::CompanionRefused | Case::CompanionSpells => {
                owner.clock_origin -= Duration::from_secs(10);
                summon_attacks(&h, &mut owner, &fight, case).await
            }
            _ => spared_cleave(&h, &owner, &fight, case).await,
        };
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        result?;
        println!("POSTGRES_CASE_COMPLETED melee_cleave_players");
        Ok(())
    })
}

/// Cardinal steps of a player; the carrier position owner does not test occupancy.
async fn walk(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    path: &[(i32, i32)],
) -> TestResult {
    let mut runtime = owner.runtime.lock().await;
    for &(x, y) in path {
        let before = runtime.read_actor_position(actor).map_err(debug)?;
        runtime
            .borrow_movement_position()
            .commit_cardinal(before, MovementLocalPosition { x, y, floor: FLOOR })
            .map_err(debug)?;
    }
    Ok(())
}

async fn victim_health(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    (actor, session): (ExactActorRef, GameSessionId),
) -> TestResult<u32> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    Ok(states
        .get(&runtime, actor, session)
        .ok_or("victim state")?
        .vitals()
        .health)
}

/// Committed PvP hits, one row for each swing and victim.
async fn harm_rows(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_character_pvp_harm
          WHERE attacker=encode($1,'hex')::uuid AND victim=encode($2,'hex')::uuid",
    )
    .bind(id(ATTACKER_CHARACTER).as_slice())
    .bind(id(VICTIM_CHARACTER).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

async fn restore_primary(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    rat: ExactActorRef,
) -> TestResult {
    owner
        .runtime
        .lock()
        .await
        .set_test_creature_health(rat, i64::from(PRIMARY_HEALTH))
        .map_err(debug)?;
    Ok(())
}

async fn primary_damaged(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    rat: ExactActorRef,
) -> TestResult<bool> {
    let health = owner
        .runtime
        .lock()
        .await
        .live_creature_health(rat)
        .ok_or("primary health")?;
    Ok(health < u64::from(PRIMARY_HEALTH))
}

async fn legal_cleave(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    fight: &Fight,
) -> TestResult {
    let (actor, session) = fight.attacker;
    let mut at = owner.owner_now();
    // A player may block a single swing to zero, so allow a few swings.
    for _ in 0..8 {
        restore_primary(owner, fight.rat).await?;
        let before = victim_health(owner, fight.victim).await?;
        let rows = harm_rows(h).await?;
        owner.refresh_attack_weapon_at(actor, session, at).await;
        owner.drain_auto_attacks_at(at).await;
        let after = victim_health(owner, fight.victim).await?;
        let added = harm_rows(h).await? - rows;
        assert!(added <= 1, "one swing committed {added} hits on the flank");
        if added == 1 && after < before {
            assert!(
                primary_damaged(owner, fight.rat).await?,
                "the cleave hit the flank without the primary"
            );
            // The same instant owns no second swing and no queued hit.
            restore_primary(owner, fight.rat).await?;
            owner.drain_auto_attacks_at(at).await;
            assert!(!primary_damaged(owner, fight.rat).await?);
            assert_eq!(victim_health(owner, fight.victim).await?, after);
            assert_eq!(harm_rows(h).await?, rows + 1);
            assert_eq!(owner.states.attack.lock().await.pending_pvp_count(), 0);
            return Ok(());
        }
        assert_eq!(after, before, "flank damage without a committed hit");
        at = at.checked_add(2_000_000).map_err(debug)?;
    }
    Err("the legal player flank never received a cleave".into())
}

/// Hold the swing inside the flank's legality read, change the victim there, and prove
/// that this very swing still damages the primary and never the victim.
async fn spared_cleave(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    fight: &Fight,
    case: Case,
) -> TestResult {
    let (actor, session) = fight.attacker;
    let (victim, victim_session) = fight.victim;
    let before = victim_health(owner, fight.victim).await?;
    restore_primary(owner, fight.rat).await?;
    let at = owner.owner_now();
    owner.refresh_attack_weapon_at(actor, session, at).await;
    let (arrived, resume) = pause_equipment(EquipmentCheckpoint::PreSwing);
    let change = async {
        tokio::time::timeout(DEADLINE, arrived).await??;
        assert!(
            owner.runtime.try_lock().is_ok()
                && owner.states.spell_states.try_lock().is_ok()
                && owner.door.try_lock().is_ok()
                && owner.states.attack.try_lock().is_ok(),
            "the cleave legality read holds an owner guard",
        );
        match case {
            Case::Gone => {
                owner
                    .runtime
                    .lock()
                    .await
                    .remove_terminal_session(victim_session, victim)
                    .map_err(debug)?;
            }
            Case::Dead => {
                let mut runtime = owner.runtime.lock().await;
                let mut states = owner.states.spell_states.lock().await;
                crate::ability::creature_bite::CreatureBiteVitals::apply_creature_damage(
                    &mut *states,
                    &mut runtime,
                    victim,
                    victim_session,
                    u32::MAX,
                    crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                        owner.owner_now().get(),
                    ),
                )
                .ok_or("victim death")?;
                assert!(states.is_dead(victim));
            }
            // Around the rat to the other flank, which is the protection zone.
            Case::Protected => walk(owner, victim, &[(2, 12), (2, 11), (2, 10), (1, 10)]).await?,
            Case::Refused
            | Case::Legal
            | Case::Companion
            | Case::CompanionRefused
            | Case::CompanionSpells => {}
        }
        resume
            .send(())
            .map_err(|_| "attack dropped the checkpoint")?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let drain = async {
        owner.drain_auto_attacks_at(at).await;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    tokio::time::timeout(DEADLINE, async { tokio::try_join!(drain, change) }).await??;
    assert!(
        primary_damaged(owner, fight.rat).await?,
        "the swing was lost with its cleave victim"
    );
    assert_eq!(harm_rows(h).await?, 0, "a spared player was harmed");
    assert_eq!(owner.states.attack.lock().await.pending_pvp_count(), 0);
    if matches!(case, Case::Refused | Case::Protected) {
        assert_eq!(victim_health(owner, fight.victim).await?, before);
    }
    // The swing was spent once: the same instant replays nothing.
    restore_primary(owner, fight.rat).await?;
    owner.drain_auto_attacks_at(at).await;
    assert!(!primary_damaged(owner, fight.rat).await?);
    assert_eq!(harm_rows(h).await?, 0);
    Ok(())
}

/// The master cannot reach the player with its own sword, so every hit is the summon's.
async fn summon_attacks(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    fight: &Fight,
    case: Case,
) -> TestResult {
    let legal = case != Case::CompanionRefused;
    let (master, session) = fight.attacker;
    walk(owner, master, &[(3, 11)]).await?;
    let entity = EntityRef {
        identity: fight.victim.0.placement_identity(),
        generation: fight.victim.0.actor_local_generation(),
    };
    let chosen = if legal {
        owner
            .select_attack_target(master, session, 3, Some(entity))
            .await
    } else {
        // The choice itself would be refused; hold the target as if it had been legal then.
        let runtime = owner.runtime.lock().await;
        owner.states.attack.lock().await.set_target(
            &runtime,
            owner.rooms().gate_attack_target(),
            master,
            session,
            owner.owner_now(),
            Some(entity),
            3,
        )
    };
    assert_eq!(chosen, AttackIntentDisposition::Ok);
    let summon = {
        let mut runtime = owner.runtime.lock().await;
        let beside = MovementLocalPosition {
            x: 2,
            y: 11,
            floor: FLOOR,
        };
        let summon = runtime
            .create_companion(
                master,
                session,
                "oteryn:creature.rat",
                beside,
                None,
                None,
                0,
            )
            .map_err(debug)?;
        for creature in [summon, fight.rat] {
            runtime
                .set_test_creature_health(creature, i64::from(PRIMARY_HEALTH))
                .map_err(debug)?;
        }
        summon
    };
    if case == Case::CompanionSpells {
        return summon_spells_hurt(h, owner, fight, summon).await;
    }
    let mut asked = false;
    for _ in 0..30 {
        owner.clock_origin -= Duration::from_secs(1);
        owner.drain_monster_melee().await;
        let queued = owner.states.attack.lock().await.pending_pvp_count();
        asked |= queued > 0;
        let rows = harm_rows(h).await?;
        let before = victim_health(owner, fight.victim).await?;
        owner.drain_auto_attacks_at(owner.owner_now()).await;
        assert_eq!(owner.states.attack.lock().await.pending_pvp_count(), 0);
        let added = harm_rows(h).await? - rows;
        assert!(
            added <= i64::try_from(queued)?,
            "{queued} queued hits made {added} rows"
        );
        if !legal {
            assert_eq!(added, 0, "optional PvP spares the player");
            continue;
        }
        if added > 0 && victim_health(owner, fight.victim).await? < before {
            let runtime = owner.runtime.lock().await;
            assert!(runtime.live_creature_health(summon).is_some());
            assert_eq!(
                owner
                    .states
                    .attack
                    .lock()
                    .await
                    .held_target(master, session),
                Some(fight.victim.0),
                "the hit of a summon leaves its master's target"
            );
            return Ok(());
        }
    }
    if legal {
        return Err("the summon never hit its master's target".into());
    }
    assert!(asked, "the summon never tried to hit");
    Ok(())
}

/// Every kind takes health and is one harm of the master.
async fn summon_spells_hurt(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    fight: &Fight,
    summon: ExactActorRef,
) -> TestResult {
    for (sequence, kind) in [
        (1, PlayerHitKind::Fire),
        (2, PlayerHitKind::LifeDrain),
        (3, PlayerHitKind::Drowning),
        (4, PlayerHitKind::Undefined),
    ] {
        owner.clock_origin -= Duration::from_secs(2);
        let blow = CreatureBlow {
            attacker: summon,
            sequence,
            entry: 0,
            damage: 20,
            spell: Some(SpellBlow {
                kind: Some(kind),
                armor: false,
                range: 3,
            }),
        };
        {
            let runtime = owner.runtime.lock().await;
            owner
                .states
                .attack
                .lock()
                .await
                .queue_companion_hit(&runtime, (&blow, &[]), fight.attacker, fight.victim.0)
                .ok_or("the hit was not queued")?;
        }
        let rows = harm_rows(h).await?;
        let before = victim_health(owner, fight.victim).await?;
        owner.drain_auto_attacks_at(owner.owner_now()).await;
        assert_eq!(owner.states.attack.lock().await.pending_pvp_count(), 0);
        let after = victim_health(owner, fight.victim).await?;
        assert!(after < before, "{kind:?} took no health: {before} {after}");
        assert_eq!(harm_rows(h).await?, rows + 1, "{kind:?}");
    }
    Ok(())
}
