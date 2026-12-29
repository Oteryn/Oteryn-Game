use super::*;
#[test]
fn alternative_claim_group_accepts_either_member() -> Result<(), String> {
    let lowered = super::super::loader::load_embedded_quest_state("content-1")
        .map_err(|e| format!("{e:?}"))?;
    let mut catalogue = lowered.catalogue().clone();
    let quest = "oteryn:quest.bear_room_quest";
    let keys: Vec<_> = catalogue
        .completion_tracks(quest)
        .map(str::to_owned)
        .collect();
    catalogue.completion_sets.insert(
        quest.into(),
        CompletionSet {
            mint_only: false,
            finish: None,
            required_progress: BTreeMap::new(),
            groups: vec![
                vec![keys[0].clone(), keys[1].clone()],
                vec![keys[2].clone()],
            ],
        },
    );
    let transition = catalogue
        .transition("oteryn:quest-transition/kv/bear_chest3/chest")
        .ok_or("claim")?;
    for alternative in &keys[..2] {
        let stored = BTreeMap::from([(alternative.clone(), 1)]);
        let changes = catalogue
            .evaluate(transition, &stored, 0)
            .map_err(|e| format!("{e:?}"))?;
        assert!(catalogue.completes_after_claim_sets(transition, &stored, &changes));
    }
    assert!(!catalogue.completes_after_claim_sets(transition, &BTreeMap::new(), &[]));
    Ok(())
}

#[test]
fn black_knight_requires_personal_kill_even_after_both_claims() -> Result<(), String> {
    let lowered = super::super::loader::load_embedded_quest_state("content-1")
        .map_err(|e| format!("{e:?}"))?;
    let catalogue = lowered.catalogue();
    let death = catalogue
        .transition("oteryn:quest-death/black-knight")
        .ok_or("Black Knight death transition")?;
    let mut stored = BTreeMap::from([
        ("oteryn:quest-progress/kv/blackknight1/claimed".into(), 1),
        ("oteryn:quest-progress/kv/blackknight2/claimed".into(), 1),
        ("oteryn:quest-progress/black-knight/chamber".into(), 1),
    ]);
    let chest = catalogue
        .transition("oteryn:quest-transition/kv/blackknight2/chest")
        .ok_or("Black Knight chest transition")?;
    assert!(!catalogue.completes_after_claim_sets(chest, &stored, &[]));
    let changes = catalogue
        .evaluate(death, &stored, 0)
        .map_err(|e| format!("{e:?}"))?;
    assert!(catalogue.completes_after_claim_sets(death, &stored, &changes));
    stored.remove("oteryn:quest-progress/kv/blackknight1/claimed");
    assert!(!catalogue.completes_after_claim_sets(death, &stored, &changes));
    Ok(())
}

// A once-claim minted before its set existed carries no obligation, so its
// claim track stays 0 and the chest refuses a second USE.
#[test]
fn claims_minted_before_their_set_still_complete_it() -> Result<(), String> {
    let lowered = super::super::loader::load_embedded_quest_state("content-1")
        .map_err(|e| format!("{e:?}"))?;
    let catalogue = lowered.catalogue();
    let other_interaction = |quest: &str| {
        catalogue
            .transitions
            .values()
            .find(|t| t.quest == quest && !t.key.ends_with("/chest"))
            .ok_or(format!("{quest} interaction"))
    };

    // Strong Potions finishes only on the bag's chest transition.
    let quest = "oteryn:quest.strong_potions_quest";
    let bag = "oteryn:quest-progress/quest/u8_1/strong_potions/reward/claimed";
    let discovered = BTreeMap::from([(
        "oteryn:quest-progress/authored/strong-potions/stage".to_owned(),
        2,
    )]);
    let interaction = other_interaction(quest)?;
    assert!(!catalogue.completes_after_claim_sets(interaction, &discovered, &[]));
    assert_eq!(
        catalogue.unsatisfied_mint_claims(interaction, &discovered, &[], false),
        [("oteryn:reward-claim.quest.u8_1.strong_potions.reward", bag)]
    );
    // Once completed, a re-step of the discovery tile (stage 2) asks for no
    // historical claim, so it never completes the quest again.
    assert!(
        catalogue
            .unsatisfied_mint_claims(interaction, &discovered, &[], true)
            .is_empty()
    );
    assert!(catalogue.completes_after_claim_sets_with(interaction, &discovered, &[], &[bag]));
    assert!(!catalogue.completes_after_claim_sets_with(interaction, &BTreeMap::new(), &[], &[bag]));

    // Steel Helmet: one historical chest still needs the other three.
    let quest = "oteryn:quest.steel_helmet_quest";
    let chest = |n: u8| format!("oteryn:quest-progress/kv/steelhelmet{n}/claimed");
    let fourth = chest(4);
    let mut stored = BTreeMap::from([(
        "oteryn:quest-progress/authored/steel-helmet/stage".to_owned(),
        2,
    )]);
    for n in 1..=3 {
        stored.insert(chest(n), 1);
    }
    let interaction = other_interaction(quest)?;
    assert!(!catalogue.completes_after_claim_sets(interaction, &stored, &[]));
    assert_eq!(
        catalogue.unsatisfied_mint_claims(interaction, &stored, &[], false),
        [("oteryn:reward-claim.kv.steelhelmet4", fourth.as_str())]
    );
    assert!(
        catalogue
            .unsatisfied_mint_claims(interaction, &stored, &[], true)
            .is_empty()
    );
    assert!(catalogue.completes_after_claim_sets_with(interaction, &stored, &[], &[&fourth]));
    stored.remove(&chest(3));
    assert!(!catalogue.completes_after_claim_sets_with(interaction, &stored, &[], &[&fourth]));

    // Berserker Treasure: the historical pearls still need six kills.
    let death = catalogue
        .transition("oteryn:quest-death/berserker-treasure")
        .ok_or("Berserker death transition")?;
    let pearls = "oteryn:quest-progress/quest/u6_4/berserker_treasure/rewards/white_pearls/claimed";
    let kills = "oteryn:quest-progress/berserker-treasure/kills";
    for (count, completes) in [(6, true), (5, false)] {
        let stored = BTreeMap::from([(kills.to_owned(), count)]);
        assert!(!catalogue.completes_after_claim_sets(death, &stored, &[]));
        assert_eq!(
            catalogue.completes_after_claim_sets_with(death, &stored, &[], &[pearls]),
            completes,
            "{count} kills"
        );
    }
    // A claimed track leaves nothing for the store to prove.
    let claimed = BTreeMap::from([(pearls.to_owned(), 1)]);
    assert!(
        catalogue
            .unsatisfied_mint_claims(death, &claimed, &[], false)
            .is_empty()
    );
    Ok(())
}

