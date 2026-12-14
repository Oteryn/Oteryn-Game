use super::TestResult;

const CLAIMS: &[(&str, usize)] = &[
    ("oteryn:reward-claim.quest.key.id3700", 1),
    (
        "oteryn:reward-claim.quest.u7_9.the_pits_of_inferno.chest_tible",
        1,
    ),
    (
        "oteryn:reward-claim.quest.u7_9.the_pits_of_inferno.corpse_book",
        1,
    ),
    (
        "oteryn:reward-claim.quest.u7_9.the_pits_of_inferno.corpse_pirate_bp",
        1,
    ),
    (
        "oteryn:reward-claim.quest.u7_9.the_pits_of_inferno.reward_chest_bp",
        1,
    ),
];

#[test]
fn r4_c01_the_pits_of_inferno_quest_claims_use_refusal_and_replay() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_claims(CLAIMS)
}

pub(super) fn run_claims(claims: &'static [(&str, usize)]) -> TestResult {
    use super::fixture::{debug, id};
    use super::qready1_reward_claims::{claim_case, retained_world};
    use super::quest_catalogue_chests_fixtures::{cases_including, execute};
    use super::quest_container_chests_fixtures::catalogue_scenario_on_retained_map;

    let includes = |key: &str| claims.iter().any(|(claim, _)| *claim == key);
    let selected: Vec<_> = cases_including(includes)?
        .into_iter()
        .filter(|case| includes(&case.claim))
        .collect();
    for &(claim, placements) in claims {
        assert_eq!(
            selected.iter().filter(|case| case.claim == claim).count(),
            placements,
            "{claim}: every source placement must run"
        );
    }
    assert!(selected.iter().all(|case| case.servable));

    super::kill_reward_e2e_fixtures::scenario_thread::run("r4-c01-retained-claims", move || {
        let world_id = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let activation = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
        let native = activation
            .0
            .active()
            .and_then(|generation| generation.native_gameplay())
            .ok_or("native generation")?;
        let mut aliased = Vec::new();
        for case in selected {
            let world = retained_world(case.position, native)?;
            let (x, y, floor) = case.position;
            let tile = world.base().tile(x, y, floor).ok_or("source tile")?;
            if super::qc_pinned_world::ordinal(tile, case.appearance, Some(case.unique)).is_ok() {
                catalogue_scenario_on_retained_map(&case, &activation, &world)?;
            } else {
                let ordinal = super::qc_pinned_world::ordinal(tile, case.appearance, None)?;
                assert!(tile.unique(ordinal).is_none(), "untagged alias source");
                // This harness selects the target from the bound placement, so
                // it sends USE to the exact untagged entry on the retained map.
                claim_case(
                    &case.claim,
                    case.position,
                    &[],
                    case.appearance,
                    &case.root,
                    case.quantity,
                )?;
                aliased.push(case);
            }
        }
        // The catalogue harness also checks the full grant, including nested
        // items, written text and numbered keys, from the original donor selector.
        if !aliased.is_empty() {
            execute(aliased)?;
        }
        Ok(())
    })
}
