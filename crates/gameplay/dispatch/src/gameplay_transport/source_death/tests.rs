//! Every registered death event of the embedded profiles through the real queue step.
use super::{
    SoulWarAction, SourceDeathHold, finish_without_corpse, next_owned_death_event,
    source_death_held,
};
use crate::combat::CapturedRewardPrincipal;
use crate::content::bosses::activity_template::PinnedActivitySourceRoom;
use crate::content::native_gameplay::{
    CallbackNativePolicyFixture, callback_native_policy_fixture_at,
};
use crate::foundation::{
    ChannelContentPin, ChannelId, ChannelRuntimeV1, CharacterId, CharacterLease, CommandId,
    CommandRef, ExactActorRef, GameSessionId, MovementLocalPosition, NativeSummonAdmissionSpec,
    NodeId, OwnerDamageCommand, WorldId,
};
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
use crate::gameplay_transport::attack::ChannelAttackStates;
use oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathSeal;
use std::error::Error;

/// Events with a ported handler, by creature.
const OWNED: &[(&str, &[&str])] = &[
    ("BakragoreMechanicsDeath", &["bakragore"]),
    ("ChagorzMechanicsDeath", &["chagorz"]),
    ("CorruptedSoul", &["corrupted_soul"]),
    (
        "GreedMonsterDeath",
        &[
            "greedbeast",
            "powerful_soul",
            "soulsnatcher",
            "strong_soul",
            "weak_soul",
        ],
    ),
    ("HeartBossDeath", &["outburst"]),
    (
        "MegalomaniaDeath",
        &["goshnar_s_megalomania_blue", "goshnar_s_megalomania_green"],
    ),
    ("MinionGazDeath", &["minion_of_gaz_haragoth"]),
    ("NecromanticFocusDeath", &["necromantic_focus"]),
    ("SoulCageDeath", &["soul_cage"]),
    ("SoulSphereDeath", &["soul_sphere"]),
    ("SoulWarAspectOfPowerDeath", &["aspect_of_power"]),
    (
        "SoulWarBossesDeath",
        &[
            "goshnar_s_cruelty",
            "goshnar_s_greed",
            "goshnar_s_hatred",
            "goshnar_s_malice",
            "goshnar_s_spite",
        ],
    ),
    ("VemiathMechanicsDeath", &["vemiath"]),
    ("paleWormDeath", &["the_pale_worm"]),
];

/// Registered events without a ported handler: acknowledged, logged and passed.
/// A port moves its row to `OWNED` and adds the arm in `has_source_death_owner`.
const UNPORTED: &[(&str, &[&str])] = &[
    (
        "AscendantBossesDeath",
        &[
            "mazoran",
            "plagirath",
            "ragiaz",
            "razzagorn",
            "shulgrax",
            "zamulosh",
        ],
    ),
    ("BoneCapsule", &["bone_capsule"]),
    ("ChargedAnomalyDeath", &["charged_anomaly"]),
    ("ChargingOutDeath", &["charging_outburst"]),
    ("DisgustingOozeDeath", &["disgusting_ooze"]),
    (
        "ForgottenKnowledgeBossDeath",
        &[
            "lady_tenebris",
            "soul_of_dragonking_zyrtarch",
            "the_blazing_time_guardian",
            "the_enraged_thorn_knight",
            "the_freezing_time_guardian",
            "the_time_guardian",
        ],
    ),
    ("HazardousPhantomDeath", &["hazardous_phantom"]),
    (
        "HeartBossDeath",
        &[
            "anomaly",
            "eradicator",
            "eradicator2",
            "realityquake",
            "rupture",
            "world_devourer",
        ],
    ),
    (
        "HeartMinionDeath",
        &[
            "charged_disruption",
            "damage_resonance",
            "disruption",
            "frenzy",
            "overcharged_disruption",
            "the_destruction",
            "the_hunger",
            "the_rage",
        ],
    ),
    (
        "MirroredNightmareBossAccess",
        &[
            "druid_s_apparition",
            "knight_s_apparition",
            "monk_s_apparition",
            "paladin_s_apparition",
            "sorcerer_s_apparition",
        ],
    ),
    ("PossessedTree", &["possessed_tree"]),
    ("RathletonBossDeath", &["professor_maxxen"]),
    (
        "ThornKnightDeath",
        &["mounted_thorn_knight", "the_shielded_thorn_knight"],
    ),
];

fn id(value: u8) -> [u8; 16] {
    [value, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, value]
}