#[test]
fn minotaur_leather_requires_its_mint_receipt() -> Result<(), String> {
    let claim = "oteryn:reward-claim.kv.minotaurleatherquest";
    let transition = "oteryn:quest-transition/kv/minotaurleatherquest/chest";
    assert_eq!(mint_transition_for_claim(claim)?, Some(transition));
    assert_eq!(required_mint_claim(transition)?, Some(claim));
    Ok(())
}

#[test]
fn every_declared_set_requires_all_groups_in_any_order() -> Result<(), String> {
    let lowered = super::super::loader::load_embedded_quest_state("content-1")
        .map_err(|e| format!("{e:?}"))?;
    let catalogue = lowered.catalogue();
    // Devil Helmet and Dragon Corpse add two source claim sets; the q115 train 2
    // Panpipe quest adds its one-group `kv/panpipe` set; Minotaur Leather adds
    // its mint-only `kv/minotaurleatherquest` set.
    let shared = parse(SHARED_CLAIM_SETS)?;
    assert_eq!(shared.len(), 38);
    assert_eq!(catalogue.completion_sets.len(), declarations()?.len());
    for quest in shared.keys() {
        // `declared_last_step_completes_with_or_without_the_chests` covers this quest.
        if quest == super::declared_last_step_tests::STORY_COMPLETED {
            continue;
        }
        let rule = &catalogue.completion_sets[quest];
        if quest == "oteryn:quest.fanfare_quest" {
            // Crystal chest.lua:1680-1687: the access key is not final loot.
            assert_eq!(
                rule.groups,
                vec![vec!["oteryn:quest-progress/kv/fanfare/claimed".to_owned()]]
            );
        } else if quest == "oteryn:quest.sanctuary_of_the_lizard_god" {
            // TibiaWiki: the Legion Helmet chest is the quest's only reward.
            assert_eq!(
                rule.groups,
                vec![vec![
                    "oteryn:quest-progress/kv/legiondawnport/claimed".to_owned()
                ]]
            );
        } else if quest == "oteryn:quest.dragon_corpse_quest" {
            assert!(rule.mint_only);
            assert_eq!(
                rule.groups,
                vec![vec![
                    "oteryn:quest-progress/kv/dragoncorpse/claimed".to_owned()
                ]]
            );
        } else if quest == "oteryn:quest.strong_potions_quest" {
            assert!(rule.mint_only);
            assert_eq!(
                rule.groups,
                vec![vec![
                    "oteryn:quest-progress/quest/u8_1/strong_potions/reward/claimed".to_owned()
                ]]
            );
        } else if quest == "oteryn:quest.panpipe_quest" {
            // q115 train 2: the lake panpipes are the quest's only once-claim.
            assert!(rule.mint_only);
            assert_eq!(
                rule.groups,
                vec![vec!["oteryn:quest-progress/kv/panpipe/claimed".to_owned()]]
            );
        } else if quest == "oteryn:quest.minotaur_leather_quest" {
            // The Minotaur Leather chest is the quest's only once-claim.
            assert!(rule.mint_only);
            assert_eq!(
                rule.groups,
                vec![vec![
                    "oteryn:quest-progress/kv/minotaurleatherquest/claimed".to_owned()
                ]]
            );
        } else if quest == "oteryn:quest.berserker_treasure_quest" {
            assert!(rule.mint_only);
            assert_eq!(
                rule.groups,
                vec![vec!["oteryn:quest-progress/quest/u6_4/berserker_treasure/rewards/white_pearls/claimed".to_owned()]]
            );
            let death = catalogue
                .transition("oteryn:quest-death/berserker-treasure")
                .ok_or("death")?;
            let mut stored = BTreeMap::from([(rule.groups[0][0].clone(), 1)]);
            assert!(!catalogue.completes_after_claim_sets(death, &stored, &[]));
            stored.extend(rule.required_progress.clone());
            assert!(catalogue.completes_after_claim_sets(death, &stored, &[]));
        } else if !rule.required_progress.is_empty()
            // These two keep the claims of their own chests, so no native mint owns them.
            && !matches!(
                quest.as_str(),
                "oteryn:quest.black_knight_quest" | "oteryn:quest.fire_axe_quest"
            )
        {
            assert!(rule.mint_only, "{quest}: native mint owns the claim");
            let groups = if quest == "oteryn:quest.wedding_ring_quest" {
                2
            } else {
                1
            };
            assert_eq!(rule.groups.len(), groups);
        } else {
            assert!(
                rule.groups.len() >= 2,
                "{quest}: independent treasure claims"
            );
        }
        // Exercise every group as the first and the last claim. Each group is
        // independently necessary.
        for shift in 0..rule.groups.len() {
            for reverse in [false, true] {
                let mut stored = rule.required_progress.clone();
                let mut last_claim = None;
                for index in 0..rule.groups.len() {
                    let position = if reverse {
                        (shift + rule.groups.len() - index) % rule.groups.len()
                    } else {
                        (shift + index) % rule.groups.len()
                    };
                    let track = &rule.groups[position][0];
                    let marker = track
                        .strip_prefix("oteryn:quest-progress/")
                        .and_then(|key| key.strip_suffix("/claimed"))
                        .ok_or("claim track")?;
                    let key = format!("oteryn:quest-transition/{marker}/chest");
                    let transition = catalogue.transition(&key).ok_or("claim transition")?;
                    last_claim = Some(transition);
                    assert_eq!(&transition.quest, quest);
                    let changes = catalogue
                        .evaluate(transition, &stored, 0)
                        .map_err(|e| format!("{e:?}"))?;
                    assert_eq!(
                        catalogue.completes_after_claim_sets(transition, &stored, &changes),
                        rule.finish.is_none() && index + 1 == rule.groups.len(),
                        "{quest}: {key}"
                    );
                    for progress in rule.required_progress.keys() {
                        let mut missing = stored.clone();
                        missing.remove(progress);
                        assert!(
                            !catalogue.completes_after_claim_sets(transition, &missing, &changes),
                            "{quest}: {progress} is independently required"
                        );
                    }
                    for change in changes {
                        stored.insert(change.track, change.after);
                    }
                }
                if let Some(finish) = &rule.finish {
                    let transition = match finish.transition.as_deref() {
                        Some(key) => catalogue.transition(key),
                        None => last_claim,
                    }
                    .ok_or("finish")?;
                    assert!(!catalogue.completes_after_claim_sets(transition, &stored, &[]));
                    stored.extend(finish.minimum_tracks.clone());
                    assert!(catalogue.completes_after_claim_sets(transition, &stored, &[]));
                }
            }
        }
    }
    Ok(())
}

