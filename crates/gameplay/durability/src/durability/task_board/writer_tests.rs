use super::*;

#[test]
fn expert_bounty_rolls_both_endpoints_and_selection_keeps_the_offer() -> Result<(), RuleRefusal> {
    let creatures = ["dragon", "hydra", "warlock"].map(|race| TaskBoardCreature {
        race: format!("oteryn:creature.{race}"),
        bestiary_stars: 3,
        experience: 100,
        preyable: true,
        prey_exclusive: false,
    });
    let mut view = TaskBoardView {
        data: TaskBoardData::default(),
        balances: TaskBoardBalances::default(),
        tracks: BTreeMap::new(),
        level: 150,
        period: 42,
        database_now: 1_800_000_000,
        reroll_tokens: 0,
        daily_reroll_at: 0,
        daily_reset_day: None,
        delivery_definition_refs: BTreeMap::new(),
        delivery_available: BTreeMap::new(),
        bestiary_counts: BTreeMap::new(),
    };
    let context = TaskBoardContext {
        level: view.level,
        now_unix_seconds: view.database_now,
        period: view.period,
        reset_day: None,
        creatures: &creatures,
        available_gold: 0,
        reroll_tokens: view.reroll_tokens,
        has_vocation: true,
    };
    // This seed draws the upper and lower Expert bounds in the first two slots.
    let seed = 3260_u128.to_be_bytes().to_vec();
    apply_seeded_action(
        &mut view,
        &TaskBoardAction::ChangeBountyDifficulty { difficulty: 2 },
        &context,
        seed.clone(),
    )?;
    apply_seeded_action(
        &mut view,
        &TaskBoardAction::OpenBounty,
        &context,
        seed.clone(),
    )?;
    let offers = &view.data.bounty.offers;
    // TibiaWiki's archived Task Board table gives Expert Bounties 200–400 kills.
    assert_eq!((offers[0].required, offers[1].required), (400, 200));
    // Pin the entire legacy draw sequence for seed 3260.
    let rolls: Vec<_> = offers
        .iter()
        .map(|offer| {
            (
                offer.race.as_str(),
                offer.required,
                offer.experience,
                offer.points,
                offer.grade,
            )
        })
        .collect();
    assert_eq!(
        rolls,
        [
            ("oteryn:creature.warlock", 400, 16_800, 16, 0),
            ("oteryn:creature.hydra", 200, 16_900, 16, 0),
            ("oteryn:creature.dragon", 313, 33_000, 32, 1),
        ]
    );
    assert!(
        offers
            .iter()
            .all(|offer| offer.rarity_bonus_raised_grade == Some(false))
    );
    let offer = offers[0].clone();
    apply_seeded_action(
        &mut view,
        &TaskBoardAction::SelectBounty { slot: 0 },
        &context,
        seed,
    )?;
    assert_eq!(view.data.bounty.active, Some(offer));
    Ok(())
}