fn debug(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

fn expected(rows: &[(&str, &[&str])]) -> Vec<String> {
    let mut labels: Vec<String> = rows
        .iter()
        .flat_map(|(event, creatures)| {
            creatures
                .iter()
                .map(move |creature| format!("{event} oteryn:creature.{creature}"))
        })
        .collect();
    labels.sort();
    labels
}

fn native_policies() -> Result<CallbackNativePolicyFixture, String> {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../content/spells.manifest.json");
    callback_native_policy_fixture_at(&manifest).map_err(debug)
}

fn channel(
    native: &CallbackNativePolicyFixture,
    capacity: usize,
) -> Result<ChannelRuntimeV1, String> {
    let world = WorldId::decode(&id(1)).map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        world,
        1,
        native.source_digest(),
        [4; 32],
        [5; 32],
        [6; 32],
        (33_000, 32_000, 7),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        ChannelId::decode(&id(2)).map_err(debug)?,
        NodeId::decode(&id(3)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        capacity,
        pin,
    )
    .map_err(debug)?;
    runtime
        .install_companion_policies(native.policies().clone())
        .map_err(debug)?;
    Ok(runtime)
}

fn cell(x: i32) -> MovementLocalPosition {
    MovementLocalPosition {
        x,
        y: 32_000,
        floor: 7,
    }
}

fn admit(
    runtime: &mut ChannelRuntimeV1,
    x: i32,
    key: &str,
    health: i64,
) -> Result<ExactActorRef, String> {
    let actor = runtime
        .admit_pinned_monster_lab_creature(cell(x), key, health)
        .map_err(debug)?;
    runtime.install_creature_policy(actor, key).map_err(debug)?;
    Ok(actor)
}

/// A lethal hit without an attacker: nobody has credit for the kill.
fn kill(
    runtime: &mut ChannelRuntimeV1,
    actor: ExactActorRef,
    key: &str,
    damage: i64,
) -> Result<(), String> {
    let hit = runtime
        .borrow_exact_actor_commit_at_us(200_000)
        .commit_damage(
            actor,
            OwnerDamageCommand {
                target: key.as_bytes(),
                occurrence: b"registered-death",
                binding: b"registered-death\0current",
                damage,
            },
        )
        .map_err(debug)?;
    assert_eq!(hit.health_after, 0, "{key} dies of the hit");
    Ok(())
}

/// A present player with a bound lease, which can have credit for a kill.
fn player(runtime: &mut ChannelRuntimeV1) -> Result<CapturedRewardPrincipal, String> {
    let session = GameSessionId::decode(&id(4)).map_err(debug)?;
    let character = CharacterId::decode(&id(5)).map_err(debug)?;
    let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
    let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_first_entry_position(actor)
        .map_err(debug)?;
    let lease = CharacterLease::new(character, 1).map_err(debug)?;
    runtime
        .bind_attacker_lease(actor, session, lease)
        .map_err(debug)?;
    Ok(CapturedRewardPrincipal {
        character,
        lease_generation: 1,
        session,
        actor,
    })
}

/// A lethal hit of `killer`, whose kill is not recorded.
fn kill_for(
    runtime: &mut ChannelRuntimeV1,
    killer: CapturedRewardPrincipal,
    actor: ExactActorRef,
    key: &str,
    damage: i64,
) -> Result<(), String> {
    let command = CommandRef::new(killer.session, CommandId::new(1).map_err(debug)?);
    let hit = runtime
        .borrow_exact_actor_commit_at_us(200_000)
        .commit_damage_for_bound_attacker(
            actor,
            killer.actor,
            command,
            0,
            OwnerDamageCommand {
                target: key.as_bytes(),
                occurrence: b"credited-death",
                binding: b"credited-death",
                damage,
            },
        )
        .map_err(debug)?;
    assert_eq!(hit.health_after, 0, "{key} dies of the hit");
    Ok(())
}

/// The projection that `record_creature_kill` makes before it admits a reward.
fn project(runtime: &mut ChannelRuntimeV1, actor: ExactActorRef) -> Result<(), String> {
    crate::combat::project_fixed_one_creature_death(&mut runtime.borrow_combat_death(), actor)
        .map(|_| ())
        .map_err(debug)
}

/// The head of the death queue, which must be `actor`.
fn begin_death(
    runtime: &mut ChannelRuntimeV1,
    actor: ExactActorRef,
) -> Result<SourceCreatureDeathSeal, String> {
    let notice = runtime
        .next_source_creature_death()
        .map_err(debug)?
        .ok_or("a registered death is missing from the queue")?;
    let begin = runtime
        .begin_source_creature_death(&notice)
        .map_err(debug)?;
    assert_eq!(
        begin.actor(),
        actor,
        "{} is the next death in order",
        begin.definition_key()
    );
    Ok(begin)
}

/// The native policies need a larger stack than a test thread has.
fn run(case: fn() -> Result<(), String>) -> Result<(), Box<dyn Error>> {
    std::thread::Builder::new()
        .name("registered-death-events".into())
        .stack_size(64 << 20)
        .spawn(case)?
        .join()
        .map_err(|_| "the registered death case panicked")??;
    Ok(())
}

#[test]
fn every_registered_death_event_has_an_owner_or_passes_the_death_queue()
-> Result<(), Box<dyn Error>> {
    run(walk_registered_death_events)
}

#[test]
fn a_death_without_a_corpse_owner_does_not_hold_the_next_death() -> Result<(), Box<dyn Error>> {
    run(finish_deaths_without_a_corpse_owner)
}

#[test]
fn an_owned_event_outside_its_boss_room_does_not_hold_the_next_death() -> Result<(), Box<dyn Error>>
{
    run(pass_owned_events_outside_their_room)
}

#[test]
fn a_held_heart_event_is_reported_once_per_death() -> Result<(), Box<dyn Error>> {
    run(report_a_held_heart_event_once)
}

#[test]
fn a_credited_death_holds_the_queue_only_until_its_kill_is_recorded() -> Result<(), Box<dyn Error>>
{
    run(hold_a_credited_death_until_its_record)
}

#[test]
fn a_soul_war_event_waits_only_for_the_kill_record() -> Result<(), Box<dyn Error>> {
    run(hold_a_soul_war_event_until_the_record)
}

fn report_a_held_heart_event_once() -> Result<(), String> {
    const OUTBURST: &str = "oteryn:creature.outburst";
    const EVENT: &str = "HeartBossDeath";
    let native = native_policies()?;
    let mut runtime = channel(&native, 3)?;
    let mut states = ChannelSpellStates::default();
    let health = runtime
        .companion_policy(OUTBURST)
        .map_err(debug)?
        .maximum_health;
    let first = admit(&mut runtime, 33_000, OUTBURST, health)?;
    let second = admit(&mut runtime, 33_001, OUTBURST, health)?;
    kill(&mut runtime, first, OUTBURST, health)?;
    kill(&mut runtime, second, OUTBURST, health)?;
    for actor in [first, second] {
        let begin = begin_death(&mut runtime, actor)?;
        // The event keeps its place on every tick, and only the first tick reports it.
        for reported in [true, false, false] {
            let index = next_owned_death_event(&mut runtime, &begin, |_| false)
                .map_err(|()| "the queue step was refused")?
                .ok_or("the heart event has an owner")?;
            assert_eq!(begin.events()[index].name(), EVENT);
            assert_eq!(
                source_death_held(&mut states, &begin, EVENT, "source_context_absent"),
                reported
            );
        }
        while let Some(index) = next_owned_death_event(&mut runtime, &begin, |_| false)
            .map_err(|()| "the queue step was refused")?
        {
            runtime
                .acknowledge_source_creature_death_event(&begin, &begin.events()[index])
                .map_err(debug)?;
        }
        runtime
            .finish_source_creature_death_task(&begin)
            .map_err(debug)?;
    }
    Ok(())
}

fn hold_a_credited_death_until_its_record() -> Result<(), String> {
    const DEMON: &str = "oteryn:creature.demon";
    let native = native_policies()?;
    let mut runtime = channel(&native, 4)?;
    let mut states = ChannelSpellStates::default();
    let killer = player(&mut runtime)?;
    let health = runtime
        .companion_policy(DEMON)
        .map_err(debug)?
        .maximum_health;
    let credited = admit(&mut runtime, 33_001, DEMON, health)?;
    let last = admit(&mut runtime, 33_002, DEMON, health)?;
    kill_for(&mut runtime, killer, credited, DEMON, health)?;
    kill(&mut runtime, last, DEMON, health)?;

    let finish = ChannelRuntimeV1::finish_source_creature_death_task;
    let begin = begin_death(&mut runtime, credited)?;
    assert!(begin.has_reward_damage_credit());
    // A reflection kill is recorded by a later pass: it waits without a report.
    states
        .equipment_reflection_kills
        .push((credited, killer, 200));
    assert!(!source_death_held(
        &mut states,
        &begin,
        "-",
        "kill_record_absent"
    ));
    states.equipment_reflection_kills.clear();
    // Without a record the reward can still come, so the death stays and is reported once.
    for reported in [true, false] {
        assert!(
            finish_without_corpse(&mut runtime, &begin, finish)
                .map_err(|()| "the credited death was refused")?
                .is_none()
        );
        assert_eq!(
            source_death_held(&mut states, &begin, "-", "kill_record_absent"),
            reported
        );
    }
    assert!(!runtime.retains_corpse_projection(credited));

    // The record ended without a queued drop: this death finishes and the next one settles.
    project(&mut runtime, credited)?;
    let completed = finish_without_corpse(&mut runtime, &begin, finish)
        .map_err(|()| "the recorded death was refused")?
        .ok_or("the recorded death keeps the queue")?;
    assert_eq!(completed.actor(), credited);
    let begin = begin_death(&mut runtime, last)?;
    finish_without_corpse(&mut runtime, &begin, finish)
        .map_err(|()| "the later death was refused")?
        .ok_or("the later death keeps the queue")?;
    assert!(
        runtime
            .next_source_creature_death()
            .map_err(debug)?
            .is_none(),
        "the whole queue settles"
    );
    Ok(())
}

fn hold_a_soul_war_event_until_the_record() -> Result<(), String> {
    const SPITE: &str = "oteryn:creature.goshnar_s_spite";
    let native = native_policies()?;
    let mut runtime = channel(&native, 3)?;
    let killer = player(&mut runtime)?;
    let health = runtime
        .companion_policy(SPITE)
        .map_err(debug)?
        .maximum_health;
    let boss = admit(&mut runtime, 33_001, SPITE, health)?;
    kill_for(&mut runtime, killer, boss, SPITE, health)?;
    let begin = begin_death(&mut runtime, boss)?;
    let index = begin
        .events()
        .iter()
        .position(|event| event.name() == "SoulWarBossesDeath")
        .ok_or("the boss has no Soul War event")?;
    let attack = ChannelAttackStates::default();
    assert_eq!(
        SoulWarAction::capture(&runtime, &attack, &begin, index, 200_000),
        Err(SourceDeathHold(Some("kill_record_absent")))
    );
    project(&mut runtime, boss)?;
    assert!(matches!(
        SoulWarAction::capture(&runtime, &attack, &begin, index, 200_000),
        Ok(Some(_))
    ));
    Ok(())
}

fn finish_deaths_without_a_corpse_owner() -> Result<(), String> {
    const DEMON: &str = "oteryn:creature.demon";
    const MURCION: &str = "oteryn:creature.murcion";
    let native = native_policies()?;
    let mut runtime = channel(&native, 5)?;
    let health = |runtime: &ChannelRuntimeV1, key: &str| {
        runtime
            .companion_policy(key)
            .map(|policy| policy.maximum_health)
            .map_err(debug)
    };
    let demon_health = health(&runtime, DEMON)?;
    let murcion_health = health(&runtime, MURCION)?;
    let demon = admit(&mut runtime, 33_000, DEMON, demon_health)?;
    let master = admit(&mut runtime, 33_002, MURCION, murcion_health)?;
    let spec = NativeSummonAdmissionSpec::qualified(
        MURCION,
        DEMON,
        demon_health,
        0,
        1,
        1,
        native.source_digest(),
    )
    .map_err(debug)?;
    let stamp = runtime.issue_owner_work().map_err(debug)?;
    let summon = runtime
        .admit_current_native_summon(stamp, master, &spec, cell(33_003))
        .map_err(debug)?;
    runtime
        .install_creature_policy(summon, DEMON)
        .map_err(debug)?;
    let last = admit(&mut runtime, 33_005, DEMON, demon_health)?;
    kill(&mut runtime, demon, DEMON, demon_health)?;
    kill(&mut runtime, summon, DEMON, demon_health)?;
    kill(&mut runtime, master, MURCION, murcion_health)?;
    kill(&mut runtime, last, DEMON, demon_health)?;

    // No corpse key: projected, finished and unpinned, so the queue moves on.
    let begin = begin_death(&mut runtime, demon)?;
    assert_eq!(begin.uncredited_corpse_item_key(), None);
    assert!(!runtime.retains_corpse_projection(demon));
    let completed = finish_without_corpse(
        &mut runtime,
        &begin,
        ChannelRuntimeV1::finish_source_creature_death_task,
    )
    .map_err(|()| "the uncredited death was refused")?
    .ok_or("the uncredited death has no corpse owner")?;
    assert_eq!(completed.actor(), demon);
    assert!(runtime.retains_corpse_projection(demon));
    assert!(!runtime.corpse_projection_pinned(demon));

    // A summon never has a projection.
    let begin = begin_death(&mut runtime, summon)?;
    let completed = finish_without_corpse(
        &mut runtime,
        &begin,
        ChannelRuntimeV1::finish_source_creature_death_task,
    )
    .map_err(|()| "the summon death was refused")?
    .ok_or("the summon death has no corpse owner")?;
    assert_eq!(completed.actor(), summon);
    assert!(!runtime.retains_corpse_projection(summon));

    // A keyed creature stays with the corpse port: nothing is projected or finished here.
    let begin = begin_death(&mut runtime, master)?;
    assert!(begin.uncredited_corpse_item_key().is_some());
    assert!(
        finish_without_corpse(
            &mut runtime,
            &begin,
            ChannelRuntimeV1::finish_source_creature_death_task,
        )
        .map_err(|()| "the keyed death was refused")?
        .is_none()
    );
    assert!(!runtime.retains_corpse_projection(master));
    let begin = begin_death(&mut runtime, master)?;
    runtime
        .finish_source_creature_death_task(&begin)
        .map_err(debug)?;

    let begin = begin_death(&mut runtime, last)?;
    finish_without_corpse(
        &mut runtime,
        &begin,
        ChannelRuntimeV1::finish_source_creature_death_task,
    )
    .map_err(|()| "the later death was refused")?
    .ok_or("the later death has no corpse owner")?;
    assert!(
        runtime
            .next_source_creature_death()
            .map_err(debug)?
            .is_none(),
        "the whole queue settles"
    );
    Ok(())
}

fn pass_owned_events_outside_their_room() -> Result<(), String> {
    const ROOMS: &[(&str, PinnedActivitySourceRoom)] = &[
        (
            "oteryn:creature.soul_cage",
            PinnedActivitySourceRoom::GoshnarsMalice,
        ),
        (
            "oteryn:creature.weak_soul",
            PinnedActivitySourceRoom::GoshnarsGreed,
        ),
        (
            "oteryn:creature.soul_sphere",
            PinnedActivitySourceRoom::GoshnarsGreed,
        ),
    ];
    let native = native_policies()?;
    let mut runtime = channel(&native, ROOMS.len() + 1)?;
    let mut killed = Vec::new();
    for (x, (key, home)) in (33_000..).zip(ROOMS) {
        let health = runtime.companion_policy(key).map_err(debug)?.maximum_health;
        let actor = admit(&mut runtime, x, key, health)?;
        kill(&mut runtime, actor, key, health)?;
        killed.push((actor, *home));
    }
    for (actor, home) in killed {
        let begin = begin_death(&mut runtime, actor)?;
        let key = begin.definition_key();
        // Inside its room the event waits for its handler, however often it is asked.
        for _ in 0..2 {
            assert_eq!(
                next_owned_death_event(&mut runtime, &begin, |room| room != home),
                Ok(Some(0)),
                "{key} waits in its own room"
            );
        }
        // Outside it the event can never run, so the death and the ones after it settle.
        assert_eq!(
            next_owned_death_event(&mut runtime, &begin, |room| room == home),
            Ok(None),
            "{key} passes outside its room"
        );
        runtime
            .finish_source_creature_death_task(&begin)
            .map_err(|error| format!("{key} keeps the death queue: {error:?}"))?;
    }
    assert!(
        runtime
            .next_source_creature_death()
            .map_err(debug)?
            .is_none(),
        "the whole queue settles"
    );
    Ok(())
}

fn walk_registered_death_events() -> Result<(), String> {
    let native = native_policies()?;
    let policies = native.policies();
    // The one table that every registration source is merged into.
    let registered: Vec<_> = policies
        .policies()
        .iter()
        .filter(|policy| {
            policies
                .native_death_events(&policy.definition_key, &policy.definition_revision)
                .is_some_and(|events| !events.events().is_empty())
        })
        .collect();
    let mut runtime = channel(&native, registered.len() + 1)?;

    // Every creature dies before the queue moves: one held head would stop all the rest.
    let mut killed = Vec::new();
    for (x, policy) in (33_000..).zip(&registered) {
        let key = policy.definition_key.as_str();
        let actor = admit(&mut runtime, x, key, policy.maximum_health)?;
        kill(&mut runtime, actor, key, policy.maximum_health)?;
        killed.push(actor);
    }

    let (mut owned, mut unported) = (Vec::new(), Vec::new());
    for actor in killed {
        let begin = begin_death(&mut runtime, actor)?;
        let key = begin.definition_key();
        let label = |index: usize| format!("{} {key}", begin.events()[index].name());
        let mut passed = 0;
        while let Some(index) = next_owned_death_event(&mut runtime, &begin, |_| false)
            .map_err(|()| format!("{key}: the queue step was refused"))?
        {
            // An owner that is not ready keeps its event: the next turn finds it again.
            assert_eq!(
                next_owned_death_event(&mut runtime, &begin, |_| false),
                Ok(Some(index)),
                "{key}: an owned event is never skipped"
            );
            unported.extend((passed..index).map(label));
            owned.push(label(index));
            runtime
                .acknowledge_source_creature_death_event(&begin, &begin.events()[index])
                .map_err(debug)?;
            passed = index + 1;
        }
        unported.extend((passed..begin.events().len()).map(label));
        runtime
            .finish_source_creature_death_task(&begin)
            .map_err(|error| format!("{key} keeps the death queue: {error:?}"))?;
    }
    assert!(
        runtime
            .next_source_creature_death()
            .map_err(debug)?
            .is_none(),
        "the whole queue settles"
    );
    owned.sort();
    unported.sort();
    assert_eq!(owned, expected(OWNED));
    assert_eq!(unported, expected(UNPORTED));
    Ok(())
}
//! Every registered death event of the embedded profiles through the real queue step.
use super::{
    DeathScripts, SoulWarAction, SourceDeathHold, finish_without_corpse, next_owned_death_event,
    source_death_held,
};
use crate::combat::CapturedRewardPrincipal;
use crate::content::bosses::activity_template::PinnedActivitySourceRoom;
use crate::content::native_gameplay::{
    CallbackNativePolicyFixture, callback_native_policy_fixture_at,
};
use crate::foundation::{
    ChannelContentPin, ChannelId, ChannelRuntimeV1, CharacterId, CharacterLease, CommandId,
    CommandRef, ExactActorRef, GameSessionId, MovementLocalPosition, NativeSummonAdmissionSpec,
    NodeId, OwnerDamageCommand, WorldId,
};
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
use crate::gameplay_transport::attack::ChannelAttackStates;
use oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathSeal;
use std::error::Error;

/// Events with a ported handler, by creature.
const OWNED: &[(&str, &[&str])] = &[
    ("BakragoreMechanicsDeath", &["bakragore"]),
    ("BoneCapsule", &["bone_capsule"]),
    ("ChagorzMechanicsDeath", &["chagorz"]),
    ("ChargedAnomalyDeath", &["charged_anomaly"]),
    ("ChargingOutDeath", &["charging_outburst"]),
    ("CorruptedSoul", &["corrupted_soul"]),
    ("DisgustingOozeDeath", &["disgusting_ooze"]),
    (
        "GreedMonsterDeath",
        &[
            "greedbeast",
            "powerful_soul",
            "soulsnatcher",
            "strong_soul",
            "weak_soul",
        ],
    ),
    ("HeartBossDeath", &["outburst"]),
    (
        "MegalomaniaDeath",
        &["goshnar_s_megalomania_blue", "goshnar_s_megalomania_green"],
    ),
    ("MinionGazDeath", &["minion_of_gaz_haragoth"]),
    ("NecromanticFocusDeath", &["necromantic_focus"]),
    ("PossessedTree", &["possessed_tree"]),
    ("SoulCageDeath", &["soul_cage"]),
    ("SoulSphereDeath", &["soul_sphere"]),
    ("SoulWarAspectOfPowerDeath", &["aspect_of_power"]),
    (
        "SoulWarBossesDeath",
        &[
            "goshnar_s_cruelty",
            "goshnar_s_greed",
            "goshnar_s_hatred",
            "goshnar_s_malice",
            "goshnar_s_spite",
        ],
    ),
    (
        "ThornKnightDeath",
        &["mounted_thorn_knight", "the_shielded_thorn_knight"],
    ),
    ("VemiathMechanicsDeath", &["vemiath"]),
    ("paleWormDeath", &["the_pale_worm"]),
];

/// Registered events without a ported handler: acknowledged, logged and passed.
/// A port moves its row to `OWNED` and adds the arm in `has_source_death_owner`.
const UNPORTED: &[(&str, &[&str])] = &[
    (
        "AscendantBossesDeath",
        &[
            "mazoran",
            "plagirath",
            "ragiaz",
            "razzagorn",
            "shulgrax",
            "zamulosh",
        ],
    ),
    (
        "ForgottenKnowledgeBossDeath",
        &[
            "lady_tenebris",
            "soul_of_dragonking_zyrtarch",
            "the_blazing_time_guardian",
            "the_enraged_thorn_knight",
            "the_freezing_time_guardian",
            "the_time_guardian",
        ],
    ),
    ("HazardousPhantomDeath", &["hazardous_phantom"]),
    (
        "HeartBossDeath",
        &[
            "anomaly",
            "eradicator",
            "eradicator2",
            "realityquake",
            "rupture",
            "world_devourer",
        ],
    ),
    (
        "HeartMinionDeath",
        &[
            "charged_disruption",
            "damage_resonance",
            "disruption",
            "frenzy",
            "overcharged_disruption",
            "the_destruction",
            "the_hunger",
            "the_rage",
        ],
    ),
    (
        "MirroredNightmareBossAccess",
        &[
            "druid_s_apparition",
            "knight_s_apparition",
            "monk_s_apparition",
            "paladin_s_apparition",
            "sorcerer_s_apparition",
        ],
    ),
    ("RathletonBossDeath", &["professor_maxxen"]),
];

fn id(value: u8) -> [u8; 16] {
    [value, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, value]
}

fn debug(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

fn expected(rows: &[(&str, &[&str])]) -> Vec<String> {
    let mut labels: Vec<String> = rows
        .iter()
        .flat_map(|(event, creatures)| {
            creatures
                .iter()
                .map(move |creature| format!("{event} oteryn:creature.{creature}"))
        })
        .collect();
    labels.sort();
    labels
}

fn native_policies() -> Result<CallbackNativePolicyFixture, String> {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../content/spells.manifest.json");
    callback_native_policy_fixture_at(&manifest).map_err(debug)
}

fn channel(
    native: &CallbackNativePolicyFixture,
    capacity: usize,
) -> Result<ChannelRuntimeV1, String> {
    let world = WorldId::decode(&id(1)).map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        world,
        1,
        native.source_digest(),
        [4; 32],
        [5; 32],
        [6; 32],
        (33_000, 32_000, 7),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        ChannelId::decode(&id(2)).map_err(debug)?,
        NodeId::decode(&id(3)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        capacity,
        pin,
    )
    .map_err(debug)?;
    runtime
        .install_companion_policies(native.policies().clone())
        .map_err(debug)?;
    Ok(runtime)
}

fn cell(x: i32) -> MovementLocalPosition {
    MovementLocalPosition {
        x,
        y: 32_000,
        floor: 7,
    }
}

fn admit(
    runtime: &mut ChannelRuntimeV1,
    x: i32,
    key: &str,
    health: i64,
) -> Result<ExactActorRef, String> {
    let actor = runtime
        .admit_pinned_monster_lab_creature(cell(x), key, health)
        .map_err(debug)?;
    runtime.install_creature_policy(actor, key).map_err(debug)?;
    Ok(actor)
}

/// A lethal hit without an attacker: nobody has credit for the kill.
fn kill(
    runtime: &mut ChannelRuntimeV1,
    actor: ExactActorRef,
    key: &str,
    damage: i64,
) -> Result<(), String> {
    let hit = runtime
        .borrow_exact_actor_commit_at_us(200_000)
        .commit_damage(
            actor,
            OwnerDamageCommand {
                target: key.as_bytes(),
                occurrence: b"registered-death",
                binding: b"registered-death\0current",
                damage,
            },
        )
        .map_err(debug)?;
    assert_eq!(hit.health_after, 0, "{key} dies of the hit");
    Ok(())
}

/// A present player with a bound lease, which can have credit for a kill.
fn player(runtime: &mut ChannelRuntimeV1) -> Result<CapturedRewardPrincipal, String> {
    let session = GameSessionId::decode(&id(4)).map_err(debug)?;
    let character = CharacterId::decode(&id(5)).map_err(debug)?;
    let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
    let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_first_entry_position(actor)
        .map_err(debug)?;
    let lease = CharacterLease::new(character, 1).map_err(debug)?;
    runtime
        .bind_attacker_lease(actor, session, lease)
        .map_err(debug)?;
    Ok(CapturedRewardPrincipal {
        character,
        lease_generation: 1,
        session,
        actor,
    })
}

/// A lethal hit of `killer`, whose kill is not recorded.
fn kill_for(
    runtime: &mut ChannelRuntimeV1,
    killer: CapturedRewardPrincipal,
    actor: ExactActorRef,
    key: &str,
    damage: i64,
) -> Result<(), String> {
    let command = CommandRef::new(killer.session, CommandId::new(1).map_err(debug)?);
    let hit = runtime
        .borrow_exact_actor_commit_at_us(200_000)
        .commit_damage_for_bound_attacker(
            actor,
            killer.actor,
            command,
            0,
            OwnerDamageCommand {
                target: key.as_bytes(),
                occurrence: b"credited-death",
                binding: b"credited-death",
                damage,
            },
        )
        .map_err(debug)?;
    assert_eq!(hit.health_after, 0, "{key} dies of the hit");
    Ok(())
}

/// The projection that `record_creature_kill` makes before it admits a reward.
fn project(runtime: &mut ChannelRuntimeV1, actor: ExactActorRef) -> Result<(), String> {
    crate::combat::project_fixed_one_creature_death(&mut runtime.borrow_combat_death(), actor)
        .map(|_| ())
        .map_err(debug)
}

/// The head of the death queue, which must be `actor`.
fn begin_death(
    runtime: &mut ChannelRuntimeV1,
    actor: ExactActorRef,
) -> Result<SourceCreatureDeathSeal, String> {
    let notice = runtime
        .next_source_creature_death()
        .map_err(debug)?
        .ok_or("a registered death is missing from the queue")?;
    let begin = runtime
        .begin_source_creature_death(&notice)
        .map_err(debug)?;
    assert_eq!(
        begin.actor(),
        actor,
        "{} is the next death in order",
        begin.definition_key()
    );
    Ok(begin)
}

/// The native policies need a larger stack than a test thread has.
fn run(case: fn() -> Result<(), String>) -> Result<(), Box<dyn Error>> {
    std::thread::Builder::new()
        .name("registered-death-events".into())
        .stack_size(64 << 20)
        .spawn(case)?
        .join()
        .map_err(|_| "the registered death case panicked")??;
    Ok(())
}

#[test]
fn every_registered_death_event_has_an_owner_or_passes_the_death_queue()
-> Result<(), Box<dyn Error>> {
    run(walk_registered_death_events)
}

#[test]
fn a_death_without_a_corpse_owner_does_not_hold_the_next_death() -> Result<(), Box<dyn Error>> {
    run(finish_deaths_without_a_corpse_owner)
}

#[test]
fn an_owned_event_outside_its_boss_room_does_not_hold_the_next_death() -> Result<(), Box<dyn Error>>
{
    run(pass_owned_events_outside_their_room)
}

#[test]
fn a_held_heart_event_is_reported_once_per_death() -> Result<(), Box<dyn Error>> {
    run(report_a_held_heart_event_once)
}

#[test]
fn a_credited_death_holds_the_queue_only_until_its_kill_is_recorded() -> Result<(), Box<dyn Error>>
{
    run(hold_a_credited_death_until_its_record)
}

#[test]
fn a_soul_war_event_waits_only_for_the_kill_record() -> Result<(), Box<dyn Error>> {
    run(hold_a_soul_war_event_until_the_record)
}

fn report_a_held_heart_event_once() -> Result<(), String> {
    const OUTBURST: &str = "oteryn:creature.outburst";
    const EVENT: &str = "HeartBossDeath";
    let native = native_policies()?;
    let mut runtime = channel(&native, 3)?;
    let mut states = ChannelSpellStates::default();
    let health = runtime
        .companion_policy(OUTBURST)
        .map_err(debug)?
        .maximum_health;
    let first = admit(&mut runtime, 33_000, OUTBURST, health)?;
    let second = admit(&mut runtime, 33_001, OUTBURST, health)?;
    kill(&mut runtime, first, OUTBURST, health)?;
    kill(&mut runtime, second, OUTBURST, health)?;
    for actor in [first, second] {
        let begin = begin_death(&mut runtime, actor)?;
        // The event keeps its place on every tick, and only the first tick reports it.
        for reported in [true, false, false] {
            let index = next_owned_death_event(&mut runtime, &begin, |_| false)
                .map_err(|()| "the queue step was refused")?
                .ok_or("the heart event has an owner")?;
            assert_eq!(begin.events()[index].name(), EVENT);
            assert_eq!(
                source_death_held(&mut states, &begin, EVENT, "source_context_absent"),
                reported
            );
        }
        while let Some(index) = next_owned_death_event(&mut runtime, &begin, |_| false)
            .map_err(|()| "the queue step was refused")?
        {
            runtime
                .acknowledge_source_creature_death_event(&begin, &begin.events()[index])
                .map_err(debug)?;
        }
        runtime
            .finish_source_creature_death_task(&begin)
            .map_err(debug)?;
    }
    Ok(())
}

fn hold_a_credited_death_until_its_record() -> Result<(), String> {
    const DEMON: &str = "oteryn:creature.demon";
    let native = native_policies()?;
    let mut runtime = channel(&native, 4)?;
    let mut states = ChannelSpellStates::default();
    let killer = player(&mut runtime)?;
    let health = runtime
        .companion_policy(DEMON)
        .map_err(debug)?
        .maximum_health;
    let credited = admit(&mut runtime, 33_001, DEMON, health)?;
    let last = admit(&mut runtime, 33_002, DEMON, health)?;
    kill_for(&mut runtime, killer, credited, DEMON, health)?;
    kill(&mut runtime, last, DEMON, health)?;

    let finish = ChannelRuntimeV1::finish_source_creature_death_task;
    let begin = begin_death(&mut runtime, credited)?;
    assert!(begin.has_reward_damage_credit());
    // A reflection kill is recorded by a later pass: it waits without a report.
    states
        .equipment_reflection_kills
        .push((credited, killer, 200));
    assert!(!source_death_held(
        &mut states,
        &begin,
        "-",
        "kill_record_absent"
    ));
    states.equipment_reflection_kills.clear();
    // Without a record the reward can still come, so the death stays and is reported once.
    for reported in [true, false] {
        assert!(
            finish_without_corpse(&mut runtime, &begin, finish)
                .map_err(|()| "the credited death was refused")?
                .is_none()
        );
        assert_eq!(
            source_death_held(&mut states, &begin, "-", "kill_record_absent"),
            reported
        );
    }
    assert!(!runtime.retains_corpse_projection(credited));

    // The record ended without a queued drop: this death finishes and the next one settles.
    project(&mut runtime, credited)?;
    let completed = finish_without_corpse(&mut runtime, &begin, finish)
        .map_err(|()| "the recorded death was refused")?
        .ok_or("the recorded death keeps the queue")?;
    assert_eq!(completed.actor(), credited);
    let begin = begin_death(&mut runtime, last)?;
    finish_without_corpse(&mut runtime, &begin, finish)
        .map_err(|()| "the later death was refused")?
        .ok_or("the later death keeps the queue")?;
    assert!(
        runtime
            .next_source_creature_death()
            .map_err(debug)?
            .is_none(),
        "the whole queue settles"
    );
    Ok(())
}

fn hold_a_soul_war_event_until_the_record() -> Result<(), String> {
    const SPITE: &str = "oteryn:creature.goshnar_s_spite";
    let native = native_policies()?;
    let mut runtime = channel(&native, 3)?;
    let killer = player(&mut runtime)?;
    let health = runtime
        .companion_policy(SPITE)
        .map_err(debug)?
        .maximum_health;
    let boss = admit(&mut runtime, 33_001, SPITE, health)?;
    kill_for(&mut runtime, killer, boss, SPITE, health)?;
    let begin = begin_death(&mut runtime, boss)?;
    let index = begin
        .events()
        .iter()
        .position(|event| event.name() == "SoulWarBossesDeath")
        .ok_or("the boss has no Soul War event")?;
    let attack = ChannelAttackStates::default();
    assert_eq!(
        SoulWarAction::capture(&runtime, &attack, &begin, index, 200_000),
        Err(SourceDeathHold(Some("kill_record_absent")))
    );
    project(&mut runtime, boss)?;
    assert!(matches!(
        SoulWarAction::capture(&runtime, &attack, &begin, index, 200_000),
        Ok(Some(_))
    ));
    Ok(())
}

fn finish_deaths_without_a_corpse_owner() -> Result<(), String> {
    const DEMON: &str = "oteryn:creature.demon";
    const MURCION: &str = "oteryn:creature.murcion";
    let native = native_policies()?;
    let mut runtime = channel(&native, 5)?;
    let health = |runtime: &ChannelRuntimeV1, key: &str| {
        runtime
            .companion_policy(key)
            .map(|policy| policy.maximum_health)
            .map_err(debug)
    };
    let demon_health = health(&runtime, DEMON)?;
    let murcion_health = health(&runtime, MURCION)?;
    let demon = admit(&mut runtime, 33_000, DEMON, demon_health)?;
    let master = admit(&mut runtime, 33_002, MURCION, murcion_health)?;
    let spec = NativeSummonAdmissionSpec::qualified(
        MURCION,
        DEMON,
        demon_health,
        0,
        1,
        1,
        native.source_digest(),
    )
    .map_err(debug)?;
    let stamp = runtime.issue_owner_work().map_err(debug)?;
    let summon = runtime
        .admit_current_native_summon(stamp, master, &spec, cell(33_003))
        .map_err(debug)?;
    runtime
        .install_creature_policy(summon, DEMON)
        .map_err(debug)?;
    let last = admit(&mut runtime, 33_005, DEMON, demon_health)?;
    kill(&mut runtime, demon, DEMON, demon_health)?;
    kill(&mut runtime, summon, DEMON, demon_health)?;
    kill(&mut runtime, master, MURCION, murcion_health)?;
    kill(&mut runtime, last, DEMON, demon_health)?;

    // No corpse key: projected, finished and unpinned, so the queue moves on.
    let begin = begin_death(&mut runtime, demon)?;
    assert_eq!(begin.uncredited_corpse_item_key(), None);
    assert!(!runtime.retains_corpse_projection(demon));
    let completed = finish_without_corpse(
        &mut runtime,
        &begin,
        ChannelRuntimeV1::finish_source_creature_death_task,
    )
    .map_err(|()| "the uncredited death was refused")?
    .ok_or("the uncredited death has no corpse owner")?;
    assert_eq!(completed.actor(), demon);
    assert!(runtime.retains_corpse_projection(demon));
    assert!(!runtime.corpse_projection_pinned(demon));

    // A summon never has a projection.
    let begin = begin_death(&mut runtime, summon)?;
    let completed = finish_without_corpse(
        &mut runtime,
        &begin,
        ChannelRuntimeV1::finish_source_creature_death_task,
    )
    .map_err(|()| "the summon death was refused")?
    .ok_or("the summon death has no corpse owner")?;
    assert_eq!(completed.actor(), summon);
    assert!(!runtime.retains_corpse_projection(summon));

    // A keyed creature stays with the corpse port: nothing is projected or finished here.
    let begin = begin_death(&mut runtime, master)?;
    assert!(begin.uncredited_corpse_item_key().is_some());
    assert!(
        finish_without_corpse(
            &mut runtime,
            &begin,
            ChannelRuntimeV1::finish_source_creature_death_task,
        )
        .map_err(|()| "the keyed death was refused")?
        .is_none()
    );
    assert!(!runtime.retains_corpse_projection(master));
    let begin = begin_death(&mut runtime, master)?;
    runtime
        .finish_source_creature_death_task(&begin)
        .map_err(debug)?;

    let begin = begin_death(&mut runtime, last)?;
    finish_without_corpse(
        &mut runtime,
        &begin,
        ChannelRuntimeV1::finish_source_creature_death_task,
    )
    .map_err(|()| "the later death was refused")?
    .ok_or("the later death has no corpse owner")?;
    assert!(
        runtime
            .next_source_creature_death()
            .map_err(debug)?
            .is_none(),
        "the whole queue settles"
    );
    Ok(())
}

fn pass_owned_events_outside_their_room() -> Result<(), String> {
    const ROOMS: &[(&str, PinnedActivitySourceRoom)] = &[
        (
            "oteryn:creature.soul_cage",
            PinnedActivitySourceRoom::GoshnarsMalice,
        ),
        (
            "oteryn:creature.weak_soul",
            PinnedActivitySourceRoom::GoshnarsGreed,
        ),
        (
            "oteryn:creature.soul_sphere",
            PinnedActivitySourceRoom::GoshnarsGreed,
        ),
    ];
    let native = native_policies()?;
    let mut runtime = channel(&native, ROOMS.len() + 1)?;
    let mut killed = Vec::new();
    for (x, (key, home)) in (33_000..).zip(ROOMS) {
        let health = runtime.companion_policy(key).map_err(debug)?.maximum_health;
        let actor = admit(&mut runtime, x, key, health)?;
        kill(&mut runtime, actor, key, health)?;
        killed.push((actor, *home));
    }
    for (actor, home) in killed {
        let begin = begin_death(&mut runtime, actor)?;
        let key = begin.definition_key();
        // Inside its room the event waits for its handler, however often it is asked.
        for _ in 0..2 {
            assert_eq!(
                next_owned_death_event(&mut runtime, &begin, |room| room != home),
                Ok(Some(0)),
                "{key} waits in its own room"
            );
        }
        // Outside it the event can never run, so the death and the ones after it settle.
        assert_eq!(
            next_owned_death_event(&mut runtime, &begin, |room| room == home),
            Ok(None),
            "{key} passes outside its room"
        );
        runtime
            .finish_source_creature_death_task(&begin)
            .map_err(|error| format!("{key} keeps the death queue: {error:?}"))?;
    }
    assert!(
        runtime
            .next_source_creature_death()
            .map_err(debug)?
            .is_none(),
        "the whole queue settles"
    );
    Ok(())
}

fn walk_registered_death_events() -> Result<(), String> {
    let native = native_policies()?;
    let policies = native.policies();
    // The one table that every registration source is merged into.
    let registered: Vec<_> = policies
        .policies()
        .iter()
        .filter(|policy| {
            policies
                .native_death_events(&policy.definition_key, &policy.definition_revision)
                .is_some_and(|events| !events.events().is_empty())
        })
        .collect();
    let mut runtime = channel(&native, registered.len() + 1)?;

    // Every creature dies before the queue moves: one held head would stop all the rest.
    let mut killed = Vec::new();
    for (x, policy) in (33_000..).zip(&registered) {
        let key = policy.definition_key.as_str();
        let actor = admit(&mut runtime, x, key, policy.maximum_health)?;
        kill(&mut runtime, actor, key, policy.maximum_health)?;
        killed.push(actor);
    }

    let (mut owned, mut unported) = (Vec::new(), Vec::new());
    for actor in killed {
        let begin = begin_death(&mut runtime, actor)?;
        let key = begin.definition_key();
        let label = |index: usize| format!("{} {key}", begin.events()[index].name());
        let mut passed = 0;
        while let Some(index) = next_owned_death_event(&mut runtime, &begin, |_| false)
            .map_err(|()| format!("{key}: the queue step was refused"))?
        {
            // An owner that is not ready keeps its event: the next turn finds it again.
            assert_eq!(
                next_owned_death_event(&mut runtime, &begin, |_| false),
                Ok(Some(index)),
                "{key}: an owned event is never skipped"
            );
            unported.extend((passed..index).map(label));
            owned.push(label(index));
            runtime
                .acknowledge_source_creature_death_event(&begin, &begin.events()[index])
                .map_err(debug)?;
            passed = index + 1;
        }
        unported.extend((passed..begin.events().len()).map(label));
        runtime
            .finish_source_creature_death_task(&begin)
            .map_err(|error| format!("{key} keeps the death queue: {error:?}"))?;
    }
    assert!(
        runtime
            .next_source_creature_death()
            .map_err(debug)?
            .is_none(),
        "the whole queue settles"
    );
    owned.sort();
    unported.sort();
    assert_eq!(owned, expected(OWNED));
    assert_eq!(unported, expected(UNPORTED));
    Ok(())
}

#[test]
fn a_thorn_knight_kill_brings_the_next_form() -> Result<(), Box<dyn Error>> {
    run(walk_thorn_knight_forms)
}

#[test]
fn a_charging_outburst_kill_returns_the_outburst_with_its_stored_health()
-> Result<(), Box<dyn Error>> {
    run(return_the_outburst)
}

#[test]
fn each_charged_anomaly_kill_returns_a_weaker_anomaly() -> Result<(), Box<dyn Error>> {
    run(return_weaker_anomalies)
}

#[test]
fn a_disgusting_ooze_kill_splits_it_in_some_cases() -> Result<(), Box<dyn Error>> {
    run(split_some_oozes)
}

#[test]
fn a_bone_capsule_kill_moves_and_heals_ragiaz() -> Result<(), Box<dyn Error>> {
    run(move_ragiaz_to_the_broken_capsule)
}

#[test]
fn a_possessed_tree_kill_grows_the_tree_again_after_a_minute() -> Result<(), Box<dyn Error>> {
    run(grow_the_possessed_tree_again)
}

/// Run the owned script of the recorded death of `actor` and settle its task.
fn run_script(
    runtime: &mut ChannelRuntimeV1,
    scripts: &mut DeathScripts,
    actor: ExactActorRef,
    fixed: &[MovementLocalPosition],
    outburst_health: Option<u64>,
) -> Result<Vec<ExactActorRef>, String> {
    let begin = begin_death(runtime, actor)?;
    let index = next_owned_death_event(runtime, &begin, |_| false)
        .map_err(|()| "the queue step was refused")?
        .ok_or("the death script has an owner")?;
    let born = scripts.run(
        runtime,
        begin.definition_key(),
        begin.actor(),
        fixed,
        outburst_health,
        1_000,
    );
    runtime
        .acknowledge_source_creature_death_event(&begin, &begin.events()[index])
        .map_err(debug)?;
    while let Some(index) = next_owned_death_event(runtime, &begin, |_| false)
        .map_err(|()| "the queue step was refused")?
    {
        runtime
            .acknowledge_source_creature_death_event(&begin, &begin.events()[index])
            .map_err(debug)?;
    }
    runtime
        .finish_source_creature_death_task(&begin)
        .map_err(debug)?;
    Ok(born)
}

fn maximum(runtime: &ChannelRuntimeV1, key: &str) -> Result<i64, String> {
    Ok(runtime.companion_policy(key).map_err(debug)?.maximum_health)
}

/// The health of a born actor, which must be `key`.
fn born_health(runtime: &ChannelRuntimeV1, actor: ExactActorRef, key: &str) -> Result<i64, String> {
    assert!(
        runtime.matches_live_creature_identity(actor, key.as_bytes()),
        "a live {key} is born"
    );
    let health = runtime
        .live_creature_health(actor)
        .ok_or("the born creature has no health")?;
    i64::try_from(health).map_err(debug)
}

fn walk_thorn_knight_forms() -> Result<(), String> {
    const MOUNTED: &str = "oteryn:creature.mounted_thorn_knight";
    const SHIELDED: &str = "oteryn:creature.the_shielded_thorn_knight";
    const STEED: &str = "oteryn:creature.thorn_steed";
    const ENRAGED: &str = "oteryn:creature.the_enraged_thorn_knight";
    let native = native_policies()?;
    let mut runtime = channel(&native, 6)?;
    let mut scripts = DeathScripts::default();
    let health = maximum(&runtime, MOUNTED)?;
    let mounted = admit(&mut runtime, 33_000, MOUNTED, health)?;
    kill(&mut runtime, mounted, MOUNTED, health)?;

    let born = run_script(&mut runtime, &mut scripts, mounted, &[], None)?;
    assert_eq!(born.len(), 2);
    for (actor, key) in born.iter().copied().zip([SHIELDED, STEED]) {
        assert_eq!(
            born_health(&runtime, actor, key)?,
            maximum(&runtime, key)?,
            "{key} is born whole"
        );
        let at = runtime.read_movement_actor_position(actor).map_err(debug)?;
        assert_eq!(at.position(), cell(33_000));
    }

    let shielded = born[0];
    let health = maximum(&runtime, SHIELDED)?;
    kill(&mut runtime, shielded, SHIELDED, health)?;
    let born = run_script(&mut runtime, &mut scripts, shielded, &[], None)?;
    assert_eq!(born.len(), 1);
    born_health(&runtime, born[0], ENRAGED)?;
    Ok(())
}

fn return_the_outburst() -> Result<(), String> {
    const CHARGING: &str = "oteryn:creature.charging_outburst";
    const OUTBURST: &str = "oteryn:creature.outburst";
    let native = native_policies()?;
    let mut runtime = channel(&native, 4)?;
    let mut scripts = DeathScripts::default();
    let health = maximum(&runtime, CHARGING)?;
    for (x, stored) in [(33_000, Some(123_456)), (33_001, None)] {
        let charging = admit(&mut runtime, x, CHARGING, health)?;
        kill(&mut runtime, charging, CHARGING, health)?;
        let born = run_script(
            &mut runtime,
            &mut scripts,
            charging,
            &[cell(33_100)],
            stored,
        )?;
        // After the explosion the donor stores the kill, so no second Outburst returns.
        assert_eq!(born.len(), usize::from(stored.is_some()));
        if let Some(&actor) = born.first() {
            assert_eq!(born_health(&runtime, actor, OUTBURST)?, 123_456);
        }
    }
    Ok(())
}

fn return_weaker_anomalies() -> Result<(), String> {
    const ANOMALY: &str = "oteryn:creature.anomaly";
    let native = native_policies()?;
    let mut runtime = channel(&native, 32)?;
    let mut scripts = DeathScripts::default();
    let whole = maximum(&runtime, ANOMALY)?;
    let first = admit(&mut runtime, 33_000, ANOMALY, whole)?;
    let tiles = [1, 2, 3, 4, 5].map(|step| cell(33_100 + step));

    scripts.transform_anomaly(&mut runtime, first, tiles);
    assert!(
        runtime.contains_live_creature(first),
        "above 75 percent it stays"
    );

    let mut anomaly = first;
    for (percent, removed) in [(75, 72_500), (50, 145_000)] {
        runtime
            .set_test_creature_health(anomaly, whole * percent / 100)
            .map_err(debug)?;
        anomaly = transform_and_kill(&mut runtime, &mut scripts, anomaly, tiles)?;
        assert_eq!(born_health(&runtime, anomaly, ANOMALY)?, whole - removed);
    }

    // The fight is left here; the next Anomaly starts again at stage zero.
    let next = admit(&mut runtime, 33_001, ANOMALY, whole * 3 / 4)?;
    let next = transform_and_kill(&mut runtime, &mut scripts, next, tiles)?;
    assert_eq!(born_health(&runtime, next, ANOMALY)?, whole - 72_500);
    Ok(())
}

fn living(runtime: &ChannelRuntimeV1, key: &str) -> Result<Vec<ExactActorRef>, String> {
    Ok(runtime
        .source_registered_creature_census()
        .map_err(debug)?
        .into_iter()
        .map(|(actor, _)| actor)
        .filter(|&actor| runtime.matches_live_creature_identity(actor, key.as_bytes()))
        .collect())
}

/// Transform `anomaly`, kill its charged form and return the Anomaly which comes back.
fn transform_and_kill(
    runtime: &mut ChannelRuntimeV1,
    scripts: &mut DeathScripts,
    anomaly: ExactActorRef,
    tiles: [MovementLocalPosition; 5],
) -> Result<ExactActorRef, String> {
    const CHARGED: &str = "oteryn:creature.charged_anomaly";
    let sparks = living(runtime, "oteryn:creature.spark_of_destruction")?.len();
    scripts.transform_anomaly(runtime, anomaly, tiles);
    assert!(!runtime.contains_live_creature(anomaly), "it transforms");
    assert_eq!(
        living(runtime, "oteryn:creature.spark_of_destruction")?.len(),
        sparks + 4
    );
    let charged = *living(runtime, CHARGED)?
        .first()
        .ok_or("the charged form is born")?;
    let health = maximum(runtime, CHARGED)?;
    kill(runtime, charged, CHARGED, health)?;
    let born = run_script(runtime, scripts, charged, &[cell(33_200)], None)?;
    born.first().copied().ok_or("the Anomaly returns".into())
}

fn split_some_oozes() -> Result<(), String> {
    const OOZE: &str = "oteryn:creature.disgusting_ooze";
    let native = native_policies()?;
    let mut runtime = channel(&native, 192)?;
    let mut scripts = DeathScripts::default();
    let health = maximum(&runtime, OOZE)?;
    let mut split = 0;
    for x in 33_000..33_060 {
        let ooze = admit(&mut runtime, x, OOZE, health)?;
        kill(&mut runtime, ooze, OOZE, health)?;
        let born = run_script(&mut runtime, &mut scripts, ooze, &[], None)?;
        assert!(born.is_empty() || born.len() == 2, "none or two");
        for &actor in &born {
            born_health(&runtime, actor, OOZE)?;
            split += 1;
        }
    }
    // Ten in a hundred split.
    assert!(split > 0 && split < 60, "{split}");
    Ok(())
}

fn move_ragiaz_to_the_broken_capsule() -> Result<(), String> {
    const CAPSULE: &str = "oteryn:creature.bone_capsule";
    const RAGIAZ: &str = "oteryn:creature.ragiaz";
    let native = native_policies()?;
    let mut runtime = channel(&native, 8)?;
    let mut scripts = DeathScripts::default();
    let health = maximum(&runtime, CAPSULE)?;
    let whole = maximum(&runtime, RAGIAZ)?;
    let ragiaz = admit(&mut runtime, 33_002, RAGIAZ, whole - 50_000)?;
    let capsule = admit(&mut runtime, 33_000, CAPSULE, health)?;
    kill(&mut runtime, capsule, CAPSULE, health)?;
    let born = run_script(
        &mut runtime,
        &mut scripts,
        capsule,
        &[cell(33_100), cell(33_002)],
        None,
    )?;
    assert_eq!(born.len(), 1);
    born_health(&runtime, born[0], CAPSULE)?;
    let at = runtime
        .read_movement_actor_position(ragiaz)
        .map_err(debug)?;
    assert_eq!(at.position(), cell(33_000));
    let healed = runtime.companion_snapshot(ragiaz).map_err(debug)?.health;
    assert!(
        (whole - 25_000..=whole - 15_000).contains(&healed),
        "{healed}"
    );
    Ok(())
}

fn grow_the_possessed_tree_again() -> Result<(), String> {
    const TREE: &str = "oteryn:creature.possessed_tree";
    let native = native_policies()?;
    let mut runtime = channel(&native, 8)?;
    let mut scripts = DeathScripts::default();
    let health = maximum(&runtime, TREE)?;
    let tree = admit(&mut runtime, 33_000, TREE, health)?;
    kill(&mut runtime, tree, TREE, health)?;
    let born = run_script(&mut runtime, &mut scripts, tree, &[], None)?;
    assert_eq!(born.len(), 1, "one unbound creature");
    assert!(living(&runtime, TREE)?.is_empty());
    assert_eq!(scripts.next_due(), Some(60_001_000));
    scripts.grow_due_trees(&mut runtime, 60_000_999);
    assert!(living(&runtime, TREE)?.is_empty());
    scripts.grow_due_trees(&mut runtime, 60_001_000);
    assert_eq!(living(&runtime, TREE)?.len(), 1);
    assert_eq!(scripts.next_due(), None);
    Ok(())
}
