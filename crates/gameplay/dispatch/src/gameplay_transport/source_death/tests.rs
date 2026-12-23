//! Every registered death event of the embedded profiles through the real queue step.
use super::{finish_without_corpse, next_owned_death_event};
use crate::content::bosses::activity_template::PinnedActivitySourceRoom;
use crate::content::native_gameplay::{
    CallbackNativePolicyFixture, callback_native_policy_fixture_at,
};
use crate::foundation::{
    ChannelContentPin, ChannelId, ChannelRuntimeV1, ExactActorRef, MovementLocalPosition,
    NativeSummonAdmissionSpec, NodeId, OwnerDamageCommand, WorldId,
};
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