#[test]
fn historical_mint_tracks_name_only_progress_gated_mint_claims() -> Result<(), String> {
    let catalogue = super::super::loader::load_embedded_quest_state("content-1")
        .map_err(|e| format!("{e:?}"))?;
    let catalogue = catalogue.catalogue();
    let tracks: Vec<_> = catalogue
        .historical_mint_tracks("oteryn:quest.skeleton_decoration_quest")
        .collect();
    assert_eq!(
        tracks,
        vec![(
            "oteryn:quest-progress/quest/u8_0/shardsof_ancient_winters/tyrsung/claimed",
            "oteryn:reward-claim.quest.u8_0.shardsof_ancient_winters.tyrsung".to_owned(),
        )]
    );
    // A mint-only set without required progress keeps its ordinary claim path.
    assert_eq!(
        catalogue
            .historical_mint_tracks("oteryn:quest.panpipe_quest")
            .count(),
        0
    );
    Ok(())
}

#[test]
fn unordered_claims_complete_only_after_all_groups() -> Result<(), String> {
    let catalogue = super::super::loader::load_embedded_quest_state("content-1")
        .map_err(|e| format!("{e:?}"))?;
    let catalogue = catalogue.catalogue();
    let mut stored = BTreeMap::new();
    for (index, marker) in ["bear_chest3", "bear_chest1", "bear_chest2"]
        .iter()
        .enumerate()
    {
        let key = format!("oteryn:quest-transition/kv/{marker}/chest");
        let transition = catalogue
            .transition(&key)
            .ok_or("missing Bear Room claim binding")?;
        let changes = catalogue
            .evaluate(transition, &stored, 0)
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(
            catalogue.completes_after_claim_sets(transition, &stored, &changes),
            index == 2
        );
        for change in changes {
            stored.insert(change.track, change.after);
        }
    }
    Ok(())
}
