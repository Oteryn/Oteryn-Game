//! What the area defences without a script do to the creatures and players they reach.
use super::plain_area::{Deed, Reached, change_look, deed_of, details_of, heal};
use super::*;
use crate::ai_think::profile_schedule::ScheduleList;
use crate::content::ProjectV2AuthoringProfileData as Data;
use crate::content::native_gameplay::test_support::activated_with_loot_tables;
use crate::foundation::{ChannelContentPin, ChannelId, GameSessionId, NodeId, WorldId};
use crate::gameplay_transport::monster_profile_cycle::source_heals::only_shows;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

const JAR: &str = "oteryn:creature.canopic_jar";
const PLAGIRATH: &str = "oteryn:creature.plagirath";
const CITIZEN: &str = "oteryn:creature.feverish_citizen";
const NOW: u64 = 1_000_000;

fn id(tag: u8) -> [u8; 16] {
    let mut id = [tag; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

/// The defence `entry` that `issuer` chose in its think `sequence`.
fn proposal(
    native: &NativeGameplayState,
    (creature, issuer): (&str, ExactActorRef),
    entry: usize,
    sequence: u64,
) -> TestResult<ProfileAbilityProposal> {
    let row = native.creature_records(creature).next().ok_or("creature")?;
    let Some(Data::Behavior(behavior)) = row.behavior.as_ref().map(|row| &row.data) else {
        return Err("behaviour".into());
    };
    let placement = crate::creature_damage_spell::hex(&issuer.placement_identity());
    let revisions = crate::ability::RevisionSet::new(
        "ruleset-1",
        "content-1",
        "world-1",
        "definition-r1",
        "sim-1",
    )
    .map_err(|error| format!("{error:?}"))?;
    Ok(ProfileAbilityProposal {
        issuer,
        target: issuer,
        ability: behavior
            .defenses
            .get(entry)
            .ok_or("defence")?
            .ability
            .clone(),
        list: ScheduleList::Defence,
        entry_index: entry,
        magnitude: None,
        range_tiles: 0,
        occurrence: crate::ability::AbilityOccurrence::new(
            &format!("ai-profile:{placement}:{sequence}:defence:{entry}"),
            revisions,
        )
        .map_err(|error| format!("{error:?}"))?,
        intent: crate::ability::AiAbilityAdapter::normalize("caster", &["caster"])
            .map_err(|error| format!("{error:?}"))?,
    })
}

#[test]
fn an_area_defence_reaches_everybody_its_donor_reaches() -> TestResult {
    let world = WorldId::decode(&id(70)).map_err(|error| format!("{error:?}"))?;
    let (controller, pin) = activated_with_loot_tables(world, None);
    let native = controller
        .active()
        .and_then(|active| active.native_gameplay())
        .ok_or("native generation")?;
    let content: ChannelContentPin = pin.into_channel_pin();
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        ChannelId::decode(&id(71)).map_err(|error| format!("{error:?}"))?,
        NodeId::decode(&id(72)).map_err(|error| format!("{error:?}"))?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        8,
        content,
    )?;
    runtime.install_companion_policies(native.policies().clone())?;
    let session = GameSessionId::decode(&id(73)).map_err(|error| format!("{error:?}"))?;
    let reservation = runtime.reserve_fresh_session(session)?;
    let player = runtime.commit_fresh_session(reservation)?;
    runtime.initialize_first_entry_position(player)?;
    let origin = runtime.read_actor_position(player)?.position();
    let mut states = ChannelSpellStates::default();
    states
        .initialize(
            &runtime,
            player,
            session,
            crate::spell::cast::CharacterCastFacts {
                max_health: 100_000,
                ..crate::gameplay_transport::actor_spell::tests::FACTS
            },
            (0, 0),
            oteryn_simulation_determinism::SemanticTimeMicros::from_micros(0),
        )
        .ok_or("player state")?;
    states
        .get_mut(&runtime, player, session)
        .ok_or("player state")?
        .set_health_for_test(50_000);
    let mut reached = vec![Reached {
        actor: player,
        session: Some(session),
        at: origin,
    }];
    let mut spawn = |runtime: &mut ChannelRuntimeV1, creature: &str, east: i32| -> TestResult<_> {
        let at = MovementLocalPosition {
            x: origin.x + east,
            ..origin
        };
        let actor = runtime
            .spawn_arena_opponent(creature, at, |_, _| Some(true))
            .map_err(|error| format!("{error:?}"))?;
        reached.push(Reached {
            actor,
            session: None,
            at,
        });
        Ok(actor)
    };
    let jar = spawn(&mut runtime, JAR, 1)?;
    let plagirath = spawn(&mut runtime, PLAGIRATH, 2)?;
    let citizen = spawn(&mut runtime, CITIZEN, 3)?;
    let player_health = |states: &ChannelSpellStates, runtime: &ChannelRuntimeV1| {
        states
            .get(runtime, player, session)
            .map(|state| u64::from(state.vitals().health))
    };

    // canopic_jar.lua: 1000 to 1500 health for whoever stands in the circle, one draw for all.
    let cast = proposal(native, (JAR, jar), 0, 5)?;
    let details = details_of(&runtime, native, &cast).ok_or("jar details")?;
    let Some(Deed::Heal(source)) = deed_of(&runtime, native, &cast, details) else {
        return Err("the jar heals an area".into());
    };
    runtime.set_test_creature_health(plagirath, 100)?;
    heal(
        &mut runtime,
        &mut states,
        native,
        (&cast, source.as_ref()),
        &reached,
        NOW,
    );
    let healed = runtime.live_creature_health(plagirath).ok_or("alive")? - 100;
    assert!((1000..=1500).contains(&healed));
    assert_eq!(player_health(&states, &runtime), Some(50_000 + healed));

    // plagirath_heal.lua: 300 to 700 for each monster, never a player.
    let entry = 3;
    let cast = proposal(native, (PLAGIRATH, plagirath), entry, 6)?;
    let details = details_of(&runtime, native, &cast).ok_or("plagirath details")?;
    let Some(Deed::Heal(source)) = deed_of(&runtime, native, &cast, details) else {
        return Err("Plagirath heals an area".into());
    };
    runtime.set_test_creature_health(plagirath, 100)?;
    heal(
        &mut runtime,
        &mut states,
        native,
        (&cast, source.as_ref()),
        &reached,
        NOW,
    );
    let after = runtime.live_creature_health(plagirath).ok_or("alive")?;
    assert!((400..=800).contains(&after));
    assert_eq!(player_health(&states, &runtime), Some(50_000 + healed));

    // feverish_citizen.lua: the look of a bog raider for 5 seconds, players included. The jar
    // is immune to it.
    let cast = proposal(native, (CITIZEN, citizen), 0, 7)?;
    let details = details_of(&runtime, native, &cast).ok_or("citizen details")?;
    let Some(Deed::Look(look)) = deed_of(&runtime, native, &cast, details) else {
        return Err("the citizen changes looks".into());
    };
    for target in &reached {
        let _changed = change_look(
            &mut runtime,
            &mut states,
            native,
            (&cast, &look),
            *target,
            NOW,
        );
    }
    let worn = |now| {
        states
            .get(&runtime, player, session)
            .and_then(|state| state.owned_conditions().outfit_at(now))
    };
    assert_eq!(worn(NOW), Some(299));
    assert_eq!(worn(NOW + 5_000_000), None);
    let creature_look = |actor| {
        runtime
            .actor_conditions_at(actor, None, NOW)
            .map(|owned| owned.outfit_at(NOW))
            .map_err(|error| format!("{error:?}"))
    };
    assert_eq!(creature_look(citizen)?, Some(299));
    assert_eq!(creature_look(jar)?, None);
    Ok(())
}

#[test]
fn a_defence_that_only_shows_is_told_from_one_that_acts() -> TestResult {
    let world = WorldId::decode(&id(74)).map_err(|error| format!("{error:?}"))?;
    let (controller, _) = activated_with_loot_tables(world, None);
    let native = controller
        .active()
        .and_then(|active| active.native_gameplay())
        .ok_or("native generation")?;
    let shows = |creature: &str, entry: usize| -> TestResult<bool> {
        let row = native.creature_records(creature).next().ok_or("creature")?;
        let Some(Data::Behavior(behavior)) = row.behavior.as_ref().map(|row| &row.data) else {
            return Err("behaviour".into());
        };
        let ability = &behavior.defenses.get(entry).ok_or("defence")?.ability;
        let closure = row.attack_definitions.as_ref().ok_or("closure")?;
        let Some(Data::Ability(ability)) = closure
            .profiles
            .iter()
            .find(|profile| profile.target == *ability)
            .map(|profile| &profile.data)
        else {
            return Err("ability".into());
        };
        Ok(only_shows(ability.details.as_deref().ok_or("details")?))
    };
    assert!(shows("oteryn:creature.candy_horror", 1)?);
    assert!(shows("oteryn:creature.candy_horror", 2)?);
    assert!(shows("oteryn:creature.wyrm", 1)?);
    assert!(!shows("oteryn:creature.demon", 0)?);
    assert!(!shows(JAR, 0)?);
    Ok(())
}
