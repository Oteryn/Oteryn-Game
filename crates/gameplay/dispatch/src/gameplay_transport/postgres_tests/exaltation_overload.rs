use super::TestResult;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_foundation::scheduled_events::Schedule;

const START: i64 = 1_893_456_000;

fn schedule() -> TestResult<Schedule> {
    Schedule::parse(
        r#"{"events":[{"name":"Exaltation Overload","startdate":"01/01/2030",
            "enddate":"01/01/2030","ingame":{"exaltation_overload":"october_2026"}}]}"#,
    )
    .map_err(super::debug)
}

#[test]
fn exaltation_overload_doubles_forge_population_rates_and_replaces_fiends_after_five_seconds()
-> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        use super::{ChannelRuntimeV1, Harness, debug};
        use crate::domain::forge_creature::ForgeCreature;
        use oteryn_gameplay_foundation::scheduled_events::test_clock;

        let harness =
            Harness::create_with_admission_seed(admin, "overload_spawns", false, false).await?;
        let mut runtime = event_runtime(&harness)?;
        let rat = "oteryn:creature.rat";
        let health = u64::try_from(runtime.companion_policy(rat).map_err(debug)?.maximum_health)?;
        runtime
            .realize_activation_spawns(vec![(
                (2..14).map(|x| (x, 0, 0)).collect(),
                60_000,
                5_000,
                rat.into(),
                health,
            )])
            .map_err(debug)?;

        let classify = |runtime: &ChannelRuntimeV1| {
            runtime
                .spawn_point_creatures()
                .into_iter()
                .filter_map(|(_, _, actor)| {
                    let actor = actor?;
                    Some((actor, runtime.companion_snapshot(actor).ok()?.forge?))
                })
                .collect::<Vec<_>>()
        };
        let _clock = test_clock::set(schedule()?, START - 1);
        runtime
            .drive_spawn_respawns(10_000_000, |_, _| false)
            .map_err(debug)?;
        assert_eq!(classify(&runtime).len(), 4);
        let _clock = test_clock::set(schedule()?, START);
        runtime
            .drive_spawn_respawns(20_000_000, |_, _| false)
            .map_err(debug)?;
        let classified = classify(&runtime);
        let fiends = classified
            .iter()
            .filter(|(_, kind)| *kind == ForgeCreature::Fiendish)
            .count();
        assert_eq!((fiends, classified.len() - fiends), (6, 3));

        let dead = classified
            .iter()
            .find(|(_, kind)| *kind == ForgeCreature::Fiendish)
            .ok_or("fiend")?
            .0;
        runtime.set_test_creature_health(dead, 0).map_err(debug)?;
        runtime
            .drive_spawn_respawns(21_000_000, |_, _| false)
            .map_err(debug)?;
        let live_fiends = |runtime: &ChannelRuntimeV1| {
            classify(runtime)
                .into_iter()
                .filter(|(_, kind)| *kind == ForgeCreature::Fiendish)
                .count()
        };
        runtime
            .drive_spawn_respawns(25_999_999, |_, _| false)
            .map_err(debug)?;
        assert_eq!(live_fiends(&runtime), 5);
        runtime
            .drive_spawn_respawns(26_000_000, |_, _| false)
            .map_err(debug)?;
        assert_eq!(live_fiends(&runtime), 6);
        harness.cleanup().await
    })
}
fn event_runtime(harness: &super::Harness) -> TestResult<super::ChannelRuntimeV1> {
    use super::{ChannelRuntimeV1, debug, id};
    use crate::foundation::{ChannelId, WorldId};

    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let channel = ChannelId::decode(&id(43)).map_err(debug)?;
    let (generation, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        channel,
        harness.node.fact().node_id(),
        harness.node.fact().registration_revision(),
        1,
        1,
        "runtime-scope-assignment:1",
        32,
        pin.into_channel_pin(),
    )
    .map_err(debug)?;
    generation
        .active()
        .and_then(|active| active.native_gameplay())
        .ok_or("active native content")?
        .install_companion_policies(&mut runtime)
        .map_err(debug)?;
    Ok(runtime)
}

#[test]
fn exaltation_overload_october_profile_dodges_a_native_attack_without_armor_tier() -> TestResult {
    use crate::gameplay_transport::attack::{
        ChannelAttackStates, charm_combat::source_vitals::CharmSourceVitals,
    };
    use crate::player_lethal::PlayerLethalVitals;
    use oteryn_gameplay_foundation::scheduled_events::test_clock;

    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("overload-ruse", || {
        let (mut fixture, source) =
            super::all_charms_contracts_fixtures::enrage_fixture_with_identity(1_000, None)?;
        let mut attack = ChannelAttackStates::default();
        let vitals = CharmSourceVitals {
            states: &mut fixture.states,
            attack: &mut attack,
            catalogue: &fixture.catalogue,
            root: fixture.root,
        };
        let dodges = |occurrence: &str| {
            vitals.dodge_source_attack(
                &fixture.runtime, source, fixture.actor, fixture.session, occurrence,
            )
        };
        let occurrence = {
            let _clock = test_clock::set(schedule()?, START);
            (0..10_000)
                .map(|ordinal| format!("overload-incoming-{ordinal}"))
                .find(|occurrence| dodges(occurrence))
                .ok_or("October's event bonus must enable Ruse without armor tier")?
        };
        let _clock = test_clock::set(schedule()?, START - 1);
        assert!(!dodges(&occurrence));
        Ok(())
    })
}
