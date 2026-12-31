use super::super::{is_decoration_kit, is_ground_action, is_house_transform, is_novelty, rules};
use super::*;

fn key(id: u32) -> String {
    format!("oteryn:item.tibia.i{id}")
}

fn at(id: u32, roll: u64) -> Option<Outcome> {
    use_of(id)?.outcome(roll).copied()
}

#[test]
fn clay_keeps_the_source_shares_and_grants_only_for_the_figurine() {
    let item = use_of(10_422).map(ItemUse::sides);
    assert_eq!(item, Some(10_000));
    let fate = |roll| at(10_422, roll).map(|outcome| outcome.fate);
    for (roll, id) in [
        (0, 10_425),
        (109, 10_425),
        (110, 10_424),
        (1051, 10_424),
        (1052, 10_423),
        (3537, 10_423),
    ] {
        assert_eq!(fate(roll), Some(Fate::Becomes(id)), "roll {roll}");
    }
    assert_eq!(fate(3538), Some(Fate::Removed));
    assert_eq!(fate(9999), Some(Fate::Removed));
    assert_eq!(fate(10_000), None);
    let best = at(10_422, 0).map(|outcome| (outcome.achievement, outcome.progress));
    assert_eq!(
        best,
        Some((
            Some("oteryn:achievement/clay_fighter"),
            Some(("oteryn:achievement/clay_to_fame", 5))
        ))
    );
    assert!(at(10_422, 110).is_some_and(|outcome| outcome.achievement.is_none()));
}

#[test]
fn a_piggy_bank_breaks_once_in_six_and_always_pays() {
    let rolls = (0..6)
        .filter_map(|roll| at(2995, roll))
        .map(|outcome| (outcome.fate, outcome.gift))
        .collect::<Vec<_>>();
    assert_eq!(rolls[0], (Fate::Becomes(2996), Some((3031, 1))));
    assert_eq!(rolls[1..], [(Fate::Becomes(2995), Some((3035, 1))); 5]);
    assert_eq!(at(2995, 6).map(|outcome| outcome.fate), None);
}

#[test]
fn every_doll_line_fits_a_chat_line_and_has_the_same_chance() -> Result<(), String> {
    let mut lines = 0;
    for item in dolls() {
        for roll in 0..item.sides() {
            let Some(outcome) = item.outcome(roll) else {
                return Err(format!("doll {} roll {roll}", item.id));
            };
            assert_eq!(outcome.weight, 1);
            let line = outcome.speech.unwrap_or_default();
            assert!(!line.is_empty() && line.len() <= 200, "{line}");
            lines += 1;
        }
    }
    assert_eq!(lines, 71);
    Ok(())
}

#[test]
fn only_known_items_enter_the_novelty_owner() {
    for item in uses() {
        assert!(is_novelty(&key(item.id)), "{}", item.id);
        assert!(is_ground_action(&key(item.id)), "{}", item.id);
        assert!(
            rules().is_some_and(|rules| rules.iter().all(|rule| !rule.item_ids.contains(&item.id))),
            "{} has two owners",
            item.id
        );
    }
    for id in [10_425, 2996] {
        assert!(!is_novelty(&key(id)), "{id}");
    }
}

#[test]
fn the_burning_dragon_coughs_burns_and_bites() {
    let seen = (0..5)
        .filter_map(|roll| at(6566, roll))
        .map(|outcome| (outcome.cue.map(|cue| cue.1), outcome.damage, outcome.fate))
        .collect::<Vec<_>>();
    let kept = Fate::Kept;
    assert_eq!(
        seen,
        [
            (None, None, kept),
            (None, None, kept),
            (Some(3), None, kept),
            (Some(7), None, kept),
            (Some(6), Some(1), kept),
        ]
    );
}

#[test]
fn a_worn_item_works_only_from_its_slot_and_then_rests() {
    let personal = |id, roll| at(id, roll).and_then(|outcome| outcome.personal());
    for (roll, change) in [
        (0, PersonalChange::Health(1000)),
        (1, PersonalChange::Mana(1000)),
    ] {
        let amulet = personal(22_767, roll).unwrap_or_default();
        assert_eq!(amulet.change, Some(change));
        assert_eq!(amulet.refused_at(Some(7)), None);
        for elsewhere in [None, Some(2), Some(8)] {
            assert_eq!(
                amulet.refused_at(elsewhere),
                Some(Some("You need to equip the amulet to try use it."))
            );
        }
        assert!(
            amulet
                .cooldown
                .is_some_and(|rest| rest.duration_ms == DAY_MS)
        );
    }
    let rests = (0..100)
        .filter_map(|roll| {
            let claw = personal(9392, roll)?;
            assert_eq!(claw.refused_at(Some(8)), None);
            assert_eq!(claw.refused_at(Some(9)), Some(None));
            assert_eq!(claw.refused_at(None), Some(None), "the donor says nothing");
            Some((claw.change?, claw.cooldown?.duration_ms))
        })
        .collect::<Vec<_>>();
    assert_eq!(rests.len(), 100);
    assert!(
        rests[..5]
            .iter()
            .all(|rest| *rest == (PersonalChange::Curse, DAY_MS))
    );
    assert!(
        rests[5..]
            .iter()
            .all(|rest| *rest == (PersonalChange::CurePoison, 10_000))
    );
    assert!((0..100).all(|roll| {
        at(9392, roll).is_some_and(|claw| claw.achievement.is_some() == (roll < 5))
    }));
}

#[test]
fn a_pot_of_blackjack_is_eaten_and_fills_for_ten_minutes() {
    let pot = at(11_586, 0);
    assert_eq!(pot.map(|pot| pot.fate), Some(Fate::Removed));
    let personal = pot.and_then(|pot| pot.personal()).unwrap_or_default();
    assert_eq!(personal.change, Some(PersonalChange::Health(5000)));
    assert_eq!(personal.refused_at(None), None);
    assert!(personal.cooldown.is_some_and(|rest| {
        rest.duration_ms == 600_000
            && rest.waiting.as_deref() == Some("You need to wait before using it again.")
    }));
}

#[test]
fn a_kit_is_used_where_it_lies_and_only_in_a_house() {
    for (id, _) in CATALOGUE.kits {
        assert!(is_decoration_kit(&key(id)));
        assert!(is_house_transform(&key(id)));
        assert!(is_ground_action(&key(id)));
        assert!(!is_novelty(&key(id)));
    }
}

#[test]
fn a_blessing_charm_is_spent_unless_its_blessing_is_held() {
    let charms: Vec<_> = uses()
        .iter()
        .filter(|item| {
            item.outcomes
                .iter()
                .any(|outcome| outcome.blessing.is_some())
        })
        .collect();
    assert_eq!(charms.len(), 7);
    for charm in charms {
        let outcome = &charm.outcomes[0];
        assert_eq!((charm.outcomes.len(), outcome.fate), (1, Fate::Removed));
        let granted = NoveltyEffects {
            blessing: outcome.blessing.map(str::to_owned),
            speech: outcome.speech.map(str::to_owned),
            private_speech: charm.private,
            ..effects(
                NoveltyKind::ConsumeEffect,
                charm.id,
                charm.donor,
                None,
                outcome.cue,
            )
        };
        assert!(granted.private_speech && granted.cues[0].effect_id == 2);
        assert!(granted.blessing_already_held().is_some_and(|held| {
            held.blessing.is_none()
                && held.cues.is_empty()
                && held.speech.as_deref() == Some("You already possess this blessing.")
                && held.blessing_already_held().is_none()
        }));
    }
}
