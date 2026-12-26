#[cfg(test)]
#[test]
fn hunter_sheets_admit_one_fresh_family_and_continue_an_existing_verse() -> Result<(), String> {
    let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    let callbacks = load_for(catalogue)?;
    let saved_source = BTreeMap::from([(
        "oteryn:quest-progress/quest/u7_8/hunter_outfits/hunter_music_sheet01".into(),
        1,
    )]);
    let empty = BTreeMap::new();
    for (number, item) in (1..=4).zip(6087..=6090) {
        let item = format!("oteryn:item.tibia.i{item}");
        let candidates = callbacks
            .iter()
            .filter(|row| row.carried_item.as_deref() == Some(&item))
            .collect::<Vec<_>>();
        assert_eq!(candidates.len(), 2, "{item} keeps both receipt keys");
        assert!(
            candidates.iter().all(|row| row.take.len() == 1
                && row.take[0].item == item
                && row.take[0].count == 1)
        );
        for (tracks, key) in [
            (
                &empty,
                format!("oteryn:quest-reward/chosen/hunter-outfits/verse-{number}"),
            ),
            (
                &saved_source,
                format!("oteryn:quest-reward/hunter-hymn-verse-{number}"),
            ),
        ] {
            let routed = candidates
                .iter()
                .filter(|callback| fresh_carried_source(callback, catalogue, tracks))
                .map(|callback| callback.key.as_str())
                .collect::<Vec<_>>();
            assert_eq!(routed, [key], "{item}");
        }
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn elane_has_one_fresh_addon_hand_in_and_both_receipt_keys() -> Result<(), String> {
    const CHOSEN: &str = "oteryn:quest-reward/chosen/hunter-outfits/elane-gloves";
    const LEGACY: &str = "oteryn:quest-reward/l8-hunter-elane-gloves";
    let callbacks = load()?;
    let mut fresh = callbacks
        .iter()
        .filter(|callback| matches!(callback.key.as_str(), CHOSEN | LEGACY))
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(fresh.len(), 2);
    assert!(fresh.iter().all(|callback| {
        callback.topic == 8
            && callback.requires_premium
            && callback.take.len() == 1
            && callback.take[0].item == "oteryn:item.tibia.i5875"
            && callback.take[0].count == 1
    }));
    retain_offered_callbacks(&mut fresh);
    assert_eq!(
        fresh.iter().map(|row| row.key.as_str()).collect::<Vec<_>>(),
        [CHOSEN]
    );
    assert!(fresh[0].addon_only);
    Ok(())
}

#[cfg(test)]
#[test]
fn the_common_elane_sale_is_the_only_fresh_sale_when_both_are_registered() -> Result<(), String> {
    let callbacks = load()?;
    let common = callbacks
        .iter()
        .find(|callback| {
            callback.key == "oteryn:quest-reward/chosen/hunter-outfits/elane-gloves-sale"
        })
        .ok_or("common Elane sale")?;
    let mut free_sale = common.clone();
    free_sale.key = "oteryn:quest-reward/l8-hunter-elane-gloves-sale-free".into();
    let mut legola = free_sale.clone();
    legola.npc = "oteryn:npc.legola".into();
    legola.key = "oteryn:quest-reward/l8-hunter-gloves-sale-free".into();
    let mut composed = vec![free_sale, common.clone(), legola.clone()];
    retain_offered_callbacks(&mut composed);
    assert_eq!(composed, [common.clone(), legola]);
    let payment = common.give.as_ref().ok_or("Elane sale payment")?;
    assert_eq!(
        (payment.item.as_str(), payment.count),
        ("oteryn:item.tibia.i3035", 20)
    );
    assert_eq!(common.take.len(), 1);
    assert_eq!(
        (common.take[0].item.as_str(), common.take[0].count),
        ("oteryn:item.tibia.i5875", 1)
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn orc_king_greeting_catalogue_arms_only_the_first_visit() -> Result<(), String> {
        let loaded = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = super::resolved_callbacks(loaded.catalogue())?;
        let first = callbacks
            .iter()
            .find(|row| row.key == "oteryn:quest-reward/orc-fortress/king-greeted")
            .ok_or("first Orc King greeting callback")?;
        assert_eq!(first.keywords, ["hi", "hello", "hail"]);
        assert_eq!(first.greeting_encounter.len(), 8);
        assert_eq!(first.storage.len(), 1);
        assert_eq!(
            (
                first.storage[0].minimum,
                first.storage[0].maximum,
                first.storage[0].set
            ),
            (0, 0, 1)
        );

        assert!(!first.storage[0].preserve);
        Ok(())
    }

    #[test]
    fn rookie_guard_confirmation_limits_only_new_questlines() -> Result<(), String> {
        let callbacks = super::embedded_callbacks()?;
        for (key, topic, maximum) in [
            ("rookie-start", 2, Some(5)),
            ("rookie-resume", 2, None),
            ("rookie-defence", 0, None),
        ] {
            let callback = callbacks
                .iter()
                .find(|callback| callback.key == format!("oteryn:quest-reward/{key}"))
                .ok_or_else(|| format!("missing {key}"))?;
            assert_eq!(callback.topic, topic);
            assert_eq!(callback.keywords, ["yes"]);
            assert_eq!(callback.maximum_level, maximum);
            assert_eq!(callback.minimum_level, maximum.map(|_| 1));
        }
        Ok(())
    }

    #[test]
    fn live_progress_requirements_validate_and_bind_reward_plan() -> Result<(), String> {
        let mut callback = super::load()?
            .into_iter()
            .find(|row| row.key == "oteryn:quest-reward/l12-dragon-slayer-base")
            .ok_or("Dragon Slayer reward")?;
        let legacy = super::value_plan(&callback)?;
        assert!(super::gated_binding(&callback)?.is_none());

        let mut requirements = super::ProgressRequirements {
            minimum_drome_points: Some(10_000),
            titles: vec![86],
            achievements: vec!["oteryn:achievement/reason_to_celebrate".into()],
        };
        callback.progress_requirements = Some(requirements.clone());
        super::validate_callbacks(std::slice::from_ref(&callback))?;
        assert_ne!(legacy, super::value_plan(&callback)?);
        let binding = super::gated_binding(&callback)?.ok_or("progress binding")?;

        requirements.minimum_drome_points = Some(9_999);
        callback.progress_requirements = Some(requirements.clone());
        assert_ne!(Some(binding), super::gated_binding(&callback)?);

        requirements.titles.push(86);
        callback.progress_requirements = Some(requirements);
        assert!(super::validate_callbacks(std::slice::from_ref(&callback)).is_err());
        Ok(())
    }

    #[test]
    fn reviewed_quest_saves_resume_after_content_corrections() -> Result<(), String> {
        let loaded = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|err| format!("{err:?}"))?;
        let catalogue = loaded.catalogue();
        for (quest, hash, counter) in [
            (
                "oteryn:quest.authored.top_of_the_city_quest",
                b"99c3aa00ad9d7de8643ef8f8097439e138da52df576afe3b46672ca0256a3daf",
                Some(super::super::top_of_the_city::ASSASSINS),
            ),
            (
                "oteryn:quest.sinatuki_quest",
                b"d1fabeca86e223f3804fb5809074f7105296aef22d58c79fd8b3b1e87a121423",
                Some(sinatuki::CONTRIBUTION),
            ),
            (
                "oteryn:quest.twenty_miles_beneath_the_sea_quest",
                b"5b12a2ef58a71accdc1b61967669d20138bef65e363fa65c337c89e93a262dee",
                None,
            ),
            (
                "oteryn:quest.koshei_the_deathless_quest",
                b"7f73c73a296ff0341476e2f970590fb0d2994bd2c86650beafda29309b605887",
                None,
            ),
            (
                "oteryn:quest.travora_ticket",
                b"4b02c16e3715b73fe2b18feeace0e01f5762de7440795d819f613002a5f8eaec",
                None,
            ),
        ] {
            let pin = super::super::published_quest_pins::hash(hash);
            let defaults = super::super::npc_rules::legacy_defaults(catalogue, quest, &pin)
                .ok_or_else(|| format!("missing predecessor for {quest}"))?;
            if let Some(counter) = counter {
                assert_eq!(defaults.get(counter), Some(&0), "{quest}");
            }
        }
        Ok(())
    }

    #[test]
    fn djinn_lamp_confirmations_match_yes_in_a_phrase() -> Result<(), String> {
        let callbacks = super::load()?;
        for faction in ["efreet", "marid"] {
            for (action, topic) in [("lamp-mission", 1), ("finish", 2)] {
                let key = format!("oteryn:quest-reward/l2-{faction}-{action}");
                let callback = callbacks.iter().find(|row| row.key == key).ok_or(key)?;
                assert_eq!(callback.topic, topic);
                assert!(callback.matches_keyword("yes please"));
                assert!(!callback.matches_keyword("eyes"));
            }
        }
        Ok(())
    }

    #[test]
    fn fiend_programme_requires_the_forgemaster_reward_at_every_stage() -> Result<(), String> {
        let callbacks = super::load()?;
        let catalogue = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let claimed = callbacks
            .iter()
            .filter(|callback| {
                callback
                    .world_claim
                    .as_ref()
                    .is_some_and(|claim| claim.key == "oteryn:reward-claim.nrwicked-forgemaster")
            })
            .collect::<Vec<_>>();
        assert_eq!(claimed.len(), 11);
        for (stage, addons) in [
            ("commission", None),
            ("first-token", Some(0)),
            ("second-token", Some(1)),
            ("complete", Some(3)),
        ] {
            let callback = callbacks
                .iter()
                .find(|c| c.key == format!("oteryn:quest-reward/questpc7-fiend-{stage}"))
                .ok_or("Fiend programme stage")?;
            let requirements = callback.requirements.as_ref().ok_or("Fiend requirements")?;
            assert_eq!(
                requirements
                    .owned_cosmetics
                    .first()
                    .map(|outfit| outfit.addons),
                addons,
                "{stage}"
            );
            assert_eq!(
                requirements.owned_cosmetics.len(),
                usize::from(addons.is_some()),
                "{stage}"
            );
            assert!(requirements.premium);
            assert_eq!(requirements.min_level, 250);
            assert!(requirements.completed_quests.is_empty(), "{stage}");
            let [gate] = callback.requires.as_slice() else {
                return Err(format!("{stage} needs one Forgemaster claim predicate"));
            };
            assert!(!gate.holds(catalogue.catalogue(), &std::collections::BTreeMap::new()));
            for reward in &claimed {
                let [write] = reward.storage.as_slice() else {
                    return Err("expected one Forgemaster reward write".into());
                };
                assert_eq!(write.track, gate.track);
                let tracks = std::collections::BTreeMap::from([(write.track.clone(), write.set)]);
                assert!(gate.holds(catalogue.catalogue(), &tracks), "{stage}");
            }
        }
        Ok(())
    }

    #[test]
    fn extended_quests_accept_published_character_progress() -> Result<(), String> {
        let lowered = crate::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = lowered.catalogue();
        for pin in &crate::quest::definition_pins::pins()?.published_rewards {
            let (quest, hash, defaults) = (pin.quest.as_str(), pin.hash, &pin.defaults);
            assert_ne!(catalogue.definition_hash(quest), Some(hash));
            let legacy = crate::quest::npc_rules::legacy_defaults(catalogue, quest, &hash)
                .ok_or_else(|| format!("missing published predecessor for {quest}"))?;
            assert_eq!(legacy.len(), defaults.len());
            for (track, value) in defaults {
                assert_eq!(legacy.get(track), Some(value));
            }
            assert!(crate::quest::npc_rules::legacy_defaults(catalogue, quest, &[0; 32]).is_none());
        }
        Ok(())
    }

    #[test]
    fn machinery_war_plans_mounts_the_board_and_baxters_report() -> Result<(), String> {
        let callbacks = load()?;
        let request = callbacks
            .iter()
            .find(|c| c.key == "oteryn:quest-reward/chosen/machinery-war-plans-request")
            .ok_or("Baxter's war plans offer")?;
        let report = callbacks
            .iter()
            .find(|c| c.key == "oteryn:quest-reward/chosen/machinery-war-plans-report")
            .ok_or("Baxter's war plans report")?;
        assert_eq!(request.npc, "oteryn:npc.baxter");
        assert_eq!(request.npc, report.npc);
        assert_eq!(report.keywords, ["war plans"]);
        assert_eq!(report.experience, Some(1000));
        assert!(
            report.take.is_empty(),
            "the source is a briefing, so there is no item to consume"
        );
        let phase = &report.storage[0];
        assert_eq!((phase.minimum, phase.maximum, phase.set), (2, 2, 3));
        let world = crate::quest::world_callbacks::load()?;
        for (side, x, appearance) in [("west", 32974, 8070), ("east", 32975, 8071)] {
            let key = format!("oteryn:quest-callback/authored-machinery-war-plans-{side}");
            let board = world
                .iter()
                .find(|c| c.key == key)
                .ok_or("exact war plans board")?;
            assert_eq!(board.trigger, crate::quest::world_callbacks::Trigger::Use);
            let selector = board.selector.native.as_ref().ok_or("board selector")?;
            assert_eq!(
                selector.position,
                crate::quest::world_callbacks::Position {
                    x,
                    y: 31773,
                    floor: -8
                }
            );
            assert_eq!((selector.appearance, selector.ordinal), (appearance, 2));
            assert_eq!(board.storage[0].track, phase.track);
            assert_eq!(
                (
                    board.storage[0].minimum,
                    board.storage[0].maximum,
                    board.storage[0].set
                ),
                (1, 1, 2)
            );
        }
        assert_eq!(request.minimum_level, Some(50));
        assert_eq!(
            request.storage.len(),
            1,
            "Baxter can issue all tasks before the first trip"
        );
        let briefing = &request.storage[0];
        assert_eq!(briefing.track, phase.track);
        assert_eq!(
            (briefing.minimum, briefing.maximum, briefing.set),
            (0, 0, 1)
        );
        let lowered = crate::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(
            lowered
                .catalogue()
                .transition(&report.key)
                .ok_or("live report")?
                .experience,
            Some(1000)
        );
        Ok(())
    }

    #[test]
    fn gustavo_dialogue_and_muglex_deaths_share_the_published_owner() -> Result<(), String> {
        use super::super::{death_objectives, loader, npc_rules};
        use super::{BTreeMap, NEWHAVEN_GUSTAVO_BEFORE_REWARD_CORRECTION};

        const QUEST: &str = "oteryn:quest.newhaven_quest";
        const NPC: &str = "oteryn:npc.gustavo_the_guard";
        const STAGE: &str = "oteryn:quest-progress/newhaven/protect-the-village";
        const KILLS: &str = "oteryn:quest-progress/newhaven/protect-the-village/kills";
        const ASSIGN: &str = "oteryn:quest-reward/newhaven-gustavo-assign";
        const REPORT: &str = "oteryn:quest-reward/newhaven-gustavo-turn-in";

        let lowered =
            loader::load_embedded_quest_state("content-1").map_err(|e| format!("{e:?}"))?;
        let catalogue = lowered.catalogue();
        let callbacks = super::offered_for(catalogue)?;
        let required = catalogue.track(KILLS).ok_or("Muglex counter")?.max;
        let start = callbacks.iter().find(|c| c.key == ASSIGN).ok_or(ASSIGN)?;
        for (progress, expected) in [
            (BTreeMap::new(), Some(ASSIGN)),
            (
                BTreeMap::from([(STAGE.into(), 1), (KILLS.into(), required - 1)]),
                None,
            ),
            (
                BTreeMap::from([(STAGE.into(), 1), (KILLS.into(), required)]),
                Some(REPORT),
            ),
            (
                BTreeMap::from([(STAGE.into(), 2), (KILLS.into(), required)]),
                None,
            ),
        ] {
            for keyword in &start.keywords {
                let eligible: Vec<_> = callbacks
                    .iter()
                    .filter(|callback| {
                        callback.npc == NPC
                            && callback.topic == 0
                            && callback.keywords.contains(keyword)
                            && callback
                                .requires
                                .iter()
                                .all(|gate| gate.holds(catalogue, &progress))
                            && catalogue
                                .transition(&callback.key)
                                .is_some_and(|transition| {
                                    catalogue.evaluate(transition, &progress, 0).is_ok()
                                })
                    })
                    .map(|callback| callback.key.as_str())
                    .collect();
                assert_eq!(
                    eligible,
                    expected.into_iter().collect::<Vec<_>>(),
                    "{keyword}"
                );
            }
        }

        let report = callbacks.iter().find(|c| c.key == REPORT).ok_or(REPORT)?;
        let item = report.give.as_ref().ok_or("defence reward")?;
        assert_eq!(
            (item.item.as_str(), item.count),
            ("oteryn:item.tibia.i52732", 1)
        );
        assert_eq!(
            catalogue.transition(REPORT).ok_or(REPORT)?.experience,
            Some(800)
        );
        assert_ne!(
            catalogue.definition_hash(QUEST),
            Some(NEWHAVEN_GUSTAVO_BEFORE_REWARD_CORRECTION)
        );
        assert!(
            npc_rules::legacy_defaults(
                catalogue,
                QUEST,
                &NEWHAVEN_GUSTAVO_BEFORE_REWARD_CORRECTION
            )
            .is_some_and(BTreeMap::is_empty)
        );

        let objectives: Vec<_> = death_objectives::load()?
            .iter()
            .filter(|objective| objective.quest == QUEST)
            .collect();
        assert_eq!(objectives.len(), 8);
        for (index, objective) in objectives.iter().enumerate() {
            assert_eq!(
                (objective.stage.as_str(), objective.stage_value),
                (STAGE, 1)
            );
            assert_eq!(
                (objective.counter.as_str(), i64::from(objective.required)),
                (KILLS, required)
            );
            assert!(catalogue.transition(&objective.key).is_some());
            let (minimum, maximum) = objective.area().ok_or("defence objective area")?;
            for other in &objectives[index + 1..] {
                let (other_minimum, other_maximum) =
                    other.area().ok_or("defence objective area")?;
                if objective.creature == other.creature && minimum.floor == other_minimum.floor {
                    assert!(
                        maximum.x < other_minimum.x
                            || other_maximum.x < minimum.x
                            || maximum.y < other_minimum.y
                            || other_maximum.y < minimum.y,
                        "{} overlaps {}",
                        objective.key,
                        other.key
                    );
                }
            }
        }
        Ok(())
    }

    #[test]
    fn spike_tools_require_the_selected_outpost_or_survey_area() -> Result<(), String> {
        let loaded = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let rows = load_for(loaded.catalogue())?;
        // q115 train 2 authored journeys also bind NPC areas; keep only the Spike sites.
        let parcels = rows
            .iter()
            .filter(|row| row.quest == "oteryn:quest.spike_task")
            .filter_map(|row| row.npc_area.as_ref())
            .collect::<Vec<_>>();
        assert_eq!(parcels.len(), 5);
        for area in &parcels {
            let p = area.minimum;
            assert_eq!(
                parcels
                    .iter()
                    .filter(|site| site.contains(p.x.into(), p.y.into(), -i16::from(p.floor)))
                    .count(),
                1
            );
        }
        for task in ["parcel", "temperature", "tracking"] {
            let key = format!("oteryn:quest-reward/l12-spike-{task}-accept");
            let callback = rows.iter().find(|c| c.key == key).ok_or("commission")?;
            let clock = callback.state_ops.first().ok_or("report clock")?;
            let tracks = std::collections::BTreeMap::from([(clock.track.clone(), 100_000)]);
            let catalogue = loaded.catalogue();
            let transition = catalogue.transition(&key).ok_or("acceptance")?;
            assert!(catalogue.evaluate(transition, &tracks, 172_000).is_err());
            assert!(catalogue.evaluate(transition, &tracks, 172_001).is_ok());
        }
        let readings = rows
            .iter()
            .filter(|row| row.survey.is_some())
            .collect::<Vec<_>>();
        // q115 train 2 adds the three Within the Tides celestial chart readings
        // (within_the_tides_journey.json chart-smaller-rose, chart-turtle and
        // chart-southern-crab); four before.
        assert_eq!(readings.len(), 7);
        let thermometer = readings
            .iter()
            .find(|row| row.carried_item.as_deref() == Some("oteryn:item.tibia.i19206"))
            .and_then(|row| row.survey.as_ref())
            .ok_or("thermometer survey")?;
        for player in [[0; 16], [1; 16]] {
            assert_eq!(thermometer.clue(&player, 0, 0, 32263, 32481, 13), None);
            assert!(thermometer.clue(&player, 0, 1, 32263, 32481, 13).is_some());
            assert_eq!(thermometer.clue(&player, 0, 1, 32163, 32558, 13), None);
        }
        let areas: Vec<SelfTarget> = serde_json::from_value(
            serde_json::to_value(thermometer).map_err(|e| e.to_string())?["areas"].clone(),
        )
        .map_err(|e| e.to_string())?;
        for pool_draw in [0, 1] {
            let mut hot = 0;
            for area in &areas {
                let point = area.minimum;
                let read = |id| {
                    thermometer.clue(
                        &id,
                        0,
                        pool_draw,
                        point.x.into(),
                        point.y.into(),
                        -i16::from(point.floor),
                    )
                };
                assert_eq!(read([0; 16]), read([1; 16]));
                hot += usize::from(read([0; 16]).is_none());
            }
            assert_eq!(hot, 1);
        }
        let ghost = readings
            .iter()
            .filter(|row| row.carried_item.as_deref() == Some("oteryn:item.tibia.i19205"))
            .collect::<Vec<_>>();
        assert_eq!(
            ghost
                .iter()
                .filter(|row| row.take.is_empty() && row.present.len() == 1)
                .count(),
            2
        );
        assert_eq!(ghost.iter().filter(|row| row.take.len() == 1).count(), 1);
        let detector = ghost
            .iter()
            .find(|row| row.key.ends_with("-survey-1"))
            .and_then(|row| row.survey.as_ref())
            .ok_or("first tracking survey")?;
        let player = [0; 16];
        let (x, y) = [(32197, 32527), (32327, 32572), (32217, 32661)]
            .into_iter()
            .find(|&(x, y)| detector.clue(&player, 0, 0, x, y, 8).is_none())
            .ok_or("selected tracking site")?;
        for (dx, dy, clue) in [
            (-5, 0, "The detector points to the east."),
            (5, 0, "The detector points to the west."),
            (0, -5, "The detector points to the south."),
            (0, 5, "The detector points to the north."),
        ] {
            assert_eq!(
                detector.clue(&player, 0, 0, x + dx, y + dy, 8).as_deref(),
                Some(clue)
            );
        }
        assert_eq!(detector.clue(&player, 0, 1, x, y, 8), None);
        assert!((1..=16).any(|n| detector.clue(&player, n * 72_001, 0, x, y, 8).is_some()));
        const PROGRESS: &str = "oteryn:quest-progress/spike/tracking/progress";
        const REPORTED_AT: &str = "oteryn:quest-progress/spike/tracking/reported_at";
        const REPORT_TIME: i64 = 72_001;
        const RENEWAL_TIME: i64 = REPORT_TIME + 72_001;
        let catalogue = loaded.catalogue();
        let mut tracks = BTreeMap::from([(PROGRESS.to_owned(), 4)]);
        let apply = |key: &str, tracks: &mut BTreeMap<String, i64>, now| -> Result<(), String> {
            let transition = catalogue.transition(key).ok_or(key)?;
            for change in catalogue
                .evaluate(transition, tracks, now)
                .map_err(|e| format!("{key}: {e:?}"))?
            {
                tracks.insert(change.track, change.after);
            }
            Ok(())
        };
        apply(
            "oteryn:quest-reward/l12-spike-tracking-report",
            &mut tracks,
            REPORT_TIME,
        )?;
        // Targets are derived from the report clock and only active at their survey stage.
        assert_eq!(tracks.get(PROGRESS), Some(&0));
        assert_eq!(tracks.get(REPORTED_AT), Some(&REPORT_TIME));
        for row in &ghost {
            let transition = catalogue.transition(&row.key).ok_or("survey transition")?;
            assert_eq!(
                catalogue.evaluate(transition, &tracks, REPORT_TIME),
                Err(super::super::QuestRefusal::StageMismatch)
            );
        }
        apply(
            "oteryn:quest-reward/l12-spike-tracking-accept",
            &mut tracks,
            RENEWAL_TIME,
        )?;
        let player = [7; 16];
        for (phase, sites) in [
            (
                1,
                &[(32197, 32527, 8), (32327, 32572, 8), (32217, 32661, 8)][..],
            ),
            (2, &[(32277, 32586, 9), (32171, 32669, 9)][..]),
            (3, &[(32280, 32582, 10), (32305, 32527, 10)][..]),
        ] {
            let key = format!("oteryn:quest-reward/l12-spike-tracking-survey-{phase}");
            let detector = ghost
                .iter()
                .find(|row| row.key == key)
                .and_then(|row| row.survey.as_ref())
                .ok_or("detector")?;
            let reported_at = *tracks.get(REPORTED_AT).ok_or("report clock")?;
            let renewed = detector
                .presence(&player, reported_at)
                .ok_or("renewed presence")?;
            assert!(sites.contains(&renewed), "{key}: {renewed:?}");
            assert_eq!(
                detector.clue(&player, reported_at, 0, renewed.0, renewed.1, renewed.2),
                None
            );
            apply(&key, &mut tracks, RENEWAL_TIME)?;
            let (x, y, z) = detector.presence(&player, 0).ok_or("presence")?;
            assert!(detector.clue(&player, 0, 0, x + 4, y + 4, z).is_none());
            for (distance, expected) in [
                (10, "to the east"),
                (100, "far to the east"),
                (275, "very far to the east"),
            ] {
                assert_eq!(
                    detector.clue(&player, 0, 0, x - distance, y, z),
                    Some(format!("The detector points {expected}."))
                );
            }
        }
        Ok(())
    }

    #[test]
    fn makeshift_outfit_has_no_npc_custody_or_achievement_shortcut() -> Result<(), String> {
        let loaded = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        let callbacks = load_for(catalogue)?;
        assert!(callbacks.iter().all(|callback| {
            (callback.quest != MAKESHIFT_QUEST
                || (callback.key == "oteryn:quest-reward/l11-makeshift-reconcile"
                    && callback.take.is_empty()
                    && callback.outfit.is_none()
                    && callback.achievement.is_none()
                    && callback.requires_addons
                        == vec![OutfitReward {
                            outfit: "oteryn:outfit.makeshift_warrior".into(),
                            addons: 3,
                            sex: None,
                        }]))
                && !matches!(
                    callback.carried_item.as_deref(),
                    Some(
                        "oteryn:item.tibia.i27655"
                            | "oteryn:item.tibia.i27656"
                            | "oteryn:item.tibia.i27657"
                    )
                )
        }));
        assert!(callbacks.iter().any(|callback| {
            callback.key == "oteryn:quest-reward/l11-makeshift-reconcile" && callback.completes
        }));
        for key in [MAKESHIFT_BASE_USE, MAKESHIFT_FINAL_USE] {
            assert_eq!(
                catalogue.transition(key),
                makeshift_item_transition(key).as_ref()
            );
        }
        let qualification = catalogue
            .track(MAKESHIFT_QUALIFICATION)
            .ok_or("historical Makeshift qualification")?;
        assert_eq!(qualification.quest, MAKESHIFT_QUEST);
        assert_eq!(
            (qualification.initial, qualification.min, qualification.max),
            (0, 0, 3)
        );
        assert_eq!(
            super::super::npc_rules::legacy_defaults(
                catalogue,
                MAKESHIFT_QUEST,
                &MAKESHIFT_NPC_PREDECESSOR,
            ),
            Some(&BTreeMap::from([(MAKESHIFT_QUALIFICATION.into(), 0)])),
        );
        assert!(
            super::super::npc_rules::legacy_defaults(catalogue, MAKESHIFT_QUEST, &[0; 32])
                .is_none()
        );
        Ok(())
    }

    #[test]
    fn warmaster_crest_callbacks_refuse_an_owned_target_addon() -> Result<(), String> {
        let rows = super::load()?;
        for (name, addon) in [("crest", 1), ("tribal", 2)] {
            for suffix in ["", "-complete"] {
                let key = format!("oteryn:quest-reward/l1-warmaster-{name}{suffix}");
                let callback = rows.iter().find(|row| row.key == key).ok_or(&key)?;
                assert_eq!(
                    callback.forbids_addons.as_slice(),
                    &[super::OutfitReward {
                        outfit: "oteryn:outfit.warmaster".into(),
                        addons: addon,
                        sex: None,
                    }],
                    "{key}"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn elane_glove_sale_has_repeatable_native_payment() -> Result<(), String> {
        let rows = super::load()?;
        let sale = rows
            .iter()
            .find(|row| row.key == "oteryn:quest-reward/chosen/hunter-outfits/elane-gloves-sale")
            .ok_or("missing Elane glove sale")?;
        assert!(sale.repeatable && sale.is_paid_exchange());
        assert!(sale.cosmetic_targets().next().is_none());
        assert_eq!(sale.take.len(), 1);
        assert_eq!(
            (sale.take[0].item.as_str(), sale.take[0].count),
            ("oteryn:item.tibia.i5875", 1)
        );
        let payment = sale.give.as_ref().ok_or("missing sale payment")?;
        assert_eq!(
            (payment.item.as_str(), payment.count),
            ("oteryn:item.tibia.i3035", 20)
        );
        Ok(())
    }

    #[test]
    fn reward_storage_supports_one_atomic_sixteen_track_plan() -> Result<(), String> {
        let mut callback = super::parse(include_str!(
            "../../../../../content/quests/shared-reward-callbacks.json"
        ))?
        .into_iter()
        .next()
        .ok_or("callback")?;
        callback.storage = (0..16)
            .map(|i| super::Storage {
                track: format!("oteryn:quest-progress/atomic/{i}"),
                minimum: 0,
                maximum: 0,
                set: 1,
                set_if: None,
                add: None,
                preserve: false,
                at_least: false,
                increment: false,
                read_only: false,
            })
            .collect();
        let document = |callback: &super::RewardCallback| {
            serde_json::json!({"schema": 1, "callbacks": [callback]}).to_string()
        };
        assert!(super::parse(&document(&callback)).is_ok());
        callback.storage.push(super::Storage {
            track: "oteryn:quest-progress/atomic/16".into(),
            minimum: 0,
            maximum: 0,
            set: 1,
            set_if: None,
            add: None,
            preserve: false,
            at_least: false,
            increment: false,
            read_only: false,
        });
        assert!(super::parse(&document(&callback)).is_err());
        Ok(())
    }

    #[test]
    fn paid_repeatable_key_sales_require_price_preserved_guards_and_one_key() -> Result<(), String>
    {
        let source = include_str!("../../../../../content/quests/npc-callbacks/fibula.json");
        let mut value: serde_json::Value =
            serde_json::from_str(source).map_err(|e| e.to_string())?;
        let index = value["callbacks"]
            .as_array()
            .ok_or("callbacks")?
            .iter()
            .position(|c| c["key"] == "oteryn:quest-reward/fibula-key-repeat")
            .ok_or("key sale")?;
        assert!(parse(&value.to_string()).is_ok());
        for edit in 0..7 {
            let mut invalid = value.clone();
            let c = &mut invalid["callbacks"][index];
            match edit {
                0 => c["fee"] = serde_json::Value::Null,
                1 => c["fee"]["gold"] = 0.into(),
                2 => c["give"]["key_number"] = 0.into(),
                3 => c["give"]["count"] = 2.into(),
                4 => {
                    c["give"]["contents"] =
                        serde_json::json!([{"item":"oteryn:item.tibia.i3031","count":1}])
                }
                5 => c["storage"][0]["preserve"] = false.into(),
                _ => c["achievement"] = "oteryn:achievement/backpack_tourist".into(),
            }
            assert!(
                parse(&invalid.to_string()).is_err(),
                "invalid paid sale {edit}"
            );
        }
        value["callbacks"][index]["repeatable"] = false.into();
        assert!(
            parse(&value.to_string()).is_err(),
            "ordinary rewards still need a once-only guard"
        );
        Ok(())
    }

    #[test]
    fn completed_parent_requirements_are_bounded_unique_and_read_only() -> Result<(), String> {
        let original = super::load()?
            .into_iter()
            .find(|c| c.key == "oteryn:quest-reward/l13-rift-base")
            .ok_or("Rift base")?;
        assert_eq!(
            original.requires_completed_quests,
            ["oteryn:quest.ferumbras_ascension_quest"]
        );
        let original_plan = super::value_plan(&original)?;
        let mut changed = original.clone();
        changed.requires_completed_quests.clear();
        assert_ne!(original_plan, super::value_plan(&changed)?);
        changed.requires_completed_quests = vec!["oteryn:quest.another_parent".into()];
        assert_ne!(original_plan, super::value_plan(&changed)?);
        for parents in [
            vec![original.quest.clone()],
            vec!["oteryn:quest.INVALID".into()],
            vec!["oteryn:quest.parent".into(); 2],
            (0..9).map(|i| format!("oteryn:quest.parent_{i}")).collect(),
        ] {
            let mut row = serde_json::to_value(&original).map_err(|e| e.to_string())?;
            row["requires_completed_quests"] = serde_json::json!(parents);
            assert!(
                super::parse(&serde_json::json!({"schema":1,"callbacks":[row]}).to_string())
                    .is_err()
            );
        }
        Ok(())
    }

    #[test]
    fn level_and_positive_addon_guards_preserve_one_shot_bases() -> Result<(), String> {
        let original = super::load()?
            .into_iter()
            .find(|c| c.key == "oteryn:quest-reward/l11-dream-warrior-base")
            .ok_or("level base")?;
        assert!(original.storage.is_empty());
        for edit in 0..5 {
            let mut row = serde_json::to_value(&original).map_err(|e| e.to_string())?;
            match edit {
                0 => row["minimum_level"] = 0.into(),
                1 => row["forbids_outfits"] = serde_json::json!([]),
                2 => row["forbids_outfits"] = serde_json::json!(["oteryn:outfit.knight"]),
                3 => {
                    row["requires_addons"] =
                        serde_json::json!([{"outfit":"oteryn:outfit.knight","addons":0}])
                }
                _ => row["outfit"]["sex"] = "male".into(),
            }
            assert!(
                super::parse(&serde_json::json!({"schema":1,"callbacks":[row]}).to_string())
                    .is_err(),
                "invalid level/base guard {edit}"
            );
        }
        Ok(())
    }
    #[test]
    fn carried_quest_tools_bind_exactly_one_input_and_negative_ownership() -> Result<(), String> {
        let original = super::load()?
            .into_iter()
            .find(|c| c.key == "oteryn:quest-reward/l10-brotherhood-use-follower")
            .ok_or("carried source")?;
        for edit in 0..5 {
            let mut row = serde_json::to_value(&original).map_err(|e| e.to_string())?;
            match edit {
                0 => row["carried_item"] = "oteryn:item.tibia.i769".into(),
                1 => row["take"] = serde_json::json!([]),
                2 => row["take"][0]["count"] = 2.into(),
                3 => {
                    row["give"] =
                        serde_json::json!({"item":"oteryn:item.tibia.i768","count":1,"contents":[]})
                }
                _ => {
                    row["forbids_outfits"] = serde_json::json!([
                        "oteryn:outfit.brotherhood",
                        "oteryn:outfit.brotherhood"
                    ])
                }
            }
            assert!(
                super::parse(&serde_json::json!({"schema":1,"callbacks":[row]}).to_string())
                    .is_err(),
                "invalid carried tool {edit}"
            );
        }
        Ok(())
    }
    #[test]
    fn paid_value_only_sources_require_cost_mint_and_bounded_progress() -> Result<(), String> {
        let original = load()?
            .into_iter()
            .find(|c| c.key == "oteryn:quest-reward/l9-afflicted-pouch")
            .ok_or("paid source")?;
        assert!(original.storage.is_empty());
        assert!(original.is_paid_exchange());
        for edit in 0..4 {
            let mut callback = serde_json::to_value(&original).map_err(|e| e.to_string())?;
            match edit {
                0 => callback["take"] = serde_json::json!([]),
                1 => callback["give"] = serde_json::Value::Null,
                2 => callback["achievement_progress"][0]["target"] = 0.into(),
                _ => {
                    let progress = callback["achievement_progress"][0].clone();
                    callback["achievement_progress"]
                        .as_array_mut()
                        .ok_or("progress")?
                        .push(progress);
                }
            }
            assert!(
                parse(&serde_json::json!({"schema":1,"callbacks":[callback]}).to_string()).is_err(),
                "invalid paid source case {edit}"
            );
        }
        Ok(())
    }
    use super::*;
    #[test]
    fn participant_authoring_rejects_owner_confusion_duplicates_and_invalid_sex()
    -> Result<(), String> {
        let callbacks = load()?;
        let original = callbacks
            .iter()
            .find(|c| c.key == "oteryn:quest-reward/l5-oriental-female-first-start")
            .ok_or("Oriental participant source")?;
        for edit in 0..5 {
            let mut callback = serde_json::to_value(original).map_err(|e| e.to_string())?;
            match edit {
                0 => callback["participants"][0]["quest"] = callback["quest"].clone(),
                1 => {
                    callback["participants"][0]["storage"][0]["track"] =
                        callback["storage"][0]["track"].clone()
                }
                2 => callback["creation_sex"] = "selected_appearance".into(),
                3 => {
                    let p = callback["participants"][0].clone();
                    callback["participants"]
                        .as_array_mut()
                        .ok_or("array")?
                        .push(p);
                }
                _ => {
                    let maximum = callback["participants"][0]["storage"][0]["maximum"]
                        .as_i64()
                        .ok_or("maximum")?;
                    callback["participants"][0]["storage"][0]["minimum"] =
                        maximum.checked_add(1).ok_or("maximum overflow")?.into();
                }
            }
            let doc = serde_json::json!({"schema":1,"callbacks":[callback]});
            assert!(
                parse(&doc.to_string()).is_err(),
                "invalid participant case{edit}"
            );
        }
        // Optional fields preserve legacy source/receipt serialization.
        let legacy = callbacks
            .iter()
            .find(|c| c.participants.is_empty() && c.creation_sex.is_none())
            .ok_or("legacy")?;
        let encoded = serde_json::to_value(legacy).map_err(|e| e.to_string())?;
        assert!(encoded.get("participants").is_none());
        assert!(encoded.get("creation_sex").is_none());
        Ok(())
    }

    #[test]
    fn actor_and_unowned_addon_guards_fail_closed() -> Result<(), String> {
        let original: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/quests/shared-reward-callbacks.json"
        ))
        .map_err(|e| e.to_string())?;
        for guard in [
            serde_json::json!({"requires_actor_conditions":["fire","fire"]}),
            serde_json::json!({"requires_actor_conditions":["invented"]}),
            serde_json::json!({"forbids_addons":[{"outfit":"oteryn:outfit.knight","addons":0}]}),
            serde_json::json!({"forbids_addons":[{"outfit":"oteryn:outfit.knight","addons":1},{"outfit":"oteryn:outfit.knight","addons":1}]}),
        ] {
            let mut doc = original.clone();
            for (key, value) in guard.as_object().ok_or("guard")? {
                doc["callbacks"][0][key] = value.clone();
            }
            assert!(parse(&doc.to_string()).is_err());
        }
        let legacy = load()?
            .into_iter()
            .find(|c| c.requires_actor_conditions.is_empty() && c.forbids_addons.is_empty())
            .ok_or("legacy")?;
        let value = serde_json::to_value(legacy).map_err(|e| e.to_string())?;
        assert!(value.get("requires_actor_conditions").is_none());
        assert!(value.get("forbids_addons").is_none());
        Ok(())
    }

    #[test]
    fn native_eligibility_guards_are_bounded_and_preserve_legacy_plans() -> Result<(), String> {
        let original: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/quests/shared-reward-callbacks.json"
        ))
        .map_err(|e| e.to_string())?;
        for guard in [
            serde_json::json!({"requires_premium":"yes"}),
            serde_json::json!({"requires_outfits":["oteryn:outfit.beggar","oteryn:outfit.beggar"]}),
            serde_json::json!({"requires_outfits":["untrusted"]}),
        ] {
            let mut doc = original.clone();
            let edits = guard.as_object().ok_or("guards")?;
            for (key, value) in edits {
                doc["callbacks"][0][key] = value.clone();
            }
            assert!(
                parse(&doc.to_string()).is_err(),
                "invalid native eligibility guard"
            );
        }
        let legacy = load()?
            .into_iter()
            .find(|c| !c.requires_premium && c.requires_outfits.is_empty())
            .ok_or("legacy")?;
        let value = serde_json::to_value(legacy).map_err(|e| e.to_string())?;
        assert!(value.get("requires_premium").is_none());
        assert!(value.get("requires_outfits").is_none());
        Ok(())
    }

    #[test]
    fn state_operations_and_writable_declarations_fail_closed() -> Result<(), String> {
        let source = include_str!("../../../../../content/quests/shared-reward-callbacks.json");
        let original: serde_json::Value =
            serde_json::from_str(source).map_err(|e| e.to_string())?;
        let index = original["callbacks"]
            .as_array()
            .ok_or("callbacks")?
            .iter()
            .position(|c| c.get("state_ops").is_some())
            .ok_or("operations")?;
        for case in 0..4 {
            let mut document = original.clone();
            let callback = &mut document["callbacks"][index];
            match case {
                0 => callback["state_ops"][0]["track"] = callback["storage"][0]["track"].clone(),
                1 => {
                    callback["state_ops"][0]["from"] =
                        serde_json::json!({"kind":"between","minimum":2,"maximum":1})
                }
                2 => callback["state_ops"][0]["effect"] = serde_json::json!({"kind":"execute_sql"}),
                _ => {
                    let declaration = document["tracks"]
                        .as_array_mut()
                        .ok_or("tracks")?
                        .iter_mut()
                        .find(|t| t["writable"] == true)
                        .ok_or("writable")?;
                    declaration["writable"] = false.into();
                }
            }
            assert!(
                parse(&document.to_string()).is_err(),
                "invalid operation/declaration case{case}"
            );
        }
        let legacy = load()?
            .into_iter()
            .find(|c| c.state_ops.is_empty() && c.participants.is_empty())
            .ok_or("legacy")?;
        assert!(
            serde_json::to_value(legacy)
                .map_err(|e| e.to_string())?
                .get("state_ops")
                .is_none()
        );
        Ok(())
    }

    #[test]
    fn readonly_prerequisite_uses_declared_initial_and_fresh_stored_value() -> Result<(), String> {
        let catalogue = QuestStateCatalogue::new(
            "test",
            vec![QuestTrack {
                key: "oteryn:parent".into(),
                quest: "oteryn:quest.parent".into(),
                initial: 7,
                min: 0,
                max: 8,
            }],
            vec![],
        )
        .map_err(|e| format!("{e:?}"))?;
        let requirement = TrackRequirement {
            track: "oteryn:parent".into(),
            minimum: 7,
            maximum: 7,
        };
        let mut stored = BTreeMap::new();
        assert!(requirement.holds(&catalogue, &stored));
        stored.insert(requirement.track.clone(), 6);
        assert!(!requirement.holds(&catalogue, &stored));
        stored.insert(requirement.track.clone(), 7);
        assert!(requirement.holds(&catalogue, &stored));
        assert!(
            !TrackRequirement {
                track: "oteryn:missing".into(),
                ..requirement
            }
            .holds(&catalogue, &stored)
        );
        Ok(())
    }

    #[test]
    fn slice_two_outfit_hand_ins_load_the_donor_achievement_rewards() -> Result<(), String> {
        let callbacks = load()?;
        for (name, key, outfit, addon) in [
            ("qb-barbarian-ajax-axe", "brutal_politeness", "barbarian", 1),
            ("l6-beggar-staff", "life_on_the_streets", "beggar", 2),
            (
                "l5-norseman-second-reward",
                "out_in_the_snowstorm",
                "norseman",
                2,
            ),
            ("l1-yalaharian-sage", "yalahari_of_wisdom", "yalaharian", 1),
            (
                "l1-yalaharian-villain",
                "yalahari_of_power",
                "yalaharian",
                2,
            ),
        ] {
            let callback = callbacks
                .iter()
                .find(|callback| callback.key == format!("oteryn:quest-reward/{name}"))
                .ok_or(name)?;
            assert_eq!(
                callback.achievement.as_deref(),
                Some(format!("oteryn:achievement/{key}").as_str()),
                "{name}"
            );
            assert!(
                callback
                    .cosmetic_targets()
                    .any(|reward| reward.outfit == format!("oteryn:outfit.{outfit}")
                        && reward.addons == addon)
            );
        }
        // Palimuth takes the crest with either addon (Crystal 86818a4).
        for side in ["sage", "villain"] {
            let key = format!("oteryn:quest-reward/l1-yalaharian-{side}");
            let callback = callbacks
                .iter()
                .find(|callback| callback.key == key)
                .ok_or("yalaharian addon")?;
            let [crest] = callback.take.as_slice() else {
                return Err("one crest hand-in".into());
            };
            assert_eq!(crest.item, "oteryn:item.tibia.i9041");
            assert!(callback.present.is_empty());
        }
        for (name, addon) in [("qb-warrior-shoulder", 1), ("qb-warrior-sword", 2)] {
            let callback = callbacks
                .iter()
                .find(|callback| callback.key == format!("oteryn:quest-reward/{name}"))
                .ok_or(name)?;
            assert!(
                callback.cosmetic_targets().any(
                    |reward| reward.outfit == "oteryn:outfit.warrior" && reward.addons == addon
                )
            );
        }
        Ok(())
    }

    #[test]
    fn battle_mage_loader_retains_the_published_definition() -> Result<(), String> {
        let loaded = super::super::loader::load_embedded_quest_state("battle-mage-upgrade")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        let quest = "oteryn:quest.battle_mage_outfits_quest";
        for suffix in ["book", "epaulettes"] {
            let key = format!("oteryn:quest-reward/l2-battle-mage-{suffix}-complete");
            assert!(catalogue.transition(&key).is_some(), "{key}");
            assert!(
                catalogue
                    .transition(&key)
                    .is_some_and(|transition| transition.completes),
                "either second addon completes the quest"
            );
        }
        // The production catalogue at e2750951e, before the source hand-ins.
        let published = super::super::published_quest_pins::hash(
            b"292c00bd7c415835a998f3f249239c9b0b78d2f712bd8a347cb0759bfbdc81e8",
        );
        assert_ne!(catalogue.definition_hash(quest), Some(published));
        assert_eq!(
            super::super::npc_rules::legacy_defaults(catalogue, quest, &published),
            Some(&BTreeMap::new())
        );
        let mut foreign = published;
        foreign[0] ^= 1;
        assert!(super::super::npc_rules::legacy_defaults(catalogue, quest, &foreign).is_none());
        Ok(())
    }

    #[test]
    fn slice_two_outfit_rewards_select_achievement_only_after_the_other_addon() -> Result<(), String>
    {
        let loaded = super::super::loader::load_embedded_quest_state("slice-two")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        let callbacks = offered_for(catalogue)?;
        let pins = crate::quest::definition_pins::pins()?;
        for (quest, hash) in crate::quest::definition_pins::borrowed(&pins.full_outfit_rewards) {
            assert_ne!(catalogue.definition_hash(quest), Some(hash));
            assert_eq!(
                super::super::npc_rules::legacy_defaults(catalogue, quest, &hash),
                Some(&BTreeMap::new())
            );
        }
        for (achievement, pairs) in [
            (
                "wild_warrior",
                [
                    ("qb-warrior-shoulder", "qb-warrior-sword"),
                    ("qb-warrior-sword", "qb-warrior-shoulder"),
                ],
            ),
            (
                "swift_death",
                [
                    ("l7-assassin-yarn", "l7-assassin-second"),
                    ("l7-assassin-second", "l7-assassin-yarn"),
                ],
            ),
            (
                "hunting_with_style",
                [
                    ("l8-hunter-hat", "l8-hunter-gloves"),
                    ("l8-hunter-gloves", "l8-hunter-hat"),
                ],
            ),
            (
                "in_shining_armor",
                [
                    ("knight-sword", "l7-knight-helmet-reward"),
                    ("l7-knight-helmet-reward", "knight-sword"),
                ],
            ),
            (
                "one_thousand_and_one",
                [
                    ("l5-oriental-female-comb", "l5-oriental-female-blue-cloth"),
                    ("l5-oriental-female-blue-cloth", "l5-oriental-female-comb"),
                ],
            ),
            (
                "one_thousand_and_one",
                [
                    ("l5-oriental-male-comb", "l5-oriental-male-blue-cloth"),
                    ("l5-oriental-male-blue-cloth", "l5-oriental-male-comb"),
                ],
            ),
            (
                "swashbuckler",
                [
                    ("pirate-sabre", "l4-pirate-hat"),
                    ("l4-pirate-hat", "pirate-sabre"),
                ],
            ),
            (
                "master_of_war",
                [
                    ("l1-warmaster-crest", "l1-warmaster-tribal"),
                    ("l1-warmaster-tribal", "l1-warmaster-crest"),
                ],
            ),
            (
                "peazzekeeper",
                [
                    ("l1-wayfarer-cape", "l1-wayfarer-hat"),
                    ("l1-wayfarer-hat", "l1-wayfarer-cape"),
                ],
            ),
            (
                "mystic_fabric_magic",
                [
                    ("l2-elementalist-cap", "l2-elementalist-staff"),
                    ("l2-elementalist-staff", "l2-elementalist-cap"),
                ],
            ),
        ] {
            for (name, other) in pairs {
                let callback = |name: &str| {
                    callbacks
                        .iter()
                        .find(|c| c.key == format!("oteryn:quest-reward/{name}"))
                };
                let first = callback(name).ok_or(name)?;
                let suffix =
                    if name.starts_with("l1-warmaster-") || name.starts_with("l1-wayfarer-") {
                        "complete"
                    } else {
                        "full-outfit"
                    };
                let second_key = format!("{name}-{suffix}");
                let second = callback(&second_key).ok_or(second_key.as_str())?;
                let other = callback(other).ok_or(other)?;
                let achievement = format!("oteryn:achievement/{achievement}");
                assert_eq!(
                    first.achievement.as_deref(),
                    (suffix == "complete").then_some(achievement.as_str())
                );
                assert_eq!(first.achievement_requires_full_outfit, suffix == "complete");
                assert_eq!(second.achievement.as_deref(), Some(achievement.as_str()));
                assert_eq!(
                    (
                        &first.npc,
                        &first.keywords,
                        first.topic,
                        &first.take,
                        &first.outfit,
                        &first.outfits
                    ),
                    (
                        &second.npc,
                        &second.keywords,
                        second.topic,
                        &second.take,
                        &second.outfit,
                        &second.outfits
                    )
                );
                let gate = second.requires.last().ok_or("missing completion gate")?;
                let other_completion = other
                    .storage
                    .iter()
                    .find(|step| !step.preserve && step.track == gate.track)
                    .ok_or("missing other addon transition")?;
                let first_only = first.requires.last().ok_or("missing first-addon gate")?;
                assert!(first_only.holds(catalogue, &BTreeMap::new()));
                assert!(!gate.holds(catalogue, &BTreeMap::new()));
                let completed = BTreeMap::from([(gate.track.clone(), other_completion.set)]);
                assert!(gate.holds(catalogue, &completed));
                assert!(!first_only.holds(catalogue, &completed));
            }
        }
        Ok(())
    }

    #[test]
    fn qengine_reward_callbacks_are_bounded_and_never_repeatable_value_grants() -> Result<(), String>
    {
        let source = include_str!("../../../../../content/quests/shared-reward-callbacks.json");
        let callbacks = load()?;
        assert!(callbacks.len() >= 6);
        for edit in 0..6 {
            let mut value: serde_json::Value =
                serde_json::from_str(source).map_err(|e| e.to_string())?;
            match edit {
                0 => {
                    value["callbacks"][0]["take"] =
                        serde_json::json!([{"item":"oteryn:item.tibia.i139","count":0}])
                }
                1 => {
                    value["callbacks"][0]["outfit"] =
                        serde_json::json!({"outfit":"oteryn:outfit.pirate","addons":4})
                }
                2 => value["callbacks"][0]["storage"] = serde_json::json!([]),
                3 => {
                    value["callbacks"][0]["storage"][0]["set"] =
                        value["callbacks"][0]["storage"][0]["minimum"].clone()
                }
                4 => value["callbacks"][0]["unknown"] = true.into(),
                _ => {
                    value["callbacks"][0]["take"] = serde_json::json!([{"item":"oteryn:item.tibia.i139","count":1},{"item":"oteryn:item.tibia.i139","count":1}])
                }
            }
            assert!(parse(&value.to_string()).is_err(), "case {edit}");
        }
        for (field, invalid) in [
            ("npc", "oteryn:npc."),
            ("npc", "oteryn:npc.morgan?"),
            ("quest", "oteryn:quest.BAD"),
            ("key", "oteryn:quest-reward/bad.key"),
        ] {
            let mut value: serde_json::Value =
                serde_json::from_str(source).map_err(|e| e.to_string())?;
            value["callbacks"][0][field] = invalid.into();
            assert!(parse(&value.to_string()).is_err(), "{field}={invalid}");
        }
        let mut value: serde_json::Value =
            serde_json::from_str(source).map_err(|e| e.to_string())?;
        value["callbacks"][0]["take"] =
            serde_json::json!([{"item":"oteryn:item.tibia.i3031","count":1000}]);
        assert!(
            parse(&value.to_string()).is_ok(),
            "inputs may span many stacks"
        );
        for present in [
            serde_json::json!([{"item":"oteryn:item.tibia.i9041","count":0}]),
            serde_json::json!([{"item":"oteryn:item.tibia.i9041","count":1},{"item":"oteryn:item.tibia.i9041","count":1}]),
        ] {
            let mut invalid: serde_json::Value =
                serde_json::from_str(source).map_err(|e| e.to_string())?;
            invalid["callbacks"][0]["present"] = present;
            assert!(parse(&invalid.to_string()).is_err());
        }
        let track = value["callbacks"][0]["storage"][0]["track"].clone();
        for required in [
            serde_json::json!([{"track":track,"minimum":0,"maximum":1}]),
            serde_json::json!([{"track":"oteryn:parent","minimum":2,"maximum":1}]),
            serde_json::json!([{"track":"oteryn:parent","minimum":0,"maximum":1},{"track":"oteryn:parent","minimum":0,"maximum":1}]),
        ] {
            let mut invalid: serde_json::Value =
                serde_json::from_str(source).map_err(|e| e.to_string())?;
            invalid["callbacks"][0]["requires"] = required;
            assert!(parse(&invalid.to_string()).is_err());
        }
        for edit in 0..3 {
            let mut invalid: serde_json::Value =
                serde_json::from_str(source).map_err(|e| e.to_string())?;
            match edit {
                0 => {
                    let duplicate = invalid["tracks"][0].clone();
                    invalid["tracks"]
                        .as_array_mut()
                        .ok_or("tracks")?
                        .push(duplicate);
                }
                1 => invalid["tracks"][0]["initial"] = serde_json::json!(i64::MAX),
                _ => invalid["tracks"][0]["key"] = serde_json::json!("oteryn:unused"),
            }
            assert!(
                parse(&invalid.to_string()).is_err(),
                "invalid declaration {edit}"
            );
        }
        super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        Ok(())
    }
    #[test]
    fn gated_terms_bind_level_and_value_but_not_display_text() -> Result<(), String> {
        let original = load()?
            .into_iter()
            .find(|c| c.minimum_level == Some(30))
            .ok_or("gated callback")?;
        let binding = gated_binding(&original)?.ok_or("binding")?;
        let mut changed = original.clone();
        changed.minimum_level = Some(31);
        assert_ne!(gated_binding(&changed)?, Some(binding));
        let mut changed = original.clone();
        changed.requires_premium = !changed.requires_premium;
        assert_ne!(gated_binding(&changed)?, Some(binding));
        let mut changed = original.clone();
        changed.reply = vec!["Different wording".into()];
        changed.sources = vec!["Different citation".into()];
        assert_eq!(gated_binding(&changed)?, Some(binding));
        let mut changed = original;
        changed.minimum_level = None;
        assert_eq!(gated_binding(&changed)?, None);
        let mut invalid = serde_json::to_value(changed).map_err(|e| e.to_string())?;
        invalid["minimum_level"] = 0.into();
        assert!(parse(&serde_json::json!({"schema":1,"callbacks":[invalid]}).to_string()).is_err());
        Ok(())
    }

    /// Regenerate with tools/content-schema/quest-authoring/refresh_reward_hash_baselines.py.
    #[test]
    fn sinatuki_first_hand_in_debits_the_source_quantity_and_grants_crystals() -> Result<(), String>
    {
        let callbacks: Vec<_> = load()?.into_iter().filter(sinatuki::historical).collect();
        for item in ["oteryn:item.tibia.i7158", "oteryn:item.tibia.i7159"] {
            for quantity in [99, 100, 101] {
                let carried = BTreeMap::from([(item.to_owned(), quantity)]);
                let eligible: Vec<_> = callbacks
                    .iter()
                    .filter(|callback| {
                        callback.npc == "oteryn:npc.sinatuki"
                            && callback
                                .storage
                                .iter()
                                .all(|r| (r.minimum..=r.maximum).contains(&-1))
                            && callback.inventory.iter().all(|r| r.holds(&carried))
                    })
                    .collect();
                assert_eq!(eligible.len(), 1, "{item} × {quantity}");
                let callback = eligible[0];
                assert!(callback.completes);
                assert_eq!(callback.take[0].item, item);
                assert_eq!(u64::from(callback.take[0].count), quantity.min(100));
                let reward = callback.give.as_ref().ok_or("Sinatuki crystals")?;
                assert_eq!(
                    (reward.item.as_str(), reward.count),
                    ("oteryn:item.tibia.i7290", 5)
                );
            }
        }
        Ok(())
    }

    #[test]
    fn sinatuki_mixed_feeding_and_one_final_fish() -> Result<(), String> {
        let loaded = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = super::offered_for(loaded.catalogue())?;
        let callbacks: Vec<_> = callbacks
            .iter()
            .filter(|row| row.npc == "oteryn:npc.sinatuki")
            .collect();
        for trout in 0..=99 {
            let mut held = BTreeMap::from([
                ("oteryn:item.tibia.i7158".to_owned(), trout),
                ("oteryn:item.tibia.i7159".to_owned(), 99 - trout),
            ]);
            let mut progress = BTreeMap::new();
            let mut stage = -1;
            while held.values().sum::<u64>() > 0 {
                let stack = held.iter().find(|(_, count)| **count > 0).ok_or("stack")?;
                let selected = BTreeMap::from([(stack.0.clone(), *stack.1)]);
                let rows: Vec<_> = callbacks
                    .iter()
                    .filter(|row| {
                        row.storage.iter().all(|gate| {
                            let value = progress.get(&gate.track).copied().or_else(|| {
                                loaded
                                    .catalogue()
                                    .track(&gate.track)
                                    .map(|track| track.initial)
                            });
                            value.is_some_and(|v| (gate.minimum..=gate.maximum).contains(&v))
                        }) && row.inventory.iter().all(|rule| rule.holds(&selected))
                            && row
                                .state_ops
                                .iter()
                                .all(|op| op.advisory_holds(loaded.catalogue(), &progress))
                    })
                    .collect();
                let [first] = rows.as_slice() else {
                    return Err(format!(
                        "ambiguous feeding for {trout} trout: {}",
                        rows.len()
                    ));
                };
                assert!(!first.completes && first.achievement.is_none() && first.give.is_none());
                let cost = &first.take[0];
                assert_eq!(
                    u64::from(cost.count),
                    *stack.1,
                    "each nupi feeds the selected stack"
                );
                *held.get_mut(&cost.item).ok_or("fish")? -= u64::from(cost.count);
                let changes = loaded
                    .catalogue()
                    .evaluate(
                        loaded.catalogue().transition(&first.key).ok_or("payment")?,
                        &progress,
                        1,
                    )
                    .map_err(|e| format!("{e:?}"))?;
                for change in changes {
                    progress.insert(change.track, change.after);
                }
                stage = first.storage[0].set;
            }
            assert_eq!(stage, 1);
            assert_eq!(progress.get(sinatuki::CONTRIBUTION), Some(&99));
        }
        for item in ["oteryn:item.tibia.i7158", "oteryn:item.tibia.i7159"] {
            let held = BTreeMap::from([(item.to_owned(), 1)]);
            let rows: Vec<_> = callbacks
                .iter()
                .filter(|row| {
                    row.npc == "oteryn:npc.sinatuki"
                        && row.storage[0].minimum == 1
                        && row.inventory.iter().all(|rule| rule.holds(&held))
                })
                .collect();
            let [last] = rows.as_slice() else {
                return Err(format!("missing final feeding for {item}"));
            };
            assert_eq!(last.take[0].count, 1);
            assert_eq!(last.give.as_ref().ok_or("missing shards")?.count, 5);
            assert!(last.completes && last.achievement.is_some());
        }
        Ok(())
    }

    #[test]
    fn sinatuki_repeat_hand_ins_load_at_the_completed_stage() -> Result<(), String> {
        let lowered = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = super::offered_for(lowered.catalogue())?;
        let historical = load_for(lowered.catalogue())?;
        for row in historical
            .iter()
            .filter(|row| row.npc == "oteryn:npc.sinatuki" && row.key.ends_with("-repeat"))
        {
            assert!(row.is_paid_exchange());
            assert!(matches!(row.take.as_slice(), [cost] if matches!(cost.count, 99 | 100)));
            assert!(row.give.as_ref().is_some_and(|reward| {
                reward.item == "oteryn:item.tibia.i7290" && reward.count == 5
            }));
        }
        for item in ["oteryn:item.tibia.i7158", "oteryn:item.tibia.i7159"] {
            for quantity in [99, 100, 101] {
                let carried = BTreeMap::from([(item.to_owned(), quantity)]);
                let eligible: Vec<_> = callbacks
                    .iter()
                    .filter(|callback| {
                        callback.npc == "oteryn:npc.sinatuki"
                            && callback
                                .storage
                                .iter()
                                .all(|state| (state.minimum..=state.maximum).contains(&2))
                            && callback.inventory.iter().all(|rule| rule.holds(&carried))
                    })
                    .collect();
                assert!(eligible.is_empty(), "{item} × {quantity} at stage 2");
            }
        }
        Ok(())
    }

    #[test]
    fn published_ungated_quest_hash_baseline() -> Result<(), String> {
        let lowered = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        let catalogue = lowered.catalogue();
        let outfit = "oteryn:quest.outfit_and_addon_quests";
        let (pre_citizen_pin, pre_citizen_defaults) = catalogue
            .npc_legacy
            .get(outfit)
            .ok_or("published Citizen predecessor")?;
        assert_eq!(*pre_citizen_pin, OUTFIT_TRAIN_REWARDS_BEFORE_CITIZEN);
        for (pin, tracks) in [
            (OUTFIT_TRACKS_BEFORE_CITIZEN, 51),
            (OUTFIT_REWARDS_BEFORE_CITIZEN, 52),
            (OUTFIT_PKQ4_REWARDS_BEFORE_CITIZEN, 52),
            (OUTFIT_PKQ3_REWARDS_BEFORE_CITIZEN, 58),
        ] {
            assert_ne!(catalogue.definition_hash(outfit), Some(pin));
            let defaults = super::super::npc_rules::legacy_defaults(catalogue, outfit, &pin)
                .ok_or("published Outfit defaults")?;
            assert_eq!(defaults.len(), tracks);
            assert!(
                defaults
                    .iter()
                    .all(|(key, value)| pre_citizen_defaults.get(key) == Some(value))
            );
        }
        for (key, expected) in [
            // Includes the source seal callbacks, packed counter and Siflind vial grant.
            (
                "oteryn:quest.the_ice_islands_quest",
                // The source Sven route binds the Barbarian Test and native mammoth;
                // q115 train 2 adds the Waterskin of Mead memory-crystal route and
                // keeps the mead success streak across Sven's refill
                // (8795c038 stays an accepted predecessor pin).
                "ecc550cc6a104ed087567a44323713533b933a7bddfe68369f50650736078fc9",
            ),
            (
                "oteryn:quest.the_spirit_will_get_you_quest",
                "0df1f07a25989a00e27d16a890e8598556f37bcb08deb2a3b2feab8958747414",
            ),
        ] {
            let hash = catalogue.definition_hash(key).ok_or("published quest")?;
            assert_eq!(
                hash.iter().map(|b| format!("{b:02x}")).collect::<String>(),
                expected,
                "published ungated quest {key}"
            );
        }
        Ok(())
    }

    #[test]
    fn registered_shards_preserve_each_original_record_bound() -> Result<(), String> {
        let shards = DOCUMENTS
            .iter()
            .map(|source| {
                serde_json::from_str::<Document>(source).map_err(|error| error.to_string())
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut expected = BTreeSet::new();
        for shard in &shards {
            assert!(shard.callbacks.len() <= questpc7_registry_bounds::PER_DOCUMENT);
            assert!(shard.tracks.len() <= questpc7_registry_bounds::PER_DOCUMENT);
            for callback in &shard.callbacks {
                assert!(expected.insert(callback.key.clone()), "{}", callback.key);
            }
        }
        assert!(expected.insert(colours_peer::KEY.to_owned()));
        for species in ["perch", "trout"] {
            for fish in 1..=100 {
                for phase in ["feed", "ready"] {
                    if fish < 99 || phase == "ready" {
                        assert!(expected.insert(format!(
                            "oteryn:quest-reward/sinatuki/stack-{species}-{fish}-{phase}"
                        )));
                    }
                }
            }
            assert!(expected.insert(format!("oteryn:quest-reward/sinatuki/final-{species}")));
        }
        if let Some(full) = shards
            .iter()
            .flat_map(|shard| &shard.callbacks)
            .find(|row| row.key == "oteryn:quest-reward/inquisition-vampire-hunt-dust/collect")
        {
            let hand_in = full
                .key
                .strip_suffix("/collect")
                .ok_or("Storkus collect key")?;
            let payment = full.take.first().ok_or("Storkus payment")?;
            let dust = full.storage.last().ok_or("Storkus counter")?;
            for stored in dust.minimum..dust.set {
                for count in 1..=dust.set - stored {
                    if (stored, count) != (dust.minimum, i64::from(payment.count)) {
                        assert!(expected.insert(format!("{hand_in}/deposit-{stored}-{count}")));
                    }
                }
            }
        }
        for callback in super::super::world_change_journals::npc_callbacks()? {
            assert!(expected.insert(callback.key));
        }
        for directory in ["native-reward-callbacks", "npc-callbacks"] {
            for row in crate::r4_entries::rows(directory, "callbacks")? {
                let key = row["key"].as_str().ok_or("entry callback key")?;
                assert!(expected.insert(key.to_owned()), "{key}");
            }
        }
        let registered = load()?;
        let storkus_dust = registered
            .iter()
            .filter(|callback| {
                callback
                    .key
                    .starts_with("oteryn:quest-reward/inquisition-vampire-hunt-dust")
            })
            .collect::<Vec<_>>();
        assert_eq!(storkus_dust.len(), 212);
        for callback in storkus_dust {
            let [questline, mission, dust] = callback.storage.as_slice() else {
                return Err(format!("missing Storkus stages for {}", callback.key));
            };
            let suffix = callback
                .key
                .strip_prefix("oteryn:quest-reward/inquisition-vampire-hunt-dust/")
                .ok_or("Storkus callback prefix")?;
            let (topic, keyword, saved, next, count, advances) = match suffix {
                "accept" => (9, "yes", 0, 1, 0, false),
                "collect" => (1, "yes", 1, 21, 20, false),
                "already-paid" => (0, "mission", 21, 21, 0, true),
                _ => {
                    let (saved, count) = suffix
                        .strip_prefix("deposit-")
                        .and_then(|variant| variant.split_once('-'))
                        .ok_or("Storkus deposit key")?;
                    let saved = saved.parse::<i64>().map_err(|error| error.to_string())?;
                    let count = count.parse::<u16>().map_err(|error| error.to_string())?;
                    (1, "yes", saved, saved + i64::from(count), count, false)
                }
            };
            assert_eq!(
                (callback.topic, callback.keywords.as_slice()),
                (topic, &[keyword.to_owned()][..])
            );
            assert_eq!((questline.minimum, questline.maximum), (6, 6));
            assert_eq!(
                (dust.minimum, dust.maximum, dust.set, dust.preserve),
                (saved, saved, next, advances)
            );
            assert_eq!(
                (questline.set, questline.preserve),
                (if advances { 7 } else { 6 }, !advances)
            );
            if count == 0 {
                assert!(callback.take.is_empty());
            } else {
                assert_eq!(callback.take.len(), 1);
                assert_eq!(callback.take[0].item, "oteryn:item.tibia.i5905");
                assert_eq!(callback.take[0].count, count);
            }
            assert_eq!(
                (mission.minimum, mission.maximum),
                (0, 1),
                "{}",
                callback.key
            );
            assert_eq!(
                (mission.set, mission.preserve),
                (if advances { 2 } else { 1 }, !advances)
            );
        }
        assert_eq!(registered.len(), expected.len());
        assert_eq!(
            registered
                .into_iter()
                .map(|callback| callback.key)
                .collect::<BTreeSet<_>>(),
            expected
        );
        let mut document: serde_json::Value =
            serde_json::from_str(DOCUMENTS[0]).map_err(|error| error.to_string())?;
        let callbacks = document["callbacks"].as_array_mut().ok_or("callbacks")?;
        let first = callbacks.first().ok_or("first callback")?.clone();
        while callbacks.len() <= questpc7_registry_bounds::PER_DOCUMENT {
            callbacks.push(first.clone());
        }
        assert_eq!(
            parse(&document.to_string()).err().as_deref(),
            Some("reward callback bounds")
        );
        assert_eq!(
            parse_documents(&[DOCUMENTS[0]; DOCUMENTS.len() + 1])
                .err()
                .as_deref(),
            Some("reward callback document bounds")
        );
        Ok(())
    }

    #[test]
    fn authored_shards_complete_only_the_selected_quest_and_preserve_old_plans()
    -> Result<(), String> {
        let (full_outfit, shared): (Vec<_>, Vec<_>) = parse(DOCUMENTS[0])?
            .into_iter()
            .chain(parse(OUTFIT_COMPLETIONS)?)
            .partition(|callback| callback.key.ends_with("-full-outfit"));
        assert_eq!(full_outfit.len(), 14);
        assert_eq!(parse(OUTFIT_COMPLETIONS)?.len(), 18);
        let (qb, legacy): (Vec<_>, Vec<_>) = shared.into_iter().partition(is_qb_outfit_extension);
        assert_eq!(qb.len(), 31);
        let callbacks = load()?;
        let gnomally: Vec<_> = callbacks
            .iter()
            .filter(|callback| {
                callback
                    .key
                    .starts_with("oteryn:quest-reward/gnomally-exchange-")
            })
            .collect();
        assert_eq!(gnomally.len(), 15);
        assert!(
            gnomally
                .iter()
                .all(|callback| callback.npc == "oteryn:npc.gnomally")
        );
        let cave_legacy_keys = [
            "oteryn:quest-reward/l12-cave-explorer-legacy-addon-1",
            "oteryn:quest-reward/l12-cave-explorer-legacy-addon-2",
            "oteryn:quest-reward/l12-cave-explorer-legacy-report",
        ];
        let classic = parse(include_str!(
            "../../../../../content/quests/npc-callbacks/classic-quest-rewards.json"
        ))?;
        let cave_legacy: BTreeSet<_> = classic
            .iter()
            .map(|callback| callback.key.as_str())
            .filter(|key| cave_legacy_keys.contains(key))
            .collect();
        assert_eq!(cave_legacy, BTreeSet::from(cave_legacy_keys));
        assert!(
            legacy
                .iter()
                .all(|callback| !cave_legacy_keys.contains(&callback.key.as_str()))
        );
        let post_report_pledge = "oteryn:quest-reward/l10-nightmare-join-after-report";
        assert_eq!(
            classic
                .iter()
                .filter(|callback| callback.key == post_report_pledge)
                .count(),
            1
        );
        assert!(
            legacy
                .iter()
                .all(|callback| callback.key != post_report_pledge)
        );
        let added_keys = [
            "oteryn:quest-reward/between-the-lines-phillip-accept",
            "oteryn:quest-reward/dark-trails-barazbaz-notebook",
            "oteryn:quest-reward/dark-trails-barnabas-pollen",
            "oteryn:quest-reward/dark-trails-barnabas-seance",
            "oteryn:quest-reward/dark-trails-beggar-king-sewers",
            "oteryn:quest-reward/dark-trails-elliott-sewers-permission",
            "oteryn:quest-reward/dark-trails-jacob-sewers-permission",
            "oteryn:quest-reward/dark-trails-jondrin-necrometer",
            "oteryn:quest-reward/dark-trails-marvin-archives-vote",
            "oteryn:quest-reward/dark-trails-sholley-friend",
            "oteryn:quest-reward/l10-brotherhood-dread-lord",
            "oteryn:quest-reward/l10-nightmare-lord-protector",
            "oteryn:quest-reward/l11-dream-warrior-task-base",
            "oteryn:quest-reward/l11-dream-warrior-undal-base",
            "oteryn:quest-reward/l11-dream-warrior-undal-first",
            "oteryn:quest-reward/l11-dream-warrior-undal-second",
            "oteryn:quest-reward/l2-festive-base-earned",
            "oteryn:quest-reward/l1-warmaster-crest-complete",
            "oteryn:quest-reward/l1-warmaster-tribal-complete",
            "oteryn:quest-reward/l1-wayfarer-cape-complete",
            "oteryn:quest-reward/l1-wayfarer-hat-complete",
            "oteryn:quest-reward/l10-golden-base-owned",
            "oteryn:quest-reward/l10-golden-boots-owned",
            "oteryn:quest-reward/l10-golden-helmet-owned",
            "oteryn:quest-reward/l2-wizard-flowers",
            "oteryn:quest-reward/l2-wizard-flowers-start",
            "oteryn:quest-reward/l2-wizard-legs",
            "oteryn:quest-reward/l2-wizard-mail",
            "oteryn:quest-reward/l2-wizard-shield",
            "oteryn:quest-reward/l2-wizard-skull",
            "oteryn:quest-reward/l2-wizard-start",
            "oteryn:quest-reward/l3-demon-helmet-complete",
            "oteryn:quest-reward/l3-demon-shield-complete",
            "oteryn:quest-reward/l8-hunter-elane-gloves",
            "oteryn:quest-reward/l8-hunter-elane-gloves-sale",
            "oteryn:quest-reward/l8-hunter-gloves-sale",
            "oteryn:quest-reward/m36-rock-steady-confirm",
            "oteryn:quest-reward/m36-rock-steady-first",
            "oteryn:quest-reward/m36-rock-steady-second",
            "oteryn:quest-reward/m36-rock-steady-start",
            "oteryn:quest-reward/m36-rock-steady-weapon",
        ];
        let added: BTreeSet<_> = legacy
            .iter()
            .map(|callback| callback.key.as_str())
            .filter(|key| added_keys.contains(key))
            .collect();
        assert_eq!(added, BTreeSet::from(added_keys));
        // Q03 adds the Swamp Fever medicine donation to origin/staging 06e9e18eed's 226.
        // Dark Trails adds the Doubleday probe report.
        assert_eq!(legacy.len(), 229);
        let original: Vec<_> = legacy
            .iter()
            .filter(|callback| !added_keys.contains(&callback.key.as_str()))
            .collect();
        // Dark Trails' Doubleday probe report is not one of the added keys.
        assert_eq!(original.len(), 188);
        let programmes = parse(include_str!(
            "../../../../../content/quests/npc-callbacks/questpc7-programmes.json"
        ))?;
        let wayland_exchanges = BTreeSet::from([
            "oteryn:quest-reward/questpc7-illuminated-basic",
            "oteryn:quest-reward/questpc7-illuminated-halo",
            "oteryn:quest-reward/questpc7-illuminated-insignia",
        ]);
        let actual_wayland_exchanges = programmes
            .iter()
            .filter(|callback| wayland_exchanges.contains(callback.key.as_str()))
            .map(|callback| callback.key.as_str())
            .collect::<BTreeSet<_>>();
        assert_eq!(actual_wayland_exchanges, wayland_exchanges);
        let friends_exchanges = BTreeSet::from([
            "oteryn:quest-reward/questpc7-friends-draconian-steel",
            "oteryn:quest-reward/questpc7-friends-hand-in-skirts",
            "oteryn:quest-reward/questpc7-friends-request-friendship",
        ]);
        let actual_friends_exchanges = programmes
            .iter()
            .map(|callback| callback.key.as_str())
            .filter(|key| friends_exchanges.contains(key))
            .collect::<BTreeSet<_>>();
        let owners = load()?;
        let steel: Vec<_> = owners
            .iter()
            .filter(|callback| {
                callback.npc == "oteryn:npc.a_sweaty_cyclops"
                    && callback.topic == 6
                    && callback.keywords.iter().any(|word| word == "yes")
            })
            .collect();
        assert_eq!(steel.len(), 1);
        if steel[0].key == "oteryn:quest-reward/qc-obsidian-draconian-steel" {
            assert!(actual_friends_exchanges.is_empty());
        } else {
            assert_eq!(actual_friends_exchanges, friends_exchanges);
        }
        let alternate_goldens = programmes
            .iter()
            .filter(|callback| {
                callback
                    .key
                    .starts_with("oteryn:quest-reward/questpc7-commission-golden-")
            })
            .count();
        assert_eq!(alternate_goldens, 14);
        assert_eq!(
            programmes.len()
                - actual_wayland_exchanges.len()
                - actual_friends_exchanges.len()
                - alternate_goldens,
            208
        );
        let published = published_markers::keys()?;
        for callback in &programmes {
            assert!(callback.key.starts_with("oteryn:quest-reward/questpc7-"));
            assert!(
                published.contains(&callback.key)
                    || friends_exchanges.contains(callback.key.as_str())
                    || callback
                        .key
                        .starts_with("oteryn:quest-reward/questpc7-commission-golden-")
            );
            assert!(
                !(published.contains(&callback.key)
                    && callback
                        .key
                        .starts_with("oteryn:quest-reward/questpc7-commission-golden-"))
            );
            assert!(legacy.iter().all(|old| old.key != callback.key));
        }
        for callback in original {
            let crown = callback.key == "oteryn:quest-reward/l4-royal-costume-crown";
            let completes = crown
                || matches!(
                    callback.key.as_str(),
                    "oteryn:quest-reward/l3-glooth-engineer-first-high"
                        | "oteryn:quest-reward/l3-glooth-engineer-second-after-first"
                        | "oteryn:quest-reward/l3-glooth-engineer-complete-owned"
                        | "oteryn:quest-reward/l2-battle-mage-book-complete"
                        | "oteryn:quest-reward/l2-battle-mage-epaulettes-complete"
                        | "oteryn:quest-reward/sven-mammoth-report"
                        | "oteryn:quest-reward/l10-nightmare-lord-protector"
                        | "oteryn:quest-reward/l11-issavi-second"
                        | "oteryn:quest-reward/l11-makeshift-reconcile"
                        | "oteryn:quest-reward/l10-golden-helmet"
                        | "oteryn:quest-reward/l10-golden-complete-owned"
                );
            assert_eq!(callback.completes, completes);
            assert_eq!(
                serde_json::to_value(callback)
                    .map_err(|e| e.to_string())?
                    .get("completes")
                    .is_some(),
                completes
            );
            if callback.key == "oteryn:quest-reward/l4-royal-costume-crown" {
                assert_eq!(callback.quest, "oteryn:quest.royal_costume_outfits_quest");
                assert_eq!(
                    (callback.storage[0].minimum, callback.storage[0].set),
                    (2, 3)
                );
            }
        }
        let completion = callbacks
            .iter()
            .find(|c| c.key == "oteryn:quest-reward/l6-spirit-confession")
            .ok_or("authored completion")?;
        assert!(completion.completes);
        assert_eq!(
            completion.quest,
            "oteryn:quest.the_spirit_will_get_you_quest"
        );
        assert!(completion.take.is_empty());
        assert_eq!(completion.present[0].count, 3);
        let catalogue = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        assert!(
            catalogue
                .catalogue()
                .transition(&completion.key)
                .ok_or("completion transition")?
                .completes
        );
        for callback in qb {
            assert!(
                catalogue.catalogue().transition(&callback.key).is_some(),
                "active QB outfit transition {}",
                callback.key
            );
        }
        assert!(parse_documents(&[DOCUMENTS[0], DOCUMENTS[0]]).is_err());
        let mut malformed: serde_json::Value =
            serde_json::from_str(DOCUMENTS[1]).map_err(|e| e.to_string())?;
        malformed["callbacks"][0]["completes"] = "yes".into();
        assert!(parse(&malformed.to_string()).is_err());
        Ok(())
    }
}

#[cfg(test)]
mod lane_tests {
    use super::*;
    #[test]
    fn reward_extension_preserves_native_npc_legacy_bindings() -> Result<(), String> {
        let loaded = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        assert!(
            !loaded.catalogue().npc_legacy.is_empty(),
            "adding rewards must preserve the native NPC source binding owner"
        );
        Ok(())
    }

    #[test]
    fn source_reward_predecessors_keep_saved_character_progress() -> Result<(), String> {
        let state = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = state.catalogue();
        let pins = crate::quest::definition_pins::pins()?;
        for (quest, predecessor) in crate::quest::definition_pins::borrowed(&pins.source_rewards) {
            assert_ne!(catalogue.definition_hash(quest), Some(predecessor));
            assert_eq!(
                super::super::npc_rules::legacy_defaults(catalogue, quest, &predecessor),
                Some(&BTreeMap::new()),
                "{quest} needs to accept progress persisted on the exact main base"
            );
        }
        let friends = "oteryn:quest.friends_and_traders";
        let hash = super::super::published_quest_pins::hash(
            b"0a665893aa6b602883c71bfee786a71e86b2b9d3fdbffedf0ce619f17156d223",
        );
        assert_ne!(catalogue.definition_hash(friends), Some(hash));
        let defaults = BTreeMap::from([
            (
                "oteryn:quest-progress/quest/u7_8/friends_and_traders/default_start".into(),
                0,
            ),
            (
                "oteryn:quest-progress/quest/u7_8/friends_and_traders/the_blessed_stake".into(),
                0,
            ),
            (
                "oteryn:quest-progress/quest/u7_8/friends_and_traders/the_blessed_stake_wait_time"
                    .into(),
                0,
            ),
            (
                "oteryn:quest-progress/quest/u7_8/friends_and_traders/the_mermaid_marina".into(),
                0,
            ),
            (
                "oteryn:quest-progress/quest/u7_8/friends_and_traders/the_sweaty_cyclops".into(),
                0,
            ),
            ("oteryn:quest-progress/questpc7/friends/program".into(), -1),
            (
                "oteryn:quest-progress/questpc7/friends/steel-uses".into(),
                0,
            ),
            ("oteryn:quest-progress/questpc7/friends/yarn-uses".into(), 0),
        ]);
        assert_eq!(
            super::super::npc_rules::legacy_defaults(catalogue, friends, &hash),
            Some(&defaults)
        );
        Ok(())
    }

    #[test]
    fn reward_extension_keeps_registered_predecessor_lookup_exact() -> Result<(), String> {
        let loaded = super::super::loader::parse_quest_state(
            include_str!("../../../../../content/quests/missions/quest-state.json"),
            "reward-predecessors",
        )
        .map_err(|error| format!("{error:?}"))?;
        let mut base = loaded.catalogue().clone();
        let fixture: BTreeMap<String, String> = serde_json::from_str(include_str!(
            "npc_rules/fixtures/m04_pre_completion_hashes.json"
        ))
        .map_err(|error| error.to_string())?;
        for (quest, text) in fixture {
            let mut hash = [0u8; 32];
            for (index, byte) in hash.iter_mut().enumerate() {
                *byte = u8::from_str_radix(&text[index * 2..index * 2 + 2], 16)
                    .map_err(|error| error.to_string())?;
            }
            base.predecessors.insert(
                quest,
                vec![super::super::NpcDefinitionPredecessor {
                    hash,
                    defaults: BTreeMap::new(),
                }],
            );
        }
        let expected = base.predecessors.clone();
        assert_eq!(expected.len(), 2);
        let extended = extend_document(
            base,
            parse_document(include_str!(
                "../../../../../content/quests/npc-callbacks/fibula.json"
            ))?,
        )?;
        assert!(
            extended
                .transition("oteryn:quest-reward/fibula-key-repeat")
                .is_some(),
            "the real reward extension must add its callback"
        );
        assert_eq!(extended.predecessors, expected);
        for (quest, entries) in &expected {
            for entry in entries {
                assert_eq!(
                    super::super::npc_rules::legacy_defaults(&extended, quest, &entry.hash),
                    Some(&entry.defaults)
                );
                let mut invalid = entry.hash;
                invalid[0] ^= 1;
                assert!(
                    super::super::npc_rules::legacy_defaults(&extended, quest, &invalid).is_none()
                );
                assert!(
                    super::super::npc_rules::legacy_defaults(
                        &extended,
                        "oteryn:quest.unknown_predecessor",
                        &entry.hash,
                    )
                    .is_none()
                );
            }
        }
        Ok(())
    }

    #[test]
    fn qpkg3_zalamon_binds_the_phantom_army_report() -> Result<(), String> {
        let callback = load()?
            .into_iter()
            .find(|callback| {
                callback.key == "oteryn:quest-reward/chosen/children/phantom-army-report"
            })
            .ok_or("missing live Phantom Army report")?;
        assert_eq!(callback.npc, "oteryn:npc.zalamon");
        assert_eq!(callback.keywords, ["mission"]);
        assert_eq!(callback.experience, Some(10_000));
        let item = callback.give.as_ref().ok_or("missing serpent crest")?;
        assert_eq!(
            (item.item.as_str(), item.count),
            ("oteryn:item.tibia.i10199", 1)
        );
        let effects: Vec<_> = callback
            .storage
            .iter()
            .map(|rule| (rule.track.as_str(), rule.minimum, rule.maximum, rule.set))
            .collect();
        assert_eq!(
            effects,
            [
                (
                    "oteryn:quest-progress/quest/u8_54/children_of_the_revolution/questline",
                    20,
                    20,
                    21
                ),
                (
                    "oteryn:quest-progress/quest/u8_54/children_of_the_revolution/mission05",
                    -1,
                    3,
                    3
                ),
            ]
        );
        let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        assert!(loaded.catalogue().transition(&callback.key).is_some());
        Ok(())
    }

    #[test]
    fn reward_document_tracks_equal_the_registered_ones() -> Result<(), String> {
        let source =
            include_str!("../../../../../content/quests/npc-callbacks/r4_quarry_survey.json");
        let mut value: serde_json::Value =
            serde_json::from_str(source).map_err(|error| error.to_string())?;
        let mut document = parse_document(source)?;
        // Declared, then created by the conversation storage alone.
        for declared in [true, false] {
            if !declared {
                value["tracks"] = serde_json::json!([]);
                document.tracks.clear();
            }
            let catalogue = extend_callbacks(
                QuestStateCatalogue::empty("content-1").ok_or("catalogue")?,
                document.callbacks.clone(),
                document.tracks.clone(),
            )?;
            assert!(!catalogue.tracks.is_empty());
            let expected: BTreeSet<_> = crate::r4_entries::document_tracks(&value)
                .into_iter()
                .collect();
            assert!(catalogue.tracks.keys().eq(&expected), "declared {declared}");
        }
        Ok(())
    }

    #[test]
    fn reward_amount_is_part_of_the_quest_definition_hash() -> Result<(), String> {
        let quest = super::super::grizzly_adams::QUEST;
        let document = parse_document(include_str!(
            "../../../../../content/quests/chosen-reward-callbacks.json"
        ))?;
        let reward = document
            .callbacks
            .into_iter()
            .find(|callback| callback.key == "oteryn:quest-reward/chosen/hunting-campaign")
            .ok_or("hunting campaign reward")?;
        let tracks: Vec<_> = document
            .tracks
            .into_iter()
            .filter(|track| track.quest == quest)
            .collect();
        let mut changed = reward.clone();
        changed.give.as_mut().ok_or("reward payout")?.count = 51;
        let empty = receipt_test_base::catalogue;
        let before = extend_callbacks(empty()?, vec![reward], tracks.clone())?;
        let changed = extend_callbacks(empty()?, vec![changed], tracks)?;
        assert_ne!(
            before.definition_hash(quest).ok_or("original quest hash")?,
            changed.definition_hash(quest).ok_or("mutated quest hash")?,
            "a changed payout must not reuse a running quest's pinned value plan"
        );
        Ok(())
    }

    #[test]
    fn reward_receipt_predicates_require_the_same_quest_and_declared_value() -> Result<(), String> {
        let base = receipt_test_base::catalogue()?;
        // Include every receipt-gated callback and its production receipt owner;
        // unrelated participant prerequisites are covered separately.
        let callbacks: Vec<_> = load()?
            .into_iter()
            .filter(|callback| !callback.required_receipts.is_empty())
            .collect();
        assert!(!callbacks.is_empty());
        let extend_receipts = |base| extend_callbacks(base, callbacks.clone(), vec![]);
        extend_receipts(base.clone())?;
        let transition = "oteryn:quest-transition/grizzly/report-boss-1";
        let track = super::super::grizzly_adams::storage_track(34100);
        let mut foreign_transition = base.clone();
        foreign_transition
            .transitions
            .get_mut(transition)
            .ok_or("report")?
            .quest = "oteryn:quest.foreign".into();
        assert!(extend_receipts(foreign_transition).is_err());
        let mut foreign_track = base.clone();
        foreign_track
            .tracks
            .get_mut(&track)
            .ok_or("boss track")?
            .quest = "oteryn:quest.foreign".into();
        assert!(extend_receipts(foreign_track).is_err());
        let mut bounded = base;
        bounded.tracks.get_mut(&track).ok_or("boss track")?.max = 2;
        assert!(extend_receipts(bounded).is_err());
        Ok(())
    }
}

#[cfg(test)]
mod lane_counter_tests {
    use super::*;
    #[test]
    fn service_counter_uses_real_add_owner_and_refuses_at_its_bound() -> Result<(), String> {
        let mut callback = load()?
            .into_iter()
            .find(|c| c.key.ends_with("questpc7-friends-royal-steel"))
            .ok_or("service")?;
        callback.counter.as_mut().ok_or("counter")?.maximum = 2;
        let counter = callback.counter.as_ref().ok_or("counter")?.track.clone();
        let parent = callback.storage[0].track.clone();
        let catalogue = extend_fixture_callbacks(
            QuestStateCatalogue::new("counter-test", vec![], vec![])
                .map_err(|e| format!("{e:?}"))?,
            std::slice::from_ref(&callback),
        )?;
        let transition = catalogue.transition(&callback.key).ok_or("transition")?;
        assert_eq!(
            *transition,
            primary_transition(&callback)?,
            "bound admission must validate the same counter operation as lowering"
        );
        let mut stored = BTreeMap::from([(parent.clone(), 1)]);
        for value in 1..=2 {
            let changes = catalogue
                .evaluate(transition, &stored, 0)
                .map_err(|e| format!("{e:?}"))?;
            let change = changes
                .iter()
                .find(|c| c.track == counter)
                .ok_or("missing counted receipt")?;
            assert_eq!((change.before, change.after), (value - 1, value));
            assert!(
                changes
                    .iter()
                    .any(|c| c.track == parent && c.before == 1 && c.after == 1)
            );
            stored.insert(counter.clone(), value);
        }
        assert!(
            catalogue.evaluate(transition, &stored, 0).is_err(),
            "exhausted counter cannot overflow or consume another input"
        );
        for maximum in [0, 1_000_000_000_001] {
            let mut invalid = callback.clone();
            invalid.counter.as_mut().ok_or("counter")?.maximum = maximum;
            assert!(
                parse(&serde_json::json!({"schema":1,"callbacks":[invalid]}).to_string()).is_err()
            );
        }
        callback.counter.as_mut().ok_or("counter")?.track = parent;
        assert!(
            parse(&serde_json::json!({"schema":1,"callbacks":[callback]}).to_string()).is_err(),
            "counter cannot take over its prerequisite track"
        );
        Ok(())
    }
    #[test]
    fn npc_rewards_reject_mixed_or_unbounded_backpack_outputs() -> Result<(), String> {
        let mut document: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/quests/shared-reward-callbacks.json"
        ))
        .map_err(|error| error.to_string())?;
        document["callbacks"][0]["outfit"] = serde_json::Value::Null;
        let valid = serde_json::json!({"item":"oteryn:item.tibia.i2853","count":1,
            "contents":[],"backpack_outputs":[{"item":"oteryn:item.tibia.i3034","count":1}]});
        document["callbacks"][0]["give"] = valid.clone();
        let parsed = parse(&document.to_string());
        assert!(parsed.is_ok(), "bounded backpack delivery: {parsed:?}");
        let mut mixed = valid.clone();
        mixed["contents"] = serde_json::json!([{"item":"oteryn:item.tibia.i3031","count":1}]);
        let mut excessive = valid.clone();
        excessive["backpack_outputs"] = serde_json::json!(vec![
            serde_json::json!({"item":"oteryn:item.tibia.i3034","count":1});
            20
        ]);
        let mut empty_quantity = valid;
        empty_quantity["backpack_outputs"][0]["count"] = serde_json::json!(0);
        for invalid in [mixed, excessive, empty_quantity] {
            document["callbacks"][0]["give"] = invalid;
            assert!(parse(&document.to_string()).is_err());
        }
        Ok(())
    }
    #[test]
    fn quest_fees_preserve_free_callback_identity_and_reject_coin_double_charge()
    -> Result<(), String> {
        let source = include_str!("../../../../../content/quests/shared-reward-callbacks.json");
        let mut document: serde_json::Value =
            serde_json::from_str(source).map_err(|error| error.to_string())?;
        let free = parse(source)?.remove(0);
        assert!(free.fee.is_none());
        assert!(
            serde_json::to_value(&free)
                .map_err(|error| error.to_string())?
                .get("fee")
                .is_none()
        );
        document["callbacks"][0]["fee"] = serde_json::json!({"gold":100,"include_bank":true});
        assert!(parse(&document.to_string()).is_ok());
        for gold in [0_u64, 1_000_000_000_001] {
            let mut invalid = document.clone();
            invalid["callbacks"][0]["fee"]["gold"] = gold.into();
            assert!(parse(&invalid.to_string()).is_err());
        }
        for coin in [3031, 3035, 3043] {
            let mut invalid = document.clone();
            invalid["callbacks"][0]["take"] = serde_json::json!([
                {"item":format!("oteryn:item.tibia.i{coin}"),"count":1}
            ]);
            assert!(parse(&invalid.to_string()).is_err());
        }
        Ok(())
    }

    fn state_ops_callback() -> Result<RewardCallback, String> {
        serde_json::from_value(serde_json::json!({
            "key":"oteryn:quest-reward/state_ops_test/start","quest":"oteryn:quest.state_ops_test",
            "npc":"oteryn:npc.test","keywords":["start"],"topic":0,"next_topic":0,
            "storage":[{"track":"oteryn:quest-progress/state_ops_test/stage","minimum":-1,"maximum":-1,"set":1}],
            "take":[],"give":null,"outfit":null,"achievement":null,"reply":["Start."],"sources":["test:state-ops"]
        })).map_err(|error|error.to_string())
    }

    fn clock_declaration() -> TrackDeclaration {
        TrackDeclaration {
            writable: true,
            key: "oteryn:quest-progress/state_ops_test/clock".into(),
            quest: "oteryn:quest.state_ops_test".into(),
            initial: 0,
            min: 0,
            max: i64::MAX,
            sources: vec!["test:clock".into()],
        }
    }

    fn callback_hash(
        callback: RewardCallback,
        declarations: Vec<TrackDeclaration>,
    ) -> Result<String, String> {
        let quest = callback.quest.clone();
        let catalogue = extend_callbacks(
            QuestStateCatalogue::empty("content-1").ok_or("empty catalogue")?,
            vec![callback],
            declarations,
        )?;
        Ok(catalogue
            .definition_hash(&quest)
            .ok_or("definition hash")?
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect())
    }

    #[test]
    fn free_legacy_hash_is_stable_and_fees_premium_operations_and_guards_are_bound()
    -> Result<(), String> {
        let legacy = state_ops_callback()?;
        // Snapshot computed from the pre-port reward tuple and version2 quest encoding.
        let baseline = callback_hash(legacy.clone(), Vec::new())?;
        assert_eq!(
            baseline,
            "4a17ff7834109f75619e0aac06f022d0485ef3a7f9ca89973479c244c4d7ffea"
        );
        let encoded = serde_json::to_value(&legacy).map_err(|error| error.to_string())?;
        for omitted in ["state_ops", "fee", "requires_premium"] {
            assert!(encoded.get(omitted).is_none());
        }
        let mut paid = legacy.clone();
        paid.fee = Some(MonetaryFee {
            gold: 50,
            include_bank: false,
        });
        let first = callback_hash(paid.clone(), Vec::new())?;
        assert_ne!(first, baseline);
        paid.fee.as_mut().ok_or("fee")?.gold = 51;
        assert_ne!(callback_hash(paid.clone(), Vec::new())?, first);
        paid.fee = Some(MonetaryFee {
            gold: 50,
            include_bank: true,
        });
        assert_ne!(callback_hash(paid, Vec::new())?, first);
        let mut premium = legacy.clone();
        premium.requires_premium = true;
        assert_ne!(callback_hash(premium, Vec::new())?, baseline);
        let clock = clock_declaration();
        let mut operation = legacy;
        operation.state_ops.push(StateOperation {
            track: clock.key.clone(),
            from: StateCondition::ElapsedLessThan { seconds: 1800 },
            effect: StateMutation::Add { value: 0 },
        });
        let with_guard = callback_hash(operation.clone(), vec![clock.clone()])?;
        operation.state_ops[0].from = StateCondition::ElapsedLessThan { seconds: 1801 };
        assert_ne!(
            callback_hash(operation.clone(), vec![clock.clone()])?,
            with_guard
        );
        operation.state_ops[0].from = StateCondition::ElapsedLessThan { seconds: 1800 };
        operation.state_ops[0].effect = StateMutation::SetNow;
        assert_ne!(callback_hash(operation, vec![clock])?, with_guard);
        Ok(())
    }

    #[test]
    fn state_operations_require_exact_writable_owned_declarations() -> Result<(), String> {
        let mut callback = state_ops_callback()?;
        let clock = clock_declaration();
        callback.state_ops.push(StateOperation {
            track: clock.key.clone(),
            from: StateCondition::Any,
            effect: StateMutation::SetNow,
        });
        assert!(callback_hash(callback.clone(), Vec::new()).is_err());
        callback_hash(callback.clone(), vec![clock.clone()])?;
        let mut foreign = clock.clone();
        foreign.quest = "oteryn:quest.other".into();
        assert!(callback_hash(callback.clone(), vec![foreign]).is_err());
        let mut untyped = clock.clone();
        untyped.initial = -1;
        untyped.min = -1;
        assert!(callback_hash(callback.clone(), vec![untyped]).is_err());
        let serialized = serde_json::to_value(&callback).map_err(|error| error.to_string())?;
        let mut document = serde_json::json!({"schema":1,"tracks":[{"writable":true,"key":clock.key,"quest":clock.quest,"initial":0,"min":0,"max":i64::MAX,"sources":["test:clock"]}],"callbacks":[serialized]});
        parse_document(&document.to_string())?;
        for edit in 0..4 {
            let mut invalid = document.clone();
            match edit {
                0 => invalid["tracks"][0]["writable"] = false.into(),
                1 => invalid["tracks"][0]["quest"] = "oteryn:quest.other".into(),
                2 => invalid["tracks"][0]["initial"] = (-1).into(),
                _ => {
                    invalid["callbacks"][0]["state_ops"][0]["track"] =
                        invalid["callbacks"][0]["storage"][0]["track"].clone()
                }
            }
            assert!(
                parse_document(&invalid.to_string()).is_err(),
                "invalid declaration/operator case {edit}"
            );
        }
        document["tracks"] = serde_json::json!([]);
        let undeclared = parse_document(&document.to_string())?;
        assert!(
            extend_callbacks(
                QuestStateCatalogue::empty("content-1").ok_or("empty")?,
                undeclared.callbacks,
                undeclared.tracks
            )
            .is_err()
        );
        Ok(())
    }
    #[test]
    fn rottin_lucky_loop_weighted_bundles_bind_the_value_plan() -> Result<(), String> {
        let mut callback = parse(DOCUMENTS[0])?
            .into_iter()
            .find(|callback| !callback.storage.is_empty() && callback.give.is_some())
            .ok_or("published item callback")?;
        let bundle = |item: &str, count, additional| ItemReward {
            premium: false,
            item: item.into(),
            count,
            contents: Vec::new(),
            key_number: None,
            backpack_outputs: Vec::new(),
            text: None,
            additional,
        };
        let platinum = "oteryn:item.tibia.i3035";
        callback.give = Some(bundle(platinum, 5, vec![]));
        let baseline = value_plan(&callback)?;
        let fixed_transition = primary_transition(&callback)?;
        callback.weighted_rewards = vec![
            WeightedReward {
                chance: 9,
                reward: bundle(
                    platinum,
                    3,
                    vec![ItemAmount {
                        item: "oteryn:item.tibia.i3053".into(),
                        count: 1,
                        fluid_subtype: None,
                    }],
                ),
            },
            WeightedReward {
                chance: 1,
                reward: bundle("oteryn:item.tibia.i12260", 1, vec![]),
            },
        ];
        assert!(callback.valid_weighted_rewards());
        assert_ne!(value_plan(&callback)?, baseline);
        assert_ne!(primary_transition(&callback)?, fixed_transition);
        assert!(published_markers::needs_marker(
            &callback,
            &published_markers::keys()?
        ));
        for percentile in 0..100 {
            let reward = callback.reward_for_percentile(percentile).ok_or("bundle")?;
            match percentile {
                90..=98 => {
                    assert_eq!((&*reward.item, reward.count), (platinum, 3));
                    assert_eq!(&reward.additional[0].item, "oteryn:item.tibia.i3053");
                }
                99 => assert_eq!(&reward.item, "oteryn:item.tibia.i12260"),
                _ => assert_eq!((&*reward.item, reward.count), (platinum, 5)),
            }
        }
        assert!(callback.reward_for_percentile(100).is_none());
        let weighted_transition = primary_transition(&callback)?;
        callback.weighted_rewards[0].chance = 8;
        assert_ne!(primary_transition(&callback)?, weighted_transition);
        callback.weighted_rewards[0].chance = 99;
        assert!(!callback.valid_weighted_rewards());

        callback.uniform_rewards = true;
        assert!(!callback.valid_weighted_rewards());
        callback.weighted_rewards[0].chance = 1;
        assert!(callback.valid_weighted_rewards());
        assert_eq!(callback.reward_draws(), 3);
        let counts: Vec<_> = (0..4)
            .map(|draw| {
                callback
                    .reward_for_percentile(draw)
                    .map(|reward| reward.count)
            })
            .collect();
        assert_eq!(counts, [Some(5), Some(3), Some(1), None]);
        let uniform = primary_transition(&callback)?;
        callback.uniform_rewards = false;
        assert_ne!(primary_transition(&callback)?, uniform);

        // Only a corpse that stays as it is may give a drawn bundle to a carried tool.
        callback.carried_item = Some("oteryn:item.tibia.i5908".into());
        callback.carried_exchange = false;
        assert!(!callback.valid_weighted_rewards());
        callback.take.clear();
        callback.corpse_target = Some(CorpseTarget {
            appearance: 8133,
            maximum_age_ms: 310_000,
            transform: None,
            advance_decay: false,
        });
        assert!(callback.valid_weighted_rewards());
        if let Some(target) = &mut callback.corpse_target {
            target.advance_decay = true;
        }
        assert!(!callback.valid_weighted_rewards());
        Ok(())
    }

    #[test]
    fn published_marker_compatibility_keeps_new_value_terms_bound() -> Result<(), String> {
        let published = published_markers::keys()?;
        let callback = parse(DOCUMENTS[0])?
            .into_iter()
            // An empty catalogue declares no foreign prerequisite tracks.
            .find(|callback| {
                !callback.storage.is_empty()
                    && callback.give.is_some()
                    && callback.requires.is_empty()
            })
            .ok_or("published item callback")?;
        assert!(!published_markers::needs_marker(&callback, &published));
        let before = callback_hash(callback.clone(), Vec::new())?;
        let mut occurrence = callback.clone();
        occurrence.per_occurrence_mint = true;
        assert!(published_markers::needs_marker(&occurrence, &published));
        assert_ne!(callback_hash(occurrence, Vec::new())?, before);
        let mut carried = callback.clone();
        carried.carried_exchange = true;
        assert!(published_markers::needs_marker(&carried, &published));
        let mut outputs = callback.clone();
        outputs
            .give
            .as_mut()
            .ok_or("give")?
            .backpack_outputs
            .push(ItemAmount {
                item: "oteryn:item.tibia.i3031".into(),
                count: 1,
                fluid_subtype: None,
            });
        assert!(published_markers::needs_marker(&outputs, &published));
        let mut receipt = callback;
        receipt.required_receipts.push(ReceiptPredicate {
            transition: "oteryn:quest-reward/fixture".into(),
            track: "oteryn:quest-progress/fixture/stage".into(),
            value: 1,
        });
        assert!(published_markers::needs_marker(&receipt, &published));
        let chosen = parse(include_str!(
            "../../../../../content/quests/chosen-reward-callbacks.json"
        ))?
        .into_iter()
        .next()
        .ok_or("chosen")?;
        assert!(published_markers::needs_marker(&chosen, &published));
        assert!(published_markers::needs_marker(
            &state_ops_callback()?,
            &published
        ));
        Ok(())
    }

    #[test]
    fn occurrence_mint_is_explicit_portable_and_part_of_the_value_hash() -> Result<(), String> {
        let mut callback = load()?
            .into_iter()
            .find(|c| c.key.ends_with("/venore-daily/maintenance/accept"))
            .ok_or("accept")?;
        let legacy = value_plan(&callback)?;
        let encoded = serde_json::to_value(&callback).map_err(|e| e.to_string())?;
        assert!(encoded.get("per_occurrence_mint").is_none());
        callback.per_occurrence_mint = true;
        assert_ne!(legacy, value_plan(&callback)?);
        let document = serde_json::json!({"schema":1,"callbacks":[callback]});
        assert!(parse(&document.to_string()).is_ok());
        for case in 0..3 {
            let mut bad = document.clone();
            match case {
                0 => bad["callbacks"][0]["give"] = serde_json::Value::Null,
                1 => {
                    bad["callbacks"][0]["outfit"] =
                        serde_json::json!({"outfit":"oteryn:outfit.revenant","addons":0})
                }
                _ => bad["callbacks"][0]["per_occurrence_mint"] = "true".into(),
            }
            assert!(
                parse(&bad.to_string()).is_err(),
                "occurrence option case {case}"
            );
        }
        callback.per_occurrence_mint = false;
        assert_eq!(legacy, value_plan(&callback)?);
        Ok(())
    }
}

#[cfg(test)]
mod world_track_owner_tests {
    use super::*;

    #[test]
    fn world_only_track_declarations_preserve_exact_quest_ownership() -> Result<(), String> {
        let source = include_str!("../../../../../content/quests/chosen-reward-callbacks.json");
        let document = parse_document(source)?;
        assert!(
            document
                .tracks
                .iter()
                .any(|track| track.key == "oteryn:quest-progress/chosen/winterlight/stage")
        );
        let mut wrong: serde_json::Value =
            serde_json::from_str(source).map_err(|e| e.to_string())?;
        let track = wrong["tracks"]
            .as_array_mut()
            .ok_or("tracks")?
            .iter_mut()
            .find(|track| track["key"] == "oteryn:quest-progress/chosen/winterlight/stage")
            .ok_or("stage")?;
        track["quest"] = "oteryn:quest.authored.venore_daily_tasks_quest".into();
        let wrong = serde_json::to_string(&wrong).map_err(|e| e.to_string())?;
        assert!(
            parse_document(&wrong).is_err(),
            "world/death ownership cannot be reassigned by a declaration"
        );
        Ok(())
    }
}

#[cfg(test)]
mod outfit_reward_predecessor_tests {
    use super::*;

    const QUEST: &str = "oteryn:quest.outfit_and_addon_quests";

    fn fixture() -> Result<(QuestStateCatalogue, QuestStateCatalogue), String> {
        let lowered = super::super::loader::parse_quest_state(
            include_str!("../../../../../content/quests/missions/quest-state.json"),
            "outfit-predecessor",
        )
        .map_err(|error| format!("{error:?}"))?;
        let bindings = lowered
            .catalogue()
            .tracks
            .keys()
            .filter_map(|key| {
                lowered
                    .source_track(key)
                    .map(|source| (key.clone(), source.to_owned()))
            })
            .collect();
        let before = declare_tracks(lowered.catalogue().clone())?;
        let active = super::super::npc_rules::extend(before.clone(), &bindings)?;
        Ok((before, active))
    }

    #[test]
    fn outfit_accepts_exact_main_active_definition() -> Result<(), String> {
        let loaded = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        for hash in [MAIN_OUTFIT_DEFINITION, OUTFIT_BEFORE_SOURCE_ACTIONS] {
            assert_ne!(catalogue.definition_hash(QUEST), Some(hash));
            assert_eq!(
                super::super::npc_rules::legacy_defaults(catalogue, QUEST, &hash),
                Some(&BTreeMap::new())
            );
        }
        Ok(())
    }

    #[test]
    fn sams_backpack_keeps_the_exact_published_definition() -> Result<(), String> {
        let loaded = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        let quest = "oteryn:quest.sam_s_old_backpack_quest";
        let hash = SAMS_BACKPACK_BEFORE_KROOX_ALIAS;
        assert_ne!(catalogue.definition_hash(quest), Some(hash));
        assert_eq!(
            super::super::npc_rules::legacy_defaults(catalogue, quest, &hash),
            Some(&BTreeMap::new())
        );
        Ok(())
    }

    fn complete_rewards(before: &QuestStateCatalogue) -> Result<QuestStateCatalogue, String> {
        let mut document = embedded_document(&[], &[])?;
        assert_eq!(
            document
                .callbacks
                .iter()
                .filter(|callback| callback.quest == QUEST)
                .count(),
            // 114 retained rows, 31 QB rows, nine Hunter callbacks, 14
            // later full-outfit branches. Chondur's four commission callbacks and the
            // Dream Warden commission callback are held.
            169
        );
        document.callbacks.retain(|callback| {
            !later_outfit_reward(callback) && !callback.key.ends_with("-full-outfit")
        });
        document.callbacks = document
            .callbacks
            .into_iter()
            .map(citizen_era_outfit_reward)
            .collect();
        let owned = document
            .callbacks
            .iter()
            .filter(|callback| callback.quest == QUEST)
            .count();
        assert_eq!(owned, 114);
        let participants = document
            .callbacks
            .iter()
            .flat_map(|callback| {
                callback
                    .participants
                    .iter()
                    .enumerate()
                    .filter(|(_, participant)| participant.quest == QUEST)
                    .map(move |(index, _)| participant_key(&callback.key, index))
            })
            .collect::<BTreeSet<_>>();
        assert_eq!(
            participants,
            BTreeSet::from([
                "oteryn:quest-reward/l5-norseman-base/participant/0".into(),
                "oteryn:quest-reward/l5-norseman-first-reward/participant/0".into(),
                "oteryn:quest-reward/l5-norseman-second-reward/participant/0".into(),
                "oteryn:quest-reward/l6-citizen-rook-backpack/participant/0".into(),
                "oteryn:quest-reward/l6-citizen-rook-backpack-start/participant/0".into(),
            ])
        );
        extend_callbacks(
            before.clone(),
            document
                .callbacks
                .into_iter()
                .filter(|callback| {
                    callback.quest == QUEST
                        || callback
                            .participants
                            .iter()
                            .any(|participant| participant.quest == QUEST)
                })
                .collect(),
            document
                .tracks
                .into_iter()
                .filter(|track| !later_outfit_track(&track.key))
                .collect(),
        )
    }

    #[test]
    fn outfit_reward_predecessors_keep_full_pins_defaults_and_active_definitions()
    -> Result<(), String> {
        let (before, mut active) = fixture()?;
        let old_active = active.clone();
        let declared = active
            .npc_legacy
            .get(QUEST)
            .ok_or("captured Outfit")?
            .clone();
        let rewards = complete_rewards(&before)?;
        let full_hash = rewards.definition_hash(QUEST).ok_or("full Outfit")?;
        let full_defaults = rewards
            .tracks
            .values()
            .filter(|track| track.quest == QUEST)
            .map(|track| (track.key.clone(), track.initial))
            .collect::<BTreeMap<_, _>>();
        let hex = |hash: &[u8; 32]| {
            hash.iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        };
        assert_eq!(
            hex(&declared.0),
            "8ae9fff068d9af51c1be88777aad3ac82e5c6551314a5ac185b17ce766a6ef1f"
        );
        assert_eq!(
            hex(&full_hash),
            "97baa2233c218843fe0f6064ba4c8d4d79e079ffe1e229a7ffc59afe23042d2f"
        );
        assert_eq!((declared.1.len(), full_defaults.len()), (51, 52));
        assert!(
            declared
                .1
                .iter()
                .all(|(key, value)| full_defaults.get(key) == Some(value))
        );
        let navigator = "oteryn:quest-progress/navigator";
        assert!(!declared.1.contains_key(navigator));
        assert_eq!(full_defaults.get(navigator), Some(&-1));

        retain_outfit_reward_predecessor(before.clone(), &mut active)?;
        assert_eq!(
            active.npc_legacy.get(QUEST),
            Some(&(full_hash, full_defaults.clone()))
        );
        for (hash, defaults) in [(&declared.0, &declared.1), (&full_hash, &full_defaults)] {
            assert_eq!(
                super::super::npc_rules::legacy_defaults(&active, QUEST, hash),
                Some(defaults)
            );
            let mut altered = *hash;
            altered[0] ^= 1;
            assert!(super::super::npc_rules::legacy_defaults(&active, QUEST, &altered).is_none());
            for foreign in [
                "oteryn:quest.the_ice_islands_quest",
                "oteryn:quest.foreign",
                "oteryn:quest.dawnport_quest",
            ] {
                assert!(super::super::npc_rules::legacy_defaults(&active, foreign, hash).is_none());
            }
            // The durable consumers fill only missing rows with these defaults.
            let track = rewards
                .tracks
                .values()
                .find(|track| {
                    track.quest == QUEST
                        && defaults.contains_key(&track.key)
                        && track.initial != track.max
                })
                .ok_or("existing progress track")?;
            let key = &track.key;
            let mut stored = BTreeMap::from([(key.clone(), track.max)]);
            for (key, value) in defaults {
                stored.entry(key.clone()).or_insert(*value);
            }
            assert_eq!(stored.get(key), Some(&track.max));
            assert!(
                defaults
                    .iter()
                    .filter(|(other, _)| *other != key)
                    .all(|(key, value)| stored.get(key) == Some(value))
            );
        }

        let mut without_compatibility = active.clone();
        without_compatibility.npc_legacy = old_active.npc_legacy.clone();
        without_compatibility.predecessors = old_active.predecessors.clone();
        assert_eq!(without_compatibility, old_active);
        assert_eq!(
            active.npc_legacy.keys().collect::<Vec<_>>(),
            old_active.npc_legacy.keys().collect::<Vec<_>>()
        );
        let mut old_other = old_active.npc_legacy.clone();
        let mut new_other = active.npc_legacy.clone();
        old_other.remove(QUEST);
        new_other.remove(QUEST);
        assert_eq!(new_other, old_other);
        let mut old_other = old_active.predecessors.clone();
        let mut new_other = active.predecessors.clone();
        old_other.remove(QUEST);
        new_other.remove(QUEST);
        assert_eq!(new_other, old_other);
        let once = active.clone();
        retain_outfit_reward_predecessor(before, &mut active)?;
        assert_eq!(active, once);
        Ok(())
    }

    #[test]
    fn outfit_reward_predecessor_refuses_foreign_or_incomplete_capture_atomically()
    -> Result<(), String> {
        let (before, active) = fixture()?;
        let declared = active
            .npc_legacy
            .get(QUEST)
            .ok_or("captured Outfit")?
            .clone();
        let mut accepted = active.clone();
        retain_outfit_reward_predecessor(before.clone(), &mut accepted)?;
        for case in 0..7 {
            let mut invalid = active.clone();
            match case {
                0 => {
                    invalid.npc_legacy.remove(QUEST);
                }
                1 => {
                    invalid.npc_legacy.get_mut(QUEST).ok_or("capture")?.0[0] ^= 1;
                }
                2 => {
                    *invalid
                        .npc_legacy
                        .get_mut(QUEST)
                        .ok_or("capture")?
                        .1
                        .values_mut()
                        .next()
                        .ok_or("default")? += 1;
                }
                3 => {
                    let mut defaults = declared.1.clone();
                    defaults.insert("oteryn:quest-progress/navigator".into(), 0);
                    invalid.predecessors.entry(QUEST.into()).or_default().push(
                        super::super::NpcDefinitionPredecessor {
                            hash: declared.0,
                            defaults,
                        },
                    );
                }
                4 => {
                    invalid
                        .npc_legacy
                        .insert(QUEST.into(), accepted.npc_legacy[QUEST].clone());
                }
                5 => {
                    invalid.content_revision = "foreign-content".into();
                }
                _ => {
                    invalid.hashes.insert(QUEST.into(), declared.0);
                }
            }
            let unchanged = invalid.clone();
            assert!(
                retain_outfit_reward_predecessor(before.clone(), &mut invalid).is_err(),
                "case {case}"
            );
            assert_eq!(invalid, unchanged, "case {case}");
        }
        Ok(())
    }
}

#[cfg(test)]
mod daily_tests {
    use super::*;

    #[test]
    fn matchmaker_package_exchanges_the_exact_carried_package() -> Result<(), String> {
        let loaded = crate::quest::loader::load_embedded_quest_state("ctdaily")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = load_for(loaded.catalogue())?;
        let package = callbacks
            .iter()
            .find(|callback| callback.key == "oteryn:quest-reward/bigfoot-daily/unpack-crystal")
            .ok_or("Matchmaker package use")?;
        assert!(package.carried_exchange);
        assert!(package.per_occurrence_mint);
        assert_eq!(
            package.carried_item.as_deref(),
            Some("oteryn:item.tibia.i15802")
        );
        assert_eq!(
            package.take.as_slice(),
            &[ItemAmount {
                item: "oteryn:item.tibia.i15802".into(),
                count: 1,
                fluid_subtype: None
            }]
        );
        assert_eq!(
            package.give.as_ref().map(|reward| reward.item.as_str()),
            Some("oteryn:item.tibia.i15801")
        );
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn jorge_selects_the_first_matching_souvenir_from_the_live_catalogue() -> Result<(), String> {
    let loaded = super::loader::load_embedded_quest_state("jorge-source-order")
        .map_err(|error| format!("{error:?}"))?;
    let callbacks = offered_for(loaded.catalogue())?;
    for (text, expected) in [
        ("music box or abacus", "oteryn:item.tibia.i19151"),
        ("music box or assassin doll", "oteryn:item.tibia.i28897"),
    ] {
        let mut matches = callbacks.iter().filter(|callback| {
            callback.npc == "oteryn:npc.jorge"
                && callback.topic == 101
                && callback.matches_keyword(text)
        });
        let first = matches.next().ok_or("missing first souvenir match")?;
        assert_eq!(
            first.give.as_ref().map(|reward| reward.item.as_str()),
            Some(expected),
            "{text}"
        );
        let another_match = matches.next().is_some();
        assert!(
            another_match,
            "both souvenir names match the same utterance"
        );
        assert!(
            first.accepts_npc_match(another_match),
            "the first match must win"
        );
    }
    Ok(())
}

#[cfg(test)]
mod battle_mage_source_tests {
    use super::*;

    #[test]
    fn dedoras_reports_increment_permission_and_both_addon_orders_award_exalted()
    -> Result<(), String> {
        let loaded = super::super::loader::load_embedded_quest_state("battle-mage")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = offered_for(loaded.catalogue())?;
        for (keyword, from, to) in [
            ("isle", 3, 4),
            ("fishmen", 7, 8),
            ("asuri", 6, 7),
            ("order", 2, 3),
            ("desert", 8, 9),
            ("museum", 7, 8),
        ] {
            let callback = callbacks
                .iter()
                .find(|c| {
                    c.npc == "oteryn:npc.dedoras" && c.key.ends_with(&format!("report-{keyword}"))
                })
                .ok_or_else(|| format!("missing Dedoras report for {keyword}"))?;
            assert_eq!(callback.keywords, [keyword]);
            assert!(
                callback
                    .storage
                    .iter()
                    .any(|s| s.track.ends_with("/questline")
                        && (s.minimum, s.maximum, s.set) == (from, from, to))
            );
            assert!(
                callback
                    .state_ops
                    .iter()
                    .any(|s| s.track.ends_with("/library_permission")
                        && s.effect
                            == StateMutation::AddAtLeast {
                                value: 1,
                                minimum: 1
                            })
            );
        }
        for (keyword, taken, other) in [("book", 5, "addon2"), ("epaulettes", 20, "addon1")] {
            let exalted = callbacks
                .iter()
                .find(|c| {
                    c.npc == "oteryn:npc.dedoras"
                        && c.keywords.iter().any(|key| key == keyword)
                        && c.achievement.as_deref()
                            == Some("oteryn:achievement/exalted_battle_mage")
                })
                .ok_or_else(|| format!("missing exalted grant for {keyword}"))?;
            assert!(
                exalted
                    .requires
                    .iter()
                    .any(|r| r.track.ends_with(other) && (r.minimum, r.maximum) == (1, 1))
            );
            assert_eq!(exalted.take[0].count, taken);
            assert_eq!(exalted.inventory[0].minimum, u32::from(taken));
        }
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn too_hot_intake_and_white_gem_require_earned_crypt_progress() -> Result<(), String> {
    let loaded = super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    let callbacks = load_for(catalogue)?;
    let find = |suffix| {
        callbacks
            .iter()
            .find(|row| row.key.strip_prefix("oteryn:quest-reward/too-hot-") == Some(suffix))
            .ok_or_else(|| format!("missing Too Hot callback {suffix}"))
    };
    let request = find("investigation")?;
    let mut tracks = BTreeMap::new();
    assert_eq!(request.npc, "oteryn:npc.gnomystery");
    assert_eq!(request.keywords, ["yes"]);
    assert!(
        request
            .requires
            .iter()
            .any(|guard| !guard.holds(catalogue, &tracks))
    );
    tracks.insert(
        "oteryn:quest-progress/quest/u9_60/bigfoots_burden/quest_line_complete".into(),
        2,
    );
    assert!(
        request
            .requires
            .iter()
            .all(|guard| guard.holds(catalogue, &tracks))
    );

    let commission = find("repair-commission")?;
    assert_eq!(commission.npc, "oteryn:npc.brodraem_orcbeard");
    assert_eq!(commission.storage[0].minimum, 1);
    let report = find("repair-report")?;
    assert_eq!(report.npc, commission.npc);
    assert_eq!(report.storage[0].minimum, 2);
    for (track, count) in [
        ("oteryn:quest-progress/too-hot/sarcophagus-total", 5),
        ("oteryn:quest-progress/m07/too_hot/columns_repaired", 3),
        ("oteryn:quest-progress/too-hot/marble-total", 4),
    ] {
        let guard = report
            .requires
            .iter()
            .find(|guard| guard.track == track)
            .ok_or(track)?;
        tracks.insert(track.into(), count - 1);
        assert!(!guard.holds(catalogue, &tracks));
        tracks.insert(track.into(), count);
        assert!(guard.holds(catalogue, &tracks));
    }
    assert_eq!(
        report
            .give
            .as_ref()
            .map(|reward| (reward.item.as_str(), reward.count)),
        Some(("oteryn:item.tibia.i32769", 1))
    );
    assert!(!report.completes);
    Ok(())
}

#[cfg(test)]
#[test]
fn unnatural_selection_materials_and_crystal_lead_to_firewater() -> Result<(), String> {
    let loaded = super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    let callbacks = load_for(catalogue)?;
    let prefix = "oteryn:quest-progress/quest/u8_54/unnatural_selection/";
    let questline = format!("{prefix}questline");
    let mut tracks = BTreeMap::from([(questline.clone(), 7)]);
    let report = catalogue
        .transition("oteryn:quest-reward/unnatural-selection/crystal-report")
        .ok_or("Fasuon report")?;

    for (step, stage, mission, progress) in [
        ("sacrifice-start", 8, "mission04", 1),
        ("sacrifice-return", 9, "mission04", 2),
        ("crystal-start", 10, "mission05", 1),
        ("ray-of-light", 11, "mission05", 2),
        ("crystal-report", 12, "mission05", 3),
        ("firewater-handoff", 13, "mission06", 1),
    ] {
        let key = if step == "ray-of-light" {
            assert_eq!(
                catalogue.evaluate(report, &tracks, 0),
                Err(super::QuestRefusal::StageMismatch)
            );
            "oteryn:quest-callback/unnatural-selection-ray-of-light".to_owned()
        } else {
            let key = format!("oteryn:quest-reward/unnatural-selection/{step}");
            let row = callbacks.iter().find(|row| row.key == key).ok_or(&key)?;
            assert_eq!(row.npc, "oteryn:npc.ulala");
            if step == "sacrifice-return" {
                assert_eq!(
                    row.take
                        .iter()
                        .map(|item| (item.item.as_str(), item.count))
                        .collect::<Vec<_>>(),
                    [
                        ("oteryn:item.tibia.i10196", 5),
                        ("oteryn:item.tibia.i5878", 5),
                        ("oteryn:item.tibia.i5876", 5),
                    ]
                );
                assert!(!row.failure_reply.is_empty());
            }
            key
        };
        let transition = catalogue.transition(&key).ok_or(&key)?;
        for change in catalogue
            .evaluate(transition, &tracks, 0)
            .map_err(|error| format!("{error:?}"))?
        {
            tracks.insert(change.track, change.after);
        }
        assert_eq!(tracks.get(&questline), Some(&stage));
        assert_eq!(tracks.get(&format!("{prefix}{mission}")), Some(&progress));
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn firewater_typed_hand_in_is_admitted() -> Result<(), String> {
    let loaded = super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let callbacks = load_for(loaded.catalogue())?;
    let callback = callbacks
        .iter()
        .find(|row| row.key == "oteryn:quest-reward/unnatural-selection/firewater-return")
        .ok_or("Firewater Burn hand-in")?;
    assert_eq!(callback.take.len(), 1);
    assert_eq!(callback.take[0].fluid_subtype, Some(3));
    assert!(callback.completes);
    let crest = callback.give.as_ref().ok_or("Firewater Tribal Crest")?;
    assert_eq!(
        (crest.item.as_str(), crest.count),
        ("oteryn:item.tibia.i10198", 1)
    );
    let exchange = callbacks
        .iter()
        .find(|row| row.key == "oteryn:quest-reward/l1-warmaster-tribal")
        .ok_or("Cael Tribal Crest exchange")?;
    assert_eq!(exchange.npc, "oteryn:npc.cael");
    let [debit] = exchange.take.as_slice() else {
        return Err("expected one Tribal Crest debit".into());
    };
    assert_eq!((&debit.item, debit.count), (&crest.item, crest.count));
    let addon = exchange.outfit.as_ref().ok_or("Warmaster addon")?;
    assert_eq!(
        (addon.outfit.as_str(), addon.addons),
        ("oteryn:outfit.warmaster", 2)
    );
    let mut invalid = serde_json::from_str::<serde_json::Value>(include_str!(
        "../../../../../content/quests/npc-callbacks/unnatural-selection-journey.json"
    ))
    .map_err(|error| error.to_string())?;
    let rows = invalid["callbacks"].as_array_mut().ok_or("callback rows")?;
    let row = rows
        .iter_mut()
        .find(|row| row["key"] == callback.key)
        .ok_or("Firewater row")?;
    row["take"][0]["count"] = 2.into();
    assert!(parse(&invalid.to_string()).is_err());
    Ok(())
}

#[cfg(test)]
#[test]
fn foolish_wine_hand_in_takes_exactly_the_donor_vials() -> Result<(), String> {
    let loaded = super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let callbacks = load_for(loaded.catalogue())?;
    let callback = callbacks
        .iter()
        .find(|row| row.key == "oteryn:quest-reward/foolish-stage-07")
        .ok_or("Foolish wine hand-in")?;
    assert_eq!(callback.take.len(), 1);
    assert_eq!(
        (callback.take[0].count, callback.take[0].fluid_subtype),
        (18, Some(2))
    );
    let document = serde_json::from_str::<serde_json::Value>(include_str!(
        "../../../../../content/quests/npc-callbacks/what-a-foolish-quest.json"
    ))
    .map_err(|error| error.to_string())?;
    for (field, value) in [
        ("count", serde_json::json!(17)),
        ("fluid_subtype", serde_json::json!(3)),
        ("item", serde_json::json!("oteryn:item.tibia.i2875")),
    ] {
        let mut invalid = document.clone();
        let rows = invalid["callbacks"].as_array_mut().ok_or("callback rows")?;
        let row = rows
            .iter_mut()
            .find(|row| row["key"] == callback.key)
            .ok_or("Foolish row")?;
        row["take"][0][field] = value;
        assert!(parse(&invalid.to_string()).is_err(), "{field}");
    }
    Ok(())
}

#[cfg(test)]
mod raid_reset_tests {
    use super::*;

    #[test]
    fn q115_base_outfit_requires_defeat_and_a_later_reset() -> Result<(), String> {
        for (defeat, reset, eligible) in [
            (None, 7, false),
            (Some(7), 6, false),
            (Some(7), 7, false),
            (Some(7), 8, true),
            (Some(7), 9, true),
        ] {
            assert_eq!(RaidResetRequirement::holds(defeat, reset), eligible);
        }
        let lowered = super::super::loader::load_embedded_quest_state("q115-test")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = offered_for(lowered.catalogue())?;
        let base = callbacks
            .iter()
            .find(|row| row.key == "oteryn:quest-reward/q115-dream-warden-base")
            .ok_or("base outfit callback")?;
        assert_eq!(base.requires.len(), 4);
        assert_eq!(
            base.requires_raid_reset
                .as_ref()
                .map(|gate| gate.raid_key.as_str()),
            Some("raid:roshamuul.gaz_haragoth_opening")
        );
        assert_eq!(base.outfit.as_ref().map(|outfit| outfit.addons), Some(0));
        for part in ["mask", "claw"] {
            let key = format!("oteryn:quest-reward/l8-dream-warden-{part}");
            let addon = callbacks.iter().find(|row| row.key == key).ok_or(key)?;
            assert!(addon.addon_only);
            assert_eq!(addon.requires_outfits, ["oteryn:outfit.dream_warden"]);
        }
        Ok(())
    }
}

#[cfg(test)]
mod swamp_fever_tests {
    use super::*;

    #[test]
    fn swamp_fever_native_donation_and_personal_exchange_load_independently() -> Result<(), String>
    {
        let callbacks = load()?;
        let donation = callbacks
            .iter()
            .find(|row| row.world_contribution.as_deref() == Some("swamp_fever"))
            .ok_or("missing Swamp Fever donation")?;
        let exchange = callbacks
            .iter()
            .find(|row| row.key == "oteryn:quest-reward/l9-afflicted-pouch")
            .ok_or("missing Ottokar's exchange")?;
        assert!(donation.repeatable);
        assert_eq!(donation.npc, exchange.npc);
        assert_ne!(donation.topic, exchange.topic);
        assert_eq!(donation.take, exchange.take);
        assert!(donation.give.is_none());
        assert!(exchange.world_contribution.is_none());
        let lowered = crate::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        assert!(lowered.catalogue().transition(&donation.key).is_some());
        Ok(())
    }
}
#[cfg(test)]
#[test]
fn hunter_sheets_admit_one_fresh_family_and_continue_an_existing_verse() -> Result<(), String> {
    let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    let callbacks = load_for(catalogue)?;
    let saved_source = BTreeMap::from([(
        "oteryn:quest-progress/quest/u7_8/hunter_outfits/hunter_music_sheet01".into(),
        1,
    )]);
    let empty = BTreeMap::new();
    for (number, item) in (1..=4).zip(6087..=6090) {
        let item = format!("oteryn:item.tibia.i{item}");
        let candidates = callbacks
            .iter()
            .filter(|row| row.carried_item.as_deref() == Some(&item))
            .collect::<Vec<_>>();
        assert_eq!(candidates.len(), 2, "{item} keeps both receipt keys");
        assert!(
            candidates.iter().all(|row| row.take.len() == 1
                && row.take[0].item == item
                && row.take[0].count == 1)
        );
        for (tracks, key) in [
            (
                &empty,
                format!("oteryn:quest-reward/chosen/hunter-outfits/verse-{number}"),
            ),
            (
                &saved_source,
                format!("oteryn:quest-reward/hunter-hymn-verse-{number}"),
            ),
        ] {
            let routed = candidates
                .iter()
                .filter(|callback| fresh_carried_source(callback, catalogue, tracks))
                .map(|callback| callback.key.as_str())
                .collect::<Vec<_>>();
            assert_eq!(routed, [key], "{item}");
        }
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn elane_has_one_fresh_addon_hand_in_and_both_receipt_keys() -> Result<(), String> {
    const CHOSEN: &str = "oteryn:quest-reward/chosen/hunter-outfits/elane-gloves";
    const LEGACY: &str = "oteryn:quest-reward/l8-hunter-elane-gloves";
    let callbacks = load()?;
    let mut fresh = callbacks
        .iter()
        .filter(|callback| matches!(callback.key.as_str(), CHOSEN | LEGACY))
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(fresh.len(), 2);
    assert!(fresh.iter().all(|callback| {
        callback.topic == 8
            && callback.requires_premium
            && callback.take.len() == 1
            && callback.take[0].item == "oteryn:item.tibia.i5875"
            && callback.take[0].count == 1
    }));
    retain_offered_callbacks(&mut fresh);
    assert_eq!(
        fresh.iter().map(|row| row.key.as_str()).collect::<Vec<_>>(),
        [CHOSEN]
    );
    assert!(fresh[0].addon_only);
    Ok(())
}

#[cfg(test)]
#[test]
fn the_common_elane_sale_is_the_only_fresh_sale_when_both_are_registered() -> Result<(), String> {
    let callbacks = load()?;
    let common = callbacks
        .iter()
        .find(|callback| {
            callback.key == "oteryn:quest-reward/chosen/hunter-outfits/elane-gloves-sale"
        })
        .ok_or("common Elane sale")?;
    let mut free_sale = common.clone();
    free_sale.key = "oteryn:quest-reward/l8-hunter-elane-gloves-sale-free".into();
    let mut legola = free_sale.clone();
    legola.npc = "oteryn:npc.legola".into();
    legola.key = "oteryn:quest-reward/l8-hunter-gloves-sale-free".into();
    let mut composed = vec![free_sale, common.clone(), legola.clone()];
    retain_offered_callbacks(&mut composed);
    assert_eq!(composed, [common.clone(), legola]);
    let payment = common.give.as_ref().ok_or("Elane sale payment")?;
    assert_eq!(
        (payment.item.as_str(), payment.count),
        ("oteryn:item.tibia.i3035", 20)
    );
    assert_eq!(common.take.len(), 1);
    assert_eq!(
        (common.take[0].item.as_str(), common.take[0].count),
        ("oteryn:item.tibia.i5875", 1)
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn orc_king_greeting_catalogue_arms_only_the_first_visit() -> Result<(), String> {
        let loaded = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = super::resolved_callbacks(loaded.catalogue())?;
        let first = callbacks
            .iter()
            .find(|row| row.key == "oteryn:quest-reward/orc-fortress/king-greeted")
            .ok_or("first Orc King greeting callback")?;
        assert_eq!(first.keywords, ["hi", "hello", "hail"]);
        assert_eq!(first.greeting_encounter.len(), 8);
        assert_eq!(first.storage.len(), 1);
        assert_eq!(
            (
                first.storage[0].minimum,
                first.storage[0].maximum,
                first.storage[0].set
            ),
            (0, 0, 1)
        );

        assert!(!first.storage[0].preserve);
        Ok(())
    }

    #[test]
    fn rookie_guard_confirmation_limits_only_new_questlines() -> Result<(), String> {
        let callbacks = super::embedded_callbacks()?;
        for (key, topic, maximum) in [
            ("rookie-start", 2, Some(5)),
            ("rookie-resume", 2, None),
            ("rookie-defence", 0, None),
        ] {
            let callback = callbacks
                .iter()
                .find(|callback| callback.key == format!("oteryn:quest-reward/{key}"))
                .ok_or_else(|| format!("missing {key}"))?;
            assert_eq!(callback.topic, topic);
            assert_eq!(callback.keywords, ["yes"]);
            assert_eq!(callback.maximum_level, maximum);
            assert_eq!(callback.minimum_level, maximum.map(|_| 1));
        }
        Ok(())
    }

    #[test]
    fn live_progress_requirements_validate_and_bind_reward_plan() -> Result<(), String> {
        let mut callback = super::load()?
            .into_iter()
            .find(|row| row.key == "oteryn:quest-reward/l12-dragon-slayer-base")
            .ok_or("Dragon Slayer reward")?;
        let legacy = super::value_plan(&callback)?;
        assert!(super::gated_binding(&callback)?.is_none());

        let mut requirements = super::ProgressRequirements {
            minimum_drome_points: Some(10_000),
            titles: vec![86],
            achievements: vec!["oteryn:achievement/reason_to_celebrate".into()],
        };
        callback.progress_requirements = Some(requirements.clone());
        super::validate_callbacks(std::slice::from_ref(&callback))?;
        assert_ne!(legacy, super::value_plan(&callback)?);
        let binding = super::gated_binding(&callback)?.ok_or("progress binding")?;

        requirements.minimum_drome_points = Some(9_999);
        callback.progress_requirements = Some(requirements.clone());
        assert_ne!(Some(binding), super::gated_binding(&callback)?);

        requirements.titles.push(86);
        callback.progress_requirements = Some(requirements);
        assert!(super::validate_callbacks(std::slice::from_ref(&callback)).is_err());
        Ok(())
    }

    #[test]
    fn reviewed_quest_saves_resume_after_content_corrections() -> Result<(), String> {
        let loaded = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|err| format!("{err:?}"))?;
        let catalogue = loaded.catalogue();
        for (quest, hash, counter) in [
            (
                "oteryn:quest.authored.top_of_the_city_quest",
                b"99c3aa00ad9d7de8643ef8f8097439e138da52df576afe3b46672ca0256a3daf",
                Some(super::super::top_of_the_city::ASSASSINS),
            ),
            (
                "oteryn:quest.sinatuki_quest",
                b"d1fabeca86e223f3804fb5809074f7105296aef22d58c79fd8b3b1e87a121423",
                Some(sinatuki::CONTRIBUTION),
            ),
            (
                "oteryn:quest.twenty_miles_beneath_the_sea_quest",
                b"5b12a2ef58a71accdc1b61967669d20138bef65e363fa65c337c89e93a262dee",
                None,
            ),
            (
                "oteryn:quest.koshei_the_deathless_quest",
                b"7f73c73a296ff0341476e2f970590fb0d2994bd2c86650beafda29309b605887",
                None,
            ),
            (
                "oteryn:quest.travora_ticket",
                b"4b02c16e3715b73fe2b18feeace0e01f5762de7440795d819f613002a5f8eaec",
                None,
            ),
        ] {
            let pin = super::super::published_quest_pins::hash(hash);
            let defaults = super::super::npc_rules::legacy_defaults(catalogue, quest, &pin)
                .ok_or_else(|| format!("missing predecessor for {quest}"))?;
            if let Some(counter) = counter {
                assert_eq!(defaults.get(counter), Some(&0), "{quest}");
            }
        }
        Ok(())
    }

    #[test]
    fn djinn_lamp_confirmations_match_yes_in_a_phrase() -> Result<(), String> {
        let callbacks = super::load()?;
        for faction in ["efreet", "marid"] {
            for (action, topic) in [("lamp-mission", 1), ("finish", 2)] {
                let key = format!("oteryn:quest-reward/l2-{faction}-{action}");
                let callback = callbacks.iter().find(|row| row.key == key).ok_or(key)?;
                assert_eq!(callback.topic, topic);
                assert!(callback.matches_keyword("yes please"));
                assert!(!callback.matches_keyword("eyes"));
            }
        }
        Ok(())
    }

    #[test]
    fn fiend_programme_requires_the_forgemaster_reward_at_every_stage() -> Result<(), String> {
        let callbacks = super::load()?;
        let catalogue = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let claimed = callbacks
            .iter()
            .filter(|callback| {
                callback
                    .world_claim
                    .as_ref()
                    .is_some_and(|claim| claim.key == "oteryn:reward-claim.nrwicked-forgemaster")
            })
            .collect::<Vec<_>>();
        assert_eq!(claimed.len(), 11);
        for (stage, addons) in [
            ("commission", None),
            ("first-token", Some(0)),
            ("second-token", Some(1)),
            ("complete", Some(3)),
        ] {
            let callback = callbacks
                .iter()
                .find(|c| c.key == format!("oteryn:quest-reward/questpc7-fiend-{stage}"))
                .ok_or("Fiend programme stage")?;
            let requirements = callback.requirements.as_ref().ok_or("Fiend requirements")?;
            assert_eq!(
                requirements
                    .owned_cosmetics
                    .first()
                    .map(|outfit| outfit.addons),
                addons,
                "{stage}"
            );
            assert_eq!(
                requirements.owned_cosmetics.len(),
                usize::from(addons.is_some()),
                "{stage}"
            );
            assert!(requirements.premium);
            assert_eq!(requirements.min_level, 250);
            assert!(requirements.completed_quests.is_empty(), "{stage}");
            let [gate] = callback.requires.as_slice() else {
                return Err(format!("{stage} needs one Forgemaster claim predicate"));
            };
            assert!(!gate.holds(catalogue.catalogue(), &std::collections::BTreeMap::new()));
            for reward in &claimed {
                let [write] = reward.storage.as_slice() else {
                    return Err("expected one Forgemaster reward write".into());
                };
                assert_eq!(write.track, gate.track);
                let tracks = std::collections::BTreeMap::from([(write.track.clone(), write.set)]);
                assert!(gate.holds(catalogue.catalogue(), &tracks), "{stage}");
            }
        }
        Ok(())
    }

    #[test]
    fn extended_quests_accept_published_character_progress() -> Result<(), String> {
        let lowered = crate::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = lowered.catalogue();
        for pin in &crate::quest::definition_pins::pins()?.published_rewards {
            let (quest, hash, defaults) = (pin.quest.as_str(), pin.hash, &pin.defaults);
            assert_ne!(catalogue.definition_hash(quest), Some(hash));
            let legacy = crate::quest::npc_rules::legacy_defaults(catalogue, quest, &hash)
                .ok_or_else(|| format!("missing published predecessor for {quest}"))?;
            assert_eq!(legacy.len(), defaults.len());
            for (track, value) in defaults {
                assert_eq!(legacy.get(track), Some(value));
            }
            assert!(crate::quest::npc_rules::legacy_defaults(catalogue, quest, &[0; 32]).is_none());
        }
        Ok(())
    }

    #[test]
    fn machinery_war_plans_mounts_the_board_and_baxters_report() -> Result<(), String> {
        let callbacks = load()?;
        let request = callbacks
            .iter()
            .find(|c| c.key == "oteryn:quest-reward/chosen/machinery-war-plans-request")
            .ok_or("Baxter's war plans offer")?;
        let report = callbacks
            .iter()
            .find(|c| c.key == "oteryn:quest-reward/chosen/machinery-war-plans-report")
            .ok_or("Baxter's war plans report")?;
        assert_eq!(request.npc, "oteryn:npc.baxter");
        assert_eq!(request.npc, report.npc);
        assert_eq!(report.keywords, ["war plans"]);
        assert_eq!(report.experience, Some(1000));
        assert!(
            report.take.is_empty(),
            "the source is a briefing, so there is no item to consume"
        );
        let phase = &report.storage[0];
        assert_eq!((phase.minimum, phase.maximum, phase.set), (2, 2, 3));
        let world = crate::quest::world_callbacks::load()?;
        for (side, x, appearance) in [("west", 32974, 8070), ("east", 32975, 8071)] {
            let key = format!("oteryn:quest-callback/authored-machinery-war-plans-{side}");
            let board = world
                .iter()
                .find(|c| c.key == key)
                .ok_or("exact war plans board")?;
            assert_eq!(board.trigger, crate::quest::world_callbacks::Trigger::Use);
            let selector = board.selector.native.as_ref().ok_or("board selector")?;
            assert_eq!(
                selector.position,
                crate::quest::world_callbacks::Position {
                    x,
                    y: 31773,
                    floor: -8
                }
            );
            assert_eq!((selector.appearance, selector.ordinal), (appearance, 2));
            assert_eq!(board.storage[0].track, phase.track);
            assert_eq!(
                (
                    board.storage[0].minimum,
                    board.storage[0].maximum,
                    board.storage[0].set
                ),
                (1, 1, 2)
            );
        }
        assert_eq!(request.minimum_level, Some(50));
        assert_eq!(
            request.storage.len(),
            1,
            "Baxter can issue all tasks before the first trip"
        );
        let briefing = &request.storage[0];
        assert_eq!(briefing.track, phase.track);
        assert_eq!(
            (briefing.minimum, briefing.maximum, briefing.set),
            (0, 0, 1)
        );
        let lowered = crate::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(
            lowered
                .catalogue()
                .transition(&report.key)
                .ok_or("live report")?
                .experience,
            Some(1000)
        );
        Ok(())
    }

    #[test]
    fn gustavo_dialogue_and_muglex_deaths_share_the_published_owner() -> Result<(), String> {
        use super::super::{death_objectives, loader, npc_rules};
        use super::{BTreeMap, NEWHAVEN_GUSTAVO_BEFORE_REWARD_CORRECTION};

        const QUEST: &str = "oteryn:quest.newhaven_quest";
        const NPC: &str = "oteryn:npc.gustavo_the_guard";
        const STAGE: &str = "oteryn:quest-progress/newhaven/protect-the-village";
        const KILLS: &str = "oteryn:quest-progress/newhaven/protect-the-village/kills";
        const ASSIGN: &str = "oteryn:quest-reward/newhaven-gustavo-assign";
        const REPORT: &str = "oteryn:quest-reward/newhaven-gustavo-turn-in";

        let lowered =
            loader::load_embedded_quest_state("content-1").map_err(|e| format!("{e:?}"))?;
        let catalogue = lowered.catalogue();
        let callbacks = super::offered_for(catalogue)?;
        let required = catalogue.track(KILLS).ok_or("Muglex counter")?.max;
        let start = callbacks.iter().find(|c| c.key == ASSIGN).ok_or(ASSIGN)?;
        for (progress, expected) in [
            (BTreeMap::new(), Some(ASSIGN)),
            (
                BTreeMap::from([(STAGE.into(), 1), (KILLS.into(), required - 1)]),
                None,
            ),
            (
                BTreeMap::from([(STAGE.into(), 1), (KILLS.into(), required)]),
                Some(REPORT),
            ),
            (
                BTreeMap::from([(STAGE.into(), 2), (KILLS.into(), required)]),
                None,
            ),
        ] {
            for keyword in &start.keywords {
                let eligible: Vec<_> = callbacks
                    .iter()
                    .filter(|callback| {
                        callback.npc == NPC
                            && callback.topic == 0
                            && callback.keywords.contains(keyword)
                            && callback
                                .requires
                                .iter()
                                .all(|gate| gate.holds(catalogue, &progress))
                            && catalogue
                                .transition(&callback.key)
                                .is_some_and(|transition| {
                                    catalogue.evaluate(transition, &progress, 0).is_ok()
                                })
                    })
                    .map(|callback| callback.key.as_str())
                    .collect();
                assert_eq!(
                    eligible,
                    expected.into_iter().collect::<Vec<_>>(),
                    "{keyword}"
                );
            }
        }

        let report = callbacks.iter().find(|c| c.key == REPORT).ok_or(REPORT)?;
        let item = report.give.as_ref().ok_or("defence reward")?;
        assert_eq!(
            (item.item.as_str(), item.count),
            ("oteryn:item.tibia.i52732", 1)
        );
        assert_eq!(
            catalogue.transition(REPORT).ok_or(REPORT)?.experience,
            Some(800)
        );
        assert_ne!(
            catalogue.definition_hash(QUEST),
            Some(NEWHAVEN_GUSTAVO_BEFORE_REWARD_CORRECTION)
        );
        assert!(
            npc_rules::legacy_defaults(
                catalogue,
                QUEST,
                &NEWHAVEN_GUSTAVO_BEFORE_REWARD_CORRECTION
            )
            .is_some_and(BTreeMap::is_empty)
        );

        let objectives: Vec<_> = death_objectives::load()?
            .iter()
            .filter(|objective| objective.quest == QUEST)
            .collect();
        assert_eq!(objectives.len(), 8);
        for (index, objective) in objectives.iter().enumerate() {
            assert_eq!(
                (objective.stage.as_str(), objective.stage_value),
                (STAGE, 1)
            );
            assert_eq!(
                (objective.counter.as_str(), i64::from(objective.required)),
                (KILLS, required)
            );
            assert!(catalogue.transition(&objective.key).is_some());
            let (minimum, maximum) = objective.area().ok_or("defence objective area")?;
            for other in &objectives[index + 1..] {
                let (other_minimum, other_maximum) =
                    other.area().ok_or("defence objective area")?;
                if objective.creature == other.creature && minimum.floor == other_minimum.floor {
                    assert!(
                        maximum.x < other_minimum.x
                            || other_maximum.x < minimum.x
                            || maximum.y < other_minimum.y
                            || other_maximum.y < minimum.y,
                        "{} overlaps {}",
                        objective.key,
                        other.key
                    );
                }
            }
        }
        Ok(())
    }

    #[test]
    fn spike_tools_require_the_selected_outpost_or_survey_area() -> Result<(), String> {
        let loaded = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let rows = load_for(loaded.catalogue())?;
        // q115 train 2 authored journeys also bind NPC areas; keep only the Spike sites.
        let parcels = rows
            .iter()
            .filter(|row| row.quest == "oteryn:quest.spike_task")
            .filter_map(|row| row.npc_area.as_ref())
            .collect::<Vec<_>>();
        assert_eq!(parcels.len(), 5);
        for area in &parcels {
            let p = area.minimum;
            assert_eq!(
                parcels
                    .iter()
                    .filter(|site| site.contains(p.x.into(), p.y.into(), -i16::from(p.floor)))
                    .count(),
                1
            );
        }
        for task in ["parcel", "temperature", "tracking"] {
            let key = format!("oteryn:quest-reward/l12-spike-{task}-accept");
            let callback = rows.iter().find(|c| c.key == key).ok_or("commission")?;
            let clock = callback.state_ops.first().ok_or("report clock")?;
            let tracks = std::collections::BTreeMap::from([(clock.track.clone(), 100_000)]);
            let catalogue = loaded.catalogue();
            let transition = catalogue.transition(&key).ok_or("acceptance")?;
            assert!(catalogue.evaluate(transition, &tracks, 172_000).is_err());
            assert!(catalogue.evaluate(transition, &tracks, 172_001).is_ok());
        }
        let readings = rows
            .iter()
            .filter(|row| row.survey.is_some())
            .collect::<Vec<_>>();
        // q115 train 2 adds the three Within the Tides celestial chart readings
        // (within_the_tides_journey.json chart-smaller-rose, chart-turtle and
        // chart-southern-crab); four before.
        assert_eq!(readings.len(), 7);
        let thermometer = readings
            .iter()
            .find(|row| row.carried_item.as_deref() == Some("oteryn:item.tibia.i19206"))
            .and_then(|row| row.survey.as_ref())
            .ok_or("thermometer survey")?;
        for player in [[0; 16], [1; 16]] {
            assert_eq!(thermometer.clue(&player, 0, 0, 32263, 32481, 13), None);
            assert!(thermometer.clue(&player, 0, 1, 32263, 32481, 13).is_some());
            assert_eq!(thermometer.clue(&player, 0, 1, 32163, 32558, 13), None);
        }
        let areas: Vec<SelfTarget> = serde_json::from_value(
            serde_json::to_value(thermometer).map_err(|e| e.to_string())?["areas"].clone(),
        )
        .map_err(|e| e.to_string())?;
        for pool_draw in [0, 1] {
            let mut hot = 0;
            for area in &areas {
                let point = area.minimum;
                let read = |id| {
                    thermometer.clue(
                        &id,
                        0,
                        pool_draw,
                        point.x.into(),
                        point.y.into(),
                        -i16::from(point.floor),
                    )
                };
                assert_eq!(read([0; 16]), read([1; 16]));
                hot += usize::from(read([0; 16]).is_none());
            }
            assert_eq!(hot, 1);
        }
        let ghost = readings
            .iter()
            .filter(|row| row.carried_item.as_deref() == Some("oteryn:item.tibia.i19205"))
            .collect::<Vec<_>>();
        assert_eq!(
            ghost
                .iter()
                .filter(|row| row.take.is_empty() && row.present.len() == 1)
                .count(),
            2
        );
        assert_eq!(ghost.iter().filter(|row| row.take.len() == 1).count(), 1);
        let detector = ghost
            .iter()
            .find(|row| row.key.ends_with("-survey-1"))
            .and_then(|row| row.survey.as_ref())
            .ok_or("first tracking survey")?;
        let player = [0; 16];
        let (x, y) = [(32197, 32527), (32327, 32572), (32217, 32661)]
            .into_iter()
            .find(|&(x, y)| detector.clue(&player, 0, 0, x, y, 8).is_none())
            .ok_or("selected tracking site")?;
        for (dx, dy, clue) in [
            (-5, 0, "The detector points to the east."),
            (5, 0, "The detector points to the west."),
            (0, -5, "The detector points to the south."),
            (0, 5, "The detector points to the north."),
        ] {
            assert_eq!(
                detector.clue(&player, 0, 0, x + dx, y + dy, 8).as_deref(),
                Some(clue)
            );
        }
        assert_eq!(detector.clue(&player, 0, 1, x, y, 8), None);
        assert!((1..=16).any(|n| detector.clue(&player, n * 72_001, 0, x, y, 8).is_some()));
        const PROGRESS: &str = "oteryn:quest-progress/spike/tracking/progress";
        const REPORTED_AT: &str = "oteryn:quest-progress/spike/tracking/reported_at";
        const REPORT_TIME: i64 = 72_001;
        const RENEWAL_TIME: i64 = REPORT_TIME + 72_001;
        let catalogue = loaded.catalogue();
        let mut tracks = BTreeMap::from([(PROGRESS.to_owned(), 4)]);
        let apply = |key: &str, tracks: &mut BTreeMap<String, i64>, now| -> Result<(), String> {
            let transition = catalogue.transition(key).ok_or(key)?;
            for change in catalogue
                .evaluate(transition, tracks, now)
                .map_err(|e| format!("{key}: {e:?}"))?
            {
                tracks.insert(change.track, change.after);
            }
            Ok(())
        };
        apply(
            "oteryn:quest-reward/l12-spike-tracking-report",
            &mut tracks,
            REPORT_TIME,
        )?;
        // Targets are derived from the report clock and only active at their survey stage.
        assert_eq!(tracks.get(PROGRESS), Some(&0));
        assert_eq!(tracks.get(REPORTED_AT), Some(&REPORT_TIME));
        for row in &ghost {
            let transition = catalogue.transition(&row.key).ok_or("survey transition")?;
            assert_eq!(
                catalogue.evaluate(transition, &tracks, REPORT_TIME),
                Err(super::super::QuestRefusal::StageMismatch)
            );
        }
        apply(
            "oteryn:quest-reward/l12-spike-tracking-accept",
            &mut tracks,
            RENEWAL_TIME,
        )?;
        let player = [7; 16];
        for (phase, sites) in [
            (
                1,
                &[(32197, 32527, 8), (32327, 32572, 8), (32217, 32661, 8)][..],
            ),
            (2, &[(32277, 32586, 9), (32171, 32669, 9)][..]),
            (3, &[(32280, 32582, 10), (32305, 32527, 10)][..]),
        ] {
            let key = format!("oteryn:quest-reward/l12-spike-tracking-survey-{phase}");
            let detector = ghost
                .iter()
                .find(|row| row.key == key)
                .and_then(|row| row.survey.as_ref())
                .ok_or("detector")?;
            let reported_at = *tracks.get(REPORTED_AT).ok_or("report clock")?;
            let renewed = detector
                .presence(&player, reported_at)
                .ok_or("renewed presence")?;
            assert!(sites.contains(&renewed), "{key}: {renewed:?}");
            assert_eq!(
                detector.clue(&player, reported_at, 0, renewed.0, renewed.1, renewed.2),
                None
            );
            apply(&key, &mut tracks, RENEWAL_TIME)?;
            let (x, y, z) = detector.presence(&player, 0).ok_or("presence")?;
            assert!(detector.clue(&player, 0, 0, x + 4, y + 4, z).is_none());
            for (distance, expected) in [
                (10, "to the east"),
                (100, "far to the east"),
                (275, "very far to the east"),
            ] {
                assert_eq!(
                    detector.clue(&player, 0, 0, x - distance, y, z),
                    Some(format!("The detector points {expected}."))
                );
            }
        }
        Ok(())
    }

    #[test]
    fn makeshift_outfit_has_no_npc_custody_or_achievement_shortcut() -> Result<(), String> {
        let loaded = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        let callbacks = load_for(catalogue)?;
        assert!(callbacks.iter().all(|callback| {
            (callback.quest != MAKESHIFT_QUEST
                || (callback.key == "oteryn:quest-reward/l11-makeshift-reconcile"
                    && callback.take.is_empty()
                    && callback.outfit.is_none()
                    && callback.achievement.is_none()
                    && callback.requires_addons
                        == vec![OutfitReward {
                            outfit: "oteryn:outfit.makeshift_warrior".into(),
                            addons: 3,
                            sex: None,
                        }]))
                && !matches!(
                    callback.carried_item.as_deref(),
                    Some(
                        "oteryn:item.tibia.i27655"
                            | "oteryn:item.tibia.i27656"
                            | "oteryn:item.tibia.i27657"
                    )
                )
        }));
        assert!(callbacks.iter().any(|callback| {
            callback.key == "oteryn:quest-reward/l11-makeshift-reconcile" && callback.completes
        }));
        for key in [MAKESHIFT_BASE_USE, MAKESHIFT_FINAL_USE] {
            assert_eq!(
                catalogue.transition(key),
                makeshift_item_transition(key).as_ref()
            );
        }
        let qualification = catalogue
            .track(MAKESHIFT_QUALIFICATION)
            .ok_or("historical Makeshift qualification")?;
        assert_eq!(qualification.quest, MAKESHIFT_QUEST);
        assert_eq!(
            (qualification.initial, qualification.min, qualification.max),
            (0, 0, 3)
        );
        assert_eq!(
            super::super::npc_rules::legacy_defaults(
                catalogue,
                MAKESHIFT_QUEST,
                &MAKESHIFT_NPC_PREDECESSOR,
            ),
            Some(&BTreeMap::from([(MAKESHIFT_QUALIFICATION.into(), 0)])),
        );
        assert!(
            super::super::npc_rules::legacy_defaults(catalogue, MAKESHIFT_QUEST, &[0; 32])
                .is_none()
        );
        Ok(())
    }

    #[test]
    fn warmaster_crest_callbacks_refuse_an_owned_target_addon() -> Result<(), String> {
        let rows = super::load()?;
        for (name, addon) in [("crest", 1), ("tribal", 2)] {
            for suffix in ["", "-complete"] {
                let key = format!("oteryn:quest-reward/l1-warmaster-{name}{suffix}");
                let callback = rows.iter().find(|row| row.key == key).ok_or(&key)?;
                assert_eq!(
                    callback.forbids_addons.as_slice(),
                    &[super::OutfitReward {
                        outfit: "oteryn:outfit.warmaster".into(),
                        addons: addon,
                        sex: None,
                    }],
                    "{key}"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn elane_glove_sale_has_repeatable_native_payment() -> Result<(), String> {
        let rows = super::load()?;
        let sale = rows
            .iter()
            .find(|row| row.key == "oteryn:quest-reward/chosen/hunter-outfits/elane-gloves-sale")
            .ok_or("missing Elane glove sale")?;
        assert!(sale.repeatable && sale.is_paid_exchange());
        assert!(sale.cosmetic_targets().next().is_none());
        assert_eq!(sale.take.len(), 1);
        assert_eq!(
            (sale.take[0].item.as_str(), sale.take[0].count),
            ("oteryn:item.tibia.i5875", 1)
        );
        let payment = sale.give.as_ref().ok_or("missing sale payment")?;
        assert_eq!(
            (payment.item.as_str(), payment.count),
            ("oteryn:item.tibia.i3035", 20)
        );
        Ok(())
    }

    #[test]
    fn reward_storage_supports_one_atomic_sixteen_track_plan() -> Result<(), String> {
        let mut callback = super::parse(include_str!(
            "../../../../../content/quests/shared-reward-callbacks.json"
        ))?
        .into_iter()
        .next()
        .ok_or("callback")?;
        callback.storage = (0..16)
            .map(|i| super::Storage {
                track: format!("oteryn:quest-progress/atomic/{i}"),
                minimum: 0,
                maximum: 0,
                set: 1,
                set_if: None,
                add: None,
                preserve: false,
                at_least: false,
                increment: false,
                read_only: false,
            })
            .collect();
        let document = |callback: &super::RewardCallback| {
            serde_json::json!({"schema": 1, "callbacks": [callback]}).to_string()
        };
        assert!(super::parse(&document(&callback)).is_ok());
        callback.storage.push(super::Storage {
            track: "oteryn:quest-progress/atomic/16".into(),
            minimum: 0,
            maximum: 0,
            set: 1,
            set_if: None,
            add: None,
            preserve: false,
            at_least: false,
            increment: false,
            read_only: false,
        });
        assert!(super::parse(&document(&callback)).is_err());
        Ok(())
    }

    #[test]
    fn paid_repeatable_key_sales_require_price_preserved_guards_and_one_key() -> Result<(), String>
    {
        let source = include_str!("../../../../../content/quests/npc-callbacks/fibula.json");
        let mut value: serde_json::Value =
            serde_json::from_str(source).map_err(|e| e.to_string())?;
        let index = value["callbacks"]
            .as_array()
            .ok_or("callbacks")?
            .iter()
            .position(|c| c["key"] == "oteryn:quest-reward/fibula-key-repeat")
            .ok_or("key sale")?;
        assert!(parse(&value.to_string()).is_ok());
        for edit in 0..7 {
            let mut invalid = value.clone();
            let c = &mut invalid["callbacks"][index];
            match edit {
                0 => c["fee"] = serde_json::Value::Null,
                1 => c["fee"]["gold"] = 0.into(),
                2 => c["give"]["key_number"] = 0.into(),
                3 => c["give"]["count"] = 2.into(),
                4 => {
                    c["give"]["contents"] =
                        serde_json::json!([{"item":"oteryn:item.tibia.i3031","count":1}])
                }
                5 => c["storage"][0]["preserve"] = false.into(),
                _ => c["achievement"] = "oteryn:achievement/backpack_tourist".into(),
            }
            assert!(
                parse(&invalid.to_string()).is_err(),
                "invalid paid sale {edit}"
            );
        }
        value["callbacks"][index]["repeatable"] = false.into();
        assert!(
            parse(&value.to_string()).is_err(),
            "ordinary rewards still need a once-only guard"
        );
        Ok(())
    }

    #[test]
    fn completed_parent_requirements_are_bounded_unique_and_read_only() -> Result<(), String> {
        let original = super::load()?
            .into_iter()
            .find(|c| c.key == "oteryn:quest-reward/l13-rift-base")
            .ok_or("Rift base")?;
        assert_eq!(
            original.requires_completed_quests,
            ["oteryn:quest.ferumbras_ascension_quest"]
        );
        let original_plan = super::value_plan(&original)?;
        let mut changed = original.clone();
        changed.requires_completed_quests.clear();
        assert_ne!(original_plan, super::value_plan(&changed)?);
        changed.requires_completed_quests = vec!["oteryn:quest.another_parent".into()];
        assert_ne!(original_plan, super::value_plan(&changed)?);
        for parents in [
            vec![original.quest.clone()],
            vec!["oteryn:quest.INVALID".into()],
            vec!["oteryn:quest.parent".into(); 2],
            (0..9).map(|i| format!("oteryn:quest.parent_{i}")).collect(),
        ] {
            let mut row = serde_json::to_value(&original).map_err(|e| e.to_string())?;
            row["requires_completed_quests"] = serde_json::json!(parents);
            assert!(
                super::parse(&serde_json::json!({"schema":1,"callbacks":[row]}).to_string())
                    .is_err()
            );
        }
        Ok(())
    }

    #[test]
    fn level_and_positive_addon_guards_preserve_one_shot_bases() -> Result<(), String> {
        let original = super::load()?
            .into_iter()
            .find(|c| c.key == "oteryn:quest-reward/l11-dream-warrior-base")
            .ok_or("level base")?;
        assert!(original.storage.is_empty());
        for edit in 0..5 {
            let mut row = serde_json::to_value(&original).map_err(|e| e.to_string())?;
            match edit {
                0 => row["minimum_level"] = 0.into(),
                1 => row["forbids_outfits"] = serde_json::json!([]),
                2 => row["forbids_outfits"] = serde_json::json!(["oteryn:outfit.knight"]),
                3 => {
                    row["requires_addons"] =
                        serde_json::json!([{"outfit":"oteryn:outfit.knight","addons":0}])
                }
                _ => row["outfit"]["sex"] = "male".into(),
            }
            assert!(
                super::parse(&serde_json::json!({"schema":1,"callbacks":[row]}).to_string())
                    .is_err(),
                "invalid level/base guard {edit}"
            );
        }
        Ok(())
    }
    #[test]
    fn carried_quest_tools_bind_exactly_one_input_and_negative_ownership() -> Result<(), String> {
        let original = super::load()?
            .into_iter()
            .find(|c| c.key == "oteryn:quest-reward/l10-brotherhood-use-follower")
            .ok_or("carried source")?;
        for edit in 0..5 {
            let mut row = serde_json::to_value(&original).map_err(|e| e.to_string())?;
            match edit {
                0 => row["carried_item"] = "oteryn:item.tibia.i769".into(),
                1 => row["take"] = serde_json::json!([]),
                2 => row["take"][0]["count"] = 2.into(),
                3 => {
                    row["give"] =
                        serde_json::json!({"item":"oteryn:item.tibia.i768","count":1,"contents":[]})
                }
                _ => {
                    row["forbids_outfits"] = serde_json::json!([
                        "oteryn:outfit.brotherhood",
                        "oteryn:outfit.brotherhood"
                    ])
                }
            }
            assert!(
                super::parse(&serde_json::json!({"schema":1,"callbacks":[row]}).to_string())
                    .is_err(),
                "invalid carried tool {edit}"
            );
        }
        Ok(())
    }
    #[test]
    fn paid_value_only_sources_require_cost_mint_and_bounded_progress() -> Result<(), String> {
        let original = load()?
            .into_iter()
            .find(|c| c.key == "oteryn:quest-reward/l9-afflicted-pouch")
            .ok_or("paid source")?;
        assert!(original.storage.is_empty());
        assert!(original.is_paid_exchange());
        for edit in 0..4 {
            let mut callback = serde_json::to_value(&original).map_err(|e| e.to_string())?;
            match edit {
                0 => callback["take"] = serde_json::json!([]),
                1 => callback["give"] = serde_json::Value::Null,
                2 => callback["achievement_progress"][0]["target"] = 0.into(),
                _ => {
                    let progress = callback["achievement_progress"][0].clone();
                    callback["achievement_progress"]
                        .as_array_mut()
                        .ok_or("progress")?
                        .push(progress);
                }
            }
            assert!(
                parse(&serde_json::json!({"schema":1,"callbacks":[callback]}).to_string()).is_err(),
                "invalid paid source case {edit}"
            );
        }
        Ok(())
    }
    use super::*;
    #[test]
    fn participant_authoring_rejects_owner_confusion_duplicates_and_invalid_sex()
    -> Result<(), String> {
        let callbacks = load()?;
        let original = callbacks
            .iter()
            .find(|c| c.key == "oteryn:quest-reward/l5-oriental-female-first-start")
            .ok_or("Oriental participant source")?;
        for edit in 0..5 {
            let mut callback = serde_json::to_value(original).map_err(|e| e.to_string())?;
            match edit {
                0 => callback["participants"][0]["quest"] = callback["quest"].clone(),
                1 => {
                    callback["participants"][0]["storage"][0]["track"] =
                        callback["storage"][0]["track"].clone()
                }
                2 => callback["creation_sex"] = "selected_appearance".into(),
                3 => {
                    let p = callback["participants"][0].clone();
                    callback["participants"]
                        .as_array_mut()
                        .ok_or("array")?
                        .push(p);
                }
                _ => {
                    let maximum = callback["participants"][0]["storage"][0]["maximum"]
                        .as_i64()
                        .ok_or("maximum")?;
                    callback["participants"][0]["storage"][0]["minimum"] =
                        maximum.checked_add(1).ok_or("maximum overflow")?.into();
                }
            }
            let doc = serde_json::json!({"schema":1,"callbacks":[callback]});
            assert!(
                parse(&doc.to_string()).is_err(),
                "invalid participant case{edit}"
            );
        }
        // Optional fields preserve legacy source/receipt serialization.
        let legacy = callbacks
            .iter()
            .find(|c| c.participants.is_empty() && c.creation_sex.is_none())
            .ok_or("legacy")?;
        let encoded = serde_json::to_value(legacy).map_err(|e| e.to_string())?;
        assert!(encoded.get("participants").is_none());
        assert!(encoded.get("creation_sex").is_none());
        Ok(())
    }

    #[test]
    fn actor_and_unowned_addon_guards_fail_closed() -> Result<(), String> {
        let original: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/quests/shared-reward-callbacks.json"
        ))
        .map_err(|e| e.to_string())?;
        for guard in [
            serde_json::json!({"requires_actor_conditions":["fire","fire"]}),
            serde_json::json!({"requires_actor_conditions":["invented"]}),
            serde_json::json!({"forbids_addons":[{"outfit":"oteryn:outfit.knight","addons":0}]}),
            serde_json::json!({"forbids_addons":[{"outfit":"oteryn:outfit.knight","addons":1},{"outfit":"oteryn:outfit.knight","addons":1}]}),
        ] {
            let mut doc = original.clone();
            for (key, value) in guard.as_object().ok_or("guard")? {
                doc["callbacks"][0][key] = value.clone();
            }
            assert!(parse(&doc.to_string()).is_err());
        }
        let legacy = load()?
            .into_iter()
            .find(|c| c.requires_actor_conditions.is_empty() && c.forbids_addons.is_empty())
            .ok_or("legacy")?;
        let value = serde_json::to_value(legacy).map_err(|e| e.to_string())?;
        assert!(value.get("requires_actor_conditions").is_none());
        assert!(value.get("forbids_addons").is_none());
        Ok(())
    }

    #[test]
    fn native_eligibility_guards_are_bounded_and_preserve_legacy_plans() -> Result<(), String> {
        let original: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/quests/shared-reward-callbacks.json"
        ))
        .map_err(|e| e.to_string())?;
        for guard in [
            serde_json::json!({"requires_premium":"yes"}),
            serde_json::json!({"requires_outfits":["oteryn:outfit.beggar","oteryn:outfit.beggar"]}),
            serde_json::json!({"requires_outfits":["untrusted"]}),
        ] {
            let mut doc = original.clone();
            let edits = guard.as_object().ok_or("guards")?;
            for (key, value) in edits {
                doc["callbacks"][0][key] = value.clone();
            }
            assert!(
                parse(&doc.to_string()).is_err(),
                "invalid native eligibility guard"
            );
        }
        let legacy = load()?
            .into_iter()
            .find(|c| !c.requires_premium && c.requires_outfits.is_empty())
            .ok_or("legacy")?;
        let value = serde_json::to_value(legacy).map_err(|e| e.to_string())?;
        assert!(value.get("requires_premium").is_none());
        assert!(value.get("requires_outfits").is_none());
        Ok(())
    }

    #[test]
    fn state_operations_and_writable_declarations_fail_closed() -> Result<(), String> {
        let source = include_str!("../../../../../content/quests/shared-reward-callbacks.json");
        let original: serde_json::Value =
            serde_json::from_str(source).map_err(|e| e.to_string())?;
        let index = original["callbacks"]
            .as_array()
            .ok_or("callbacks")?
            .iter()
            .position(|c| c.get("state_ops").is_some())
            .ok_or("operations")?;
        for case in 0..4 {
            let mut document = original.clone();
            let callback = &mut document["callbacks"][index];
            match case {
                0 => callback["state_ops"][0]["track"] = callback["storage"][0]["track"].clone(),
                1 => {
                    callback["state_ops"][0]["from"] =
                        serde_json::json!({"kind":"between","minimum":2,"maximum":1})
                }
                2 => callback["state_ops"][0]["effect"] = serde_json::json!({"kind":"execute_sql"}),
                _ => {
                    let declaration = document["tracks"]
                        .as_array_mut()
                        .ok_or("tracks")?
                        .iter_mut()
                        .find(|t| t["writable"] == true)
                        .ok_or("writable")?;
                    declaration["writable"] = false.into();
                }
            }
            assert!(
                parse(&document.to_string()).is_err(),
                "invalid operation/declaration case{case}"
            );
        }
        let legacy = load()?
            .into_iter()
            .find(|c| c.state_ops.is_empty() && c.participants.is_empty())
            .ok_or("legacy")?;
        assert!(
            serde_json::to_value(legacy)
                .map_err(|e| e.to_string())?
                .get("state_ops")
                .is_none()
        );
        Ok(())
    }

    #[test]
    fn readonly_prerequisite_uses_declared_initial_and_fresh_stored_value() -> Result<(), String> {
        let catalogue = QuestStateCatalogue::new(
            "test",
            vec![QuestTrack {
                key: "oteryn:parent".into(),
                quest: "oteryn:quest.parent".into(),
                initial: 7,
                min: 0,
                max: 8,
            }],
            vec![],
        )
        .map_err(|e| format!("{e:?}"))?;
        let requirement = TrackRequirement {
            track: "oteryn:parent".into(),
            minimum: 7,
            maximum: 7,
        };
        let mut stored = BTreeMap::new();
        assert!(requirement.holds(&catalogue, &stored));
        stored.insert(requirement.track.clone(), 6);
        assert!(!requirement.holds(&catalogue, &stored));
        stored.insert(requirement.track.clone(), 7);
        assert!(requirement.holds(&catalogue, &stored));
        assert!(
            !TrackRequirement {
                track: "oteryn:missing".into(),
                ..requirement
            }
            .holds(&catalogue, &stored)
        );
        Ok(())
    }

    #[test]
    fn slice_two_outfit_hand_ins_load_the_donor_achievement_rewards() -> Result<(), String> {
        let callbacks = load()?;
        for (name, key, outfit, addon) in [
            ("qb-barbarian-ajax-axe", "brutal_politeness", "barbarian", 1),
            ("l6-beggar-staff", "life_on_the_streets", "beggar", 2),
            (
                "l5-norseman-second-reward",
                "out_in_the_snowstorm",
                "norseman",
                2,
            ),
            ("l1-yalaharian-sage", "yalahari_of_wisdom", "yalaharian", 1),
            (
                "l1-yalaharian-villain",
                "yalahari_of_power",
                "yalaharian",
                2,
            ),
        ] {
            let callback = callbacks
                .iter()
                .find(|callback| callback.key == format!("oteryn:quest-reward/{name}"))
                .ok_or(name)?;
            assert_eq!(
                callback.achievement.as_deref(),
                Some(format!("oteryn:achievement/{key}").as_str()),
                "{name}"
            );
            assert!(
                callback
                    .cosmetic_targets()
                    .any(|reward| reward.outfit == format!("oteryn:outfit.{outfit}")
                        && reward.addons == addon)
            );
        }
        // Palimuth takes the crest with either addon (Crystal 86818a4).
        for side in ["sage", "villain"] {
            let key = format!("oteryn:quest-reward/l1-yalaharian-{side}");
            let callback = callbacks
                .iter()
                .find(|callback| callback.key == key)
                .ok_or("yalaharian addon")?;
            let [crest] = callback.take.as_slice() else {
                return Err("one crest hand-in".into());
            };
            assert_eq!(crest.item, "oteryn:item.tibia.i9041");
            assert!(callback.present.is_empty());
        }
        for (name, addon) in [("qb-warrior-shoulder", 1), ("qb-warrior-sword", 2)] {
            let callback = callbacks
                .iter()
                .find(|callback| callback.key == format!("oteryn:quest-reward/{name}"))
                .ok_or(name)?;
            assert!(
                callback.cosmetic_targets().any(
                    |reward| reward.outfit == "oteryn:outfit.warrior" && reward.addons == addon
                )
            );
        }
        Ok(())
    }

    #[test]
    fn battle_mage_loader_retains_the_published_definition() -> Result<(), String> {
        let loaded = super::super::loader::load_embedded_quest_state("battle-mage-upgrade")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        let quest = "oteryn:quest.battle_mage_outfits_quest";
        for suffix in ["book", "epaulettes"] {
            let key = format!("oteryn:quest-reward/l2-battle-mage-{suffix}-complete");
            assert!(catalogue.transition(&key).is_some(), "{key}");
            assert!(
                catalogue
                    .transition(&key)
                    .is_some_and(|transition| transition.completes),
                "either second addon completes the quest"
            );
        }
        // The production catalogue at e2750951e, before the source hand-ins.
        let published = super::super::published_quest_pins::hash(
            b"292c00bd7c415835a998f3f249239c9b0b78d2f712bd8a347cb0759bfbdc81e8",
        );
        assert_ne!(catalogue.definition_hash(quest), Some(published));
        assert_eq!(
            super::super::npc_rules::legacy_defaults(catalogue, quest, &published),
            Some(&BTreeMap::new())
        );
        let mut foreign = published;
        foreign[0] ^= 1;
        assert!(super::super::npc_rules::legacy_defaults(catalogue, quest, &foreign).is_none());
        Ok(())
    }

    #[test]
    fn slice_two_outfit_rewards_select_achievement_only_after_the_other_addon() -> Result<(), String>
    {
        let loaded = super::super::loader::load_embedded_quest_state("slice-two")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        let callbacks = offered_for(catalogue)?;
        let pins = crate::quest::definition_pins::pins()?;
        for (quest, hash) in crate::quest::definition_pins::borrowed(&pins.full_outfit_rewards) {
            assert_ne!(catalogue.definition_hash(quest), Some(hash));
            assert_eq!(
                super::super::npc_rules::legacy_defaults(catalogue, quest, &hash),
                Some(&BTreeMap::new())
            );
        }
        for (achievement, pairs) in [
            (
                "wild_warrior",
                [
                    ("qb-warrior-shoulder", "qb-warrior-sword"),
                    ("qb-warrior-sword", "qb-warrior-shoulder"),
                ],
            ),
            (
                "swift_death",
                [
                    ("l7-assassin-yarn", "l7-assassin-second"),
                    ("l7-assassin-second", "l7-assassin-yarn"),
                ],
            ),
            (
                "hunting_with_style",
                [
                    ("l8-hunter-hat", "l8-hunter-gloves"),
                    ("l8-hunter-gloves", "l8-hunter-hat"),
                ],
            ),
            (
                "in_shining_armor",
                [
                    ("knight-sword", "l7-knight-helmet-reward"),
                    ("l7-knight-helmet-reward", "knight-sword"),
                ],
            ),
            (
                "one_thousand_and_one",
                [
                    ("l5-oriental-female-comb", "l5-oriental-female-blue-cloth"),
                    ("l5-oriental-female-blue-cloth", "l5-oriental-female-comb"),
                ],
            ),
            (
                "one_thousand_and_one",
                [
                    ("l5-oriental-male-comb", "l5-oriental-male-blue-cloth"),
                    ("l5-oriental-male-blue-cloth", "l5-oriental-male-comb"),
                ],
            ),
            (
                "swashbuckler",
                [
                    ("pirate-sabre", "l4-pirate-hat"),
                    ("l4-pirate-hat", "pirate-sabre"),
                ],
            ),
            (
                "master_of_war",
                [
                    ("l1-warmaster-crest", "l1-warmaster-tribal"),
                    ("l1-warmaster-tribal", "l1-warmaster-crest"),
                ],
            ),
            (
                "peazzekeeper",
                [
                    ("l1-wayfarer-cape", "l1-wayfarer-hat"),
                    ("l1-wayfarer-hat", "l1-wayfarer-cape"),
                ],
            ),
            (
                "mystic_fabric_magic",
                [
                    ("l2-elementalist-cap", "l2-elementalist-staff"),
                    ("l2-elementalist-staff", "l2-elementalist-cap"),
                ],
            ),
        ] {
            for (name, other) in pairs {
                let callback = |name: &str| {
                    callbacks
                        .iter()
                        .find(|c| c.key == format!("oteryn:quest-reward/{name}"))
                };
                let first = callback(name).ok_or(name)?;
                let suffix =
                    if name.starts_with("l1-warmaster-") || name.starts_with("l1-wayfarer-") {
                        "complete"
                    } else {
                        "full-outfit"
                    };
                let second_key = format!("{name}-{suffix}");
                let second = callback(&second_key).ok_or(second_key.as_str())?;
                let other = callback(other).ok_or(other)?;
                let achievement = format!("oteryn:achievement/{achievement}");
                assert_eq!(
                    first.achievement.as_deref(),
                    (suffix == "complete").then_some(achievement.as_str())
                );
                assert_eq!(first.achievement_requires_full_outfit, suffix == "complete");
                assert_eq!(second.achievement.as_deref(), Some(achievement.as_str()));
                assert_eq!(
                    (
                        &first.npc,
                        &first.keywords,
                        first.topic,
                        &first.take,
                        &first.outfit,
                        &first.outfits
                    ),
                    (
                        &second.npc,
                        &second.keywords,
                        second.topic,
                        &second.take,
                        &second.outfit,
                        &second.outfits
                    )
                );
                let gate = second.requires.last().ok_or("missing completion gate")?;
                let other_completion = other
                    .storage
                    .iter()
                    .find(|step| !step.preserve && step.track == gate.track)
                    .ok_or("missing other addon transition")?;
                let first_only = first.requires.last().ok_or("missing first-addon gate")?;
                assert!(first_only.holds(catalogue, &BTreeMap::new()));
                assert!(!gate.holds(catalogue, &BTreeMap::new()));
                let completed = BTreeMap::from([(gate.track.clone(), other_completion.set)]);
                assert!(gate.holds(catalogue, &completed));
                assert!(!first_only.holds(catalogue, &completed));
            }
        }
        Ok(())
    }

    #[test]
    fn qengine_reward_callbacks_are_bounded_and_never_repeatable_value_grants() -> Result<(), String>
    {
        let source = include_str!("../../../../../content/quests/shared-reward-callbacks.json");
        let callbacks = load()?;
        assert!(callbacks.len() >= 6);
        for edit in 0..6 {
            let mut value: serde_json::Value =
                serde_json::from_str(source).map_err(|e| e.to_string())?;
            match edit {
                0 => {
                    value["callbacks"][0]["take"] =
                        serde_json::json!([{"item":"oteryn:item.tibia.i139","count":0}])
                }
                1 => {
                    value["callbacks"][0]["outfit"] =
                        serde_json::json!({"outfit":"oteryn:outfit.pirate","addons":4})
                }
                2 => value["callbacks"][0]["storage"] = serde_json::json!([]),
                3 => {
                    value["callbacks"][0]["storage"][0]["set"] =
                        value["callbacks"][0]["storage"][0]["minimum"].clone()
                }
                4 => value["callbacks"][0]["unknown"] = true.into(),
                _ => {
                    value["callbacks"][0]["take"] = serde_json::json!([{"item":"oteryn:item.tibia.i139","count":1},{"item":"oteryn:item.tibia.i139","count":1}])
                }
            }
            assert!(parse(&value.to_string()).is_err(), "case {edit}");
        }
        for (field, invalid) in [
            ("npc", "oteryn:npc."),
            ("npc", "oteryn:npc.morgan?"),
            ("quest", "oteryn:quest.BAD"),
            ("key", "oteryn:quest-reward/bad.key"),
        ] {
            let mut value: serde_json::Value =
                serde_json::from_str(source).map_err(|e| e.to_string())?;
            value["callbacks"][0][field] = invalid.into();
            assert!(parse(&value.to_string()).is_err(), "{field}={invalid}");
        }
        let mut value: serde_json::Value =
            serde_json::from_str(source).map_err(|e| e.to_string())?;
        value["callbacks"][0]["take"] =
            serde_json::json!([{"item":"oteryn:item.tibia.i3031","count":1000}]);
        assert!(
            parse(&value.to_string()).is_ok(),
            "inputs may span many stacks"
        );
        for present in [
            serde_json::json!([{"item":"oteryn:item.tibia.i9041","count":0}]),
            serde_json::json!([{"item":"oteryn:item.tibia.i9041","count":1},{"item":"oteryn:item.tibia.i9041","count":1}]),
        ] {
            let mut invalid: serde_json::Value =
                serde_json::from_str(source).map_err(|e| e.to_string())?;
            invalid["callbacks"][0]["present"] = present;
            assert!(parse(&invalid.to_string()).is_err());
        }
        let track = value["callbacks"][0]["storage"][0]["track"].clone();
        for required in [
            serde_json::json!([{"track":track,"minimum":0,"maximum":1}]),
            serde_json::json!([{"track":"oteryn:parent","minimum":2,"maximum":1}]),
            serde_json::json!([{"track":"oteryn:parent","minimum":0,"maximum":1},{"track":"oteryn:parent","minimum":0,"maximum":1}]),
        ] {
            let mut invalid: serde_json::Value =
                serde_json::from_str(source).map_err(|e| e.to_string())?;
            invalid["callbacks"][0]["requires"] = required;
            assert!(parse(&invalid.to_string()).is_err());
        }
        for edit in 0..3 {
            let mut invalid: serde_json::Value =
                serde_json::from_str(source).map_err(|e| e.to_string())?;
            match edit {
                0 => {
                    let duplicate = invalid["tracks"][0].clone();
                    invalid["tracks"]
                        .as_array_mut()
                        .ok_or("tracks")?
                        .push(duplicate);
                }
                1 => invalid["tracks"][0]["initial"] = serde_json::json!(i64::MAX),
                _ => invalid["tracks"][0]["key"] = serde_json::json!("oteryn:unused"),
            }
            assert!(
                parse(&invalid.to_string()).is_err(),
                "invalid declaration {edit}"
            );
        }
        super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        Ok(())
    }
    #[test]
    fn gated_terms_bind_level_and_value_but_not_display_text() -> Result<(), String> {
        let original = load()?
            .into_iter()
            .find(|c| c.minimum_level == Some(30))
            .ok_or("gated callback")?;
        let binding = gated_binding(&original)?.ok_or("binding")?;
        let mut changed = original.clone();
        changed.minimum_level = Some(31);
        assert_ne!(gated_binding(&changed)?, Some(binding));
        let mut changed = original.clone();
        changed.requires_premium = !changed.requires_premium;
        assert_ne!(gated_binding(&changed)?, Some(binding));
        let mut changed = original.clone();
        changed.reply = vec!["Different wording".into()];
        changed.sources = vec!["Different citation".into()];
        assert_eq!(gated_binding(&changed)?, Some(binding));
        let mut changed = original;
        changed.minimum_level = None;
        assert_eq!(gated_binding(&changed)?, None);
        let mut invalid = serde_json::to_value(changed).map_err(|e| e.to_string())?;
        invalid["minimum_level"] = 0.into();
        assert!(parse(&serde_json::json!({"schema":1,"callbacks":[invalid]}).to_string()).is_err());
        Ok(())
    }

    /// Regenerate with tools/content-schema/quest-authoring/refresh_reward_hash_baselines.py.
    #[test]
    fn sinatuki_first_hand_in_debits_the_source_quantity_and_grants_crystals() -> Result<(), String>
    {
        let callbacks: Vec<_> = load()?.into_iter().filter(sinatuki::historical).collect();
        for item in ["oteryn:item.tibia.i7158", "oteryn:item.tibia.i7159"] {
            for quantity in [99, 100, 101] {
                let carried = BTreeMap::from([(item.to_owned(), quantity)]);
                let eligible: Vec<_> = callbacks
                    .iter()
                    .filter(|callback| {
                        callback.npc == "oteryn:npc.sinatuki"
                            && callback
                                .storage
                                .iter()
                                .all(|r| (r.minimum..=r.maximum).contains(&-1))
                            && callback.inventory.iter().all(|r| r.holds(&carried))
                    })
                    .collect();
                assert_eq!(eligible.len(), 1, "{item} × {quantity}");
                let callback = eligible[0];
                assert!(callback.completes);
                assert_eq!(callback.take[0].item, item);
                assert_eq!(u64::from(callback.take[0].count), quantity.min(100));
                let reward = callback.give.as_ref().ok_or("Sinatuki crystals")?;
                assert_eq!(
                    (reward.item.as_str(), reward.count),
                    ("oteryn:item.tibia.i7290", 5)
                );
            }
        }
        Ok(())
    }

    #[test]
    fn sinatuki_mixed_feeding_and_one_final_fish() -> Result<(), String> {
        let loaded = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = super::offered_for(loaded.catalogue())?;
        let callbacks: Vec<_> = callbacks
            .iter()
            .filter(|row| row.npc == "oteryn:npc.sinatuki")
            .collect();
        for trout in 0..=99 {
            let mut held = BTreeMap::from([
                ("oteryn:item.tibia.i7158".to_owned(), trout),
                ("oteryn:item.tibia.i7159".to_owned(), 99 - trout),
            ]);
            let mut progress = BTreeMap::new();
            let mut stage = -1;
            while held.values().sum::<u64>() > 0 {
                let stack = held.iter().find(|(_, count)| **count > 0).ok_or("stack")?;
                let selected = BTreeMap::from([(stack.0.clone(), *stack.1)]);
                let rows: Vec<_> = callbacks
                    .iter()
                    .filter(|row| {
                        row.storage.iter().all(|gate| {
                            let value = progress.get(&gate.track).copied().or_else(|| {
                                loaded
                                    .catalogue()
                                    .track(&gate.track)
                                    .map(|track| track.initial)
                            });
                            value.is_some_and(|v| (gate.minimum..=gate.maximum).contains(&v))
                        }) && row.inventory.iter().all(|rule| rule.holds(&selected))
                            && row
                                .state_ops
                                .iter()
                                .all(|op| op.advisory_holds(loaded.catalogue(), &progress))
                    })
                    .collect();
                let [first] = rows.as_slice() else {
                    return Err(format!(
                        "ambiguous feeding for {trout} trout: {}",
                        rows.len()
                    ));
                };
                assert!(!first.completes && first.achievement.is_none() && first.give.is_none());
                let cost = &first.take[0];
                assert_eq!(
                    u64::from(cost.count),
                    *stack.1,
                    "each nupi feeds the selected stack"
                );
                *held.get_mut(&cost.item).ok_or("fish")? -= u64::from(cost.count);
                let changes = loaded
                    .catalogue()
                    .evaluate(
                        loaded.catalogue().transition(&first.key).ok_or("payment")?,
                        &progress,
                        1,
                    )
                    .map_err(|e| format!("{e:?}"))?;
                for change in changes {
                    progress.insert(change.track, change.after);
                }
                stage = first.storage[0].set;
            }
            assert_eq!(stage, 1);
            assert_eq!(progress.get(sinatuki::CONTRIBUTION), Some(&99));
        }
        for item in ["oteryn:item.tibia.i7158", "oteryn:item.tibia.i7159"] {
            let held = BTreeMap::from([(item.to_owned(), 1)]);
            let rows: Vec<_> = callbacks
                .iter()
                .filter(|row| {
                    row.npc == "oteryn:npc.sinatuki"
                        && row.storage[0].minimum == 1
                        && row.inventory.iter().all(|rule| rule.holds(&held))
                })
                .collect();
            let [last] = rows.as_slice() else {
                return Err(format!("missing final feeding for {item}"));
            };
            assert_eq!(last.take[0].count, 1);
            assert_eq!(last.give.as_ref().ok_or("missing shards")?.count, 5);
            assert!(last.completes && last.achievement.is_some());
        }
        Ok(())
    }

    #[test]
    fn sinatuki_repeat_hand_ins_load_at_the_completed_stage() -> Result<(), String> {
        let lowered = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = super::offered_for(lowered.catalogue())?;
        let historical = load_for(lowered.catalogue())?;
        for row in historical
            .iter()
            .filter(|row| row.npc == "oteryn:npc.sinatuki" && row.key.ends_with("-repeat"))
        {
            assert!(row.is_paid_exchange());
            assert!(matches!(row.take.as_slice(), [cost] if matches!(cost.count, 99 | 100)));
            assert!(row.give.as_ref().is_some_and(|reward| {
                reward.item == "oteryn:item.tibia.i7290" && reward.count == 5
            }));
        }
        for item in ["oteryn:item.tibia.i7158", "oteryn:item.tibia.i7159"] {
            for quantity in [99, 100, 101] {
                let carried = BTreeMap::from([(item.to_owned(), quantity)]);
                let eligible: Vec<_> = callbacks
                    .iter()
                    .filter(|callback| {
                        callback.npc == "oteryn:npc.sinatuki"
                            && callback
                                .storage
                                .iter()
                                .all(|state| (state.minimum..=state.maximum).contains(&2))
                            && callback.inventory.iter().all(|rule| rule.holds(&carried))
                    })
                    .collect();
                assert!(eligible.is_empty(), "{item} × {quantity} at stage 2");
            }
        }
        Ok(())
    }

    #[test]
    fn published_ungated_quest_hash_baseline() -> Result<(), String> {
        let lowered = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        let catalogue = lowered.catalogue();
        let outfit = "oteryn:quest.outfit_and_addon_quests";
        let (pre_citizen_pin, pre_citizen_defaults) = catalogue
            .npc_legacy
            .get(outfit)
            .ok_or("published Citizen predecessor")?;
        assert_eq!(*pre_citizen_pin, OUTFIT_TRAIN_REWARDS_BEFORE_CITIZEN);
        for (pin, tracks) in [
            (OUTFIT_TRACKS_BEFORE_CITIZEN, 51),
            (OUTFIT_REWARDS_BEFORE_CITIZEN, 52),
            (OUTFIT_PKQ4_REWARDS_BEFORE_CITIZEN, 52),
            (OUTFIT_PKQ3_REWARDS_BEFORE_CITIZEN, 58),
        ] {
            assert_ne!(catalogue.definition_hash(outfit), Some(pin));
            let defaults = super::super::npc_rules::legacy_defaults(catalogue, outfit, &pin)
                .ok_or("published Outfit defaults")?;
            assert_eq!(defaults.len(), tracks);
            assert!(
                defaults
                    .iter()
                    .all(|(key, value)| pre_citizen_defaults.get(key) == Some(value))
            );
        }
        for (key, expected) in [
            // Includes the source seal callbacks, packed counter and Siflind vial grant.
            (
                "oteryn:quest.the_ice_islands_quest",
                // The source Sven route binds the Barbarian Test and native mammoth;
                // q115 train 2 adds the Waterskin of Mead memory-crystal route and
                // keeps the mead success streak across Sven's refill
                // (8795c038 stays an accepted predecessor pin).
                "ecc550cc6a104ed087567a44323713533b933a7bddfe68369f50650736078fc9",
            ),
            (
                "oteryn:quest.the_spirit_will_get_you_quest",
                "0df1f07a25989a00e27d16a890e8598556f37bcb08deb2a3b2feab8958747414",
            ),
        ] {
            let hash = catalogue.definition_hash(key).ok_or("published quest")?;
            assert_eq!(
                hash.iter().map(|b| format!("{b:02x}")).collect::<String>(),
                expected,
                "published ungated quest {key}"
            );
        }
        Ok(())
    }

    #[test]
    fn registered_shards_preserve_each_original_record_bound() -> Result<(), String> {
        let shards = DOCUMENTS
            .iter()
            .map(|source| {
                serde_json::from_str::<Document>(source).map_err(|error| error.to_string())
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut expected = BTreeSet::new();
        for shard in &shards {
            assert!(shard.callbacks.len() <= questpc7_registry_bounds::PER_DOCUMENT);
            assert!(shard.tracks.len() <= questpc7_registry_bounds::PER_DOCUMENT);
            for callback in &shard.callbacks {
                assert!(expected.insert(callback.key.clone()), "{}", callback.key);
            }
        }
        assert!(expected.insert(colours_peer::KEY.to_owned()));
        for species in ["perch", "trout"] {
            for fish in 1..=100 {
                for phase in ["feed", "ready"] {
                    if fish < 99 || phase == "ready" {
                        assert!(expected.insert(format!(
                            "oteryn:quest-reward/sinatuki/stack-{species}-{fish}-{phase}"
                        )));
                    }
                }
            }
            assert!(expected.insert(format!("oteryn:quest-reward/sinatuki/final-{species}")));
        }
        if let Some(full) = shards
            .iter()
            .flat_map(|shard| &shard.callbacks)
            .find(|row| row.key == "oteryn:quest-reward/inquisition-vampire-hunt-dust/collect")
        {
            let hand_in = full
                .key
                .strip_suffix("/collect")
                .ok_or("Storkus collect key")?;
            let payment = full.take.first().ok_or("Storkus payment")?;
            let dust = full.storage.last().ok_or("Storkus counter")?;
            for stored in dust.minimum..dust.set {
                for count in 1..=dust.set - stored {
                    if (stored, count) != (dust.minimum, i64::from(payment.count)) {
                        assert!(expected.insert(format!("{hand_in}/deposit-{stored}-{count}")));
                    }
                }
            }
        }
        for callback in super::super::world_change_journals::npc_callbacks()? {
            assert!(expected.insert(callback.key));
        }
        for directory in ["native-reward-callbacks", "npc-callbacks"] {
            for row in crate::r4_entries::rows(directory, "callbacks")? {
                let key = row["key"].as_str().ok_or("entry callback key")?;
                assert!(expected.insert(key.to_owned()), "{key}");
            }
        }
        let registered = load()?;
        let storkus_dust = registered
            .iter()
            .filter(|callback| {
                callback
                    .key
                    .starts_with("oteryn:quest-reward/inquisition-vampire-hunt-dust")
            })
            .collect::<Vec<_>>();
        assert_eq!(storkus_dust.len(), 212);
        for callback in storkus_dust {
            let [questline, mission, dust] = callback.storage.as_slice() else {
                return Err(format!("missing Storkus stages for {}", callback.key));
            };
            let suffix = callback
                .key
                .strip_prefix("oteryn:quest-reward/inquisition-vampire-hunt-dust/")
                .ok_or("Storkus callback prefix")?;
            let (topic, keyword, saved, next, count, advances) = match suffix {
                "accept" => (9, "yes", 0, 1, 0, false),
                "collect" => (1, "yes", 1, 21, 20, false),
                "already-paid" => (0, "mission", 21, 21, 0, true),
                _ => {
                    let (saved, count) = suffix
                        .strip_prefix("deposit-")
                        .and_then(|variant| variant.split_once('-'))
                        .ok_or("Storkus deposit key")?;
                    let saved = saved.parse::<i64>().map_err(|error| error.to_string())?;
                    let count = count.parse::<u16>().map_err(|error| error.to_string())?;
                    (1, "yes", saved, saved + i64::from(count), count, false)
                }
            };
            assert_eq!(
                (callback.topic, callback.keywords.as_slice()),
                (topic, &[keyword.to_owned()][..])
            );
            assert_eq!((questline.minimum, questline.maximum), (6, 6));
            assert_eq!(
                (dust.minimum, dust.maximum, dust.set, dust.preserve),
                (saved, saved, next, advances)
            );
            assert_eq!(
                (questline.set, questline.preserve),
                (if advances { 7 } else { 6 }, !advances)
            );
            if count == 0 {
                assert!(callback.take.is_empty());
            } else {
                assert_eq!(callback.take.len(), 1);
                assert_eq!(callback.take[0].item, "oteryn:item.tibia.i5905");
                assert_eq!(callback.take[0].count, count);
            }
            assert_eq!(
                (mission.minimum, mission.maximum),
                (0, 1),
                "{}",
                callback.key
            );
            assert_eq!(
                (mission.set, mission.preserve),
                (if advances { 2 } else { 1 }, !advances)
            );
        }
        assert_eq!(registered.len(), expected.len());
        assert_eq!(
            registered
                .into_iter()
                .map(|callback| callback.key)
                .collect::<BTreeSet<_>>(),
            expected
        );
        let mut document: serde_json::Value =
            serde_json::from_str(DOCUMENTS[0]).map_err(|error| error.to_string())?;
        let callbacks = document["callbacks"].as_array_mut().ok_or("callbacks")?;
        let first = callbacks.first().ok_or("first callback")?.clone();
        while callbacks.len() <= questpc7_registry_bounds::PER_DOCUMENT {
            callbacks.push(first.clone());
        }
        assert_eq!(
            parse(&document.to_string()).err().as_deref(),
            Some("reward callback bounds")
        );
        assert_eq!(
            parse_documents(&[DOCUMENTS[0]; DOCUMENTS.len() + 1])
                .err()
                .as_deref(),
            Some("reward callback document bounds")
        );
        Ok(())
    }

    #[test]
    fn authored_shards_complete_only_the_selected_quest_and_preserve_old_plans()
    -> Result<(), String> {
        let (full_outfit, shared): (Vec<_>, Vec<_>) = parse(DOCUMENTS[0])?
            .into_iter()
            .chain(parse(OUTFIT_COMPLETIONS)?)
            .partition(|callback| callback.key.ends_with("-full-outfit"));
        assert_eq!(full_outfit.len(), 14);
        assert_eq!(parse(OUTFIT_COMPLETIONS)?.len(), 18);
        let (qb, legacy): (Vec<_>, Vec<_>) = shared.into_iter().partition(is_qb_outfit_extension);
        assert_eq!(qb.len(), 31);
        let callbacks = load()?;
        let gnomally: Vec<_> = callbacks
            .iter()
            .filter(|callback| {
                callback
                    .key
                    .starts_with("oteryn:quest-reward/gnomally-exchange-")
            })
            .collect();
        assert_eq!(gnomally.len(), 15);
        assert!(
            gnomally
                .iter()
                .all(|callback| callback.npc == "oteryn:npc.gnomally")
        );
        let cave_legacy_keys = [
            "oteryn:quest-reward/l12-cave-explorer-legacy-addon-1",
            "oteryn:quest-reward/l12-cave-explorer-legacy-addon-2",
            "oteryn:quest-reward/l12-cave-explorer-legacy-report",
        ];
        let classic = parse(include_str!(
            "../../../../../content/quests/npc-callbacks/classic-quest-rewards.json"
        ))?;
        let cave_legacy: BTreeSet<_> = classic
            .iter()
            .map(|callback| callback.key.as_str())
            .filter(|key| cave_legacy_keys.contains(key))
            .collect();
        assert_eq!(cave_legacy, BTreeSet::from(cave_legacy_keys));
        assert!(
            legacy
                .iter()
                .all(|callback| !cave_legacy_keys.contains(&callback.key.as_str()))
        );
        let post_report_pledge = "oteryn:quest-reward/l10-nightmare-join-after-report";
        assert_eq!(
            classic
                .iter()
                .filter(|callback| callback.key == post_report_pledge)
                .count(),
            1
        );
        assert!(
            legacy
                .iter()
                .all(|callback| callback.key != post_report_pledge)
        );
        let added_keys = [
            "oteryn:quest-reward/between-the-lines-phillip-accept",
            "oteryn:quest-reward/dark-trails-barazbaz-notebook",
            "oteryn:quest-reward/dark-trails-barnabas-pollen",
            "oteryn:quest-reward/dark-trails-barnabas-seance",
            "oteryn:quest-reward/dark-trails-beggar-king-sewers",
            "oteryn:quest-reward/dark-trails-elliott-sewers-permission",
            "oteryn:quest-reward/dark-trails-jacob-sewers-permission",
            "oteryn:quest-reward/dark-trails-jondrin-necrometer",
            "oteryn:quest-reward/dark-trails-marvin-archives-vote",
            "oteryn:quest-reward/dark-trails-sholley-friend",
            "oteryn:quest-reward/l10-brotherhood-dread-lord",
            "oteryn:quest-reward/l10-nightmare-lord-protector",
            "oteryn:quest-reward/l11-dream-warrior-task-base",
            "oteryn:quest-reward/l11-dream-warrior-undal-base",
            "oteryn:quest-reward/l11-dream-warrior-undal-first",
            "oteryn:quest-reward/l11-dream-warrior-undal-second",
            "oteryn:quest-reward/l2-festive-base-earned",
            "oteryn:quest-reward/l1-warmaster-crest-complete",
            "oteryn:quest-reward/l1-warmaster-tribal-complete",
            "oteryn:quest-reward/l1-wayfarer-cape-complete",
            "oteryn:quest-reward/l1-wayfarer-hat-complete",
            "oteryn:quest-reward/l10-golden-base-owned",
            "oteryn:quest-reward/l10-golden-boots-owned",
            "oteryn:quest-reward/l10-golden-helmet-owned",
            "oteryn:quest-reward/l2-wizard-flowers",
            "oteryn:quest-reward/l2-wizard-flowers-start",
            "oteryn:quest-reward/l2-wizard-legs",
            "oteryn:quest-reward/l2-wizard-mail",
            "oteryn:quest-reward/l2-wizard-shield",
            "oteryn:quest-reward/l2-wizard-skull",
            "oteryn:quest-reward/l2-wizard-start",
            "oteryn:quest-reward/l3-demon-helmet-complete",
            "oteryn:quest-reward/l3-demon-shield-complete",
            "oteryn:quest-reward/l8-hunter-elane-gloves",
            "oteryn:quest-reward/l8-hunter-elane-gloves-sale",
            "oteryn:quest-reward/l8-hunter-gloves-sale",
            "oteryn:quest-reward/m36-rock-steady-confirm",
            "oteryn:quest-reward/m36-rock-steady-first",
            "oteryn:quest-reward/m36-rock-steady-second",
            "oteryn:quest-reward/m36-rock-steady-start",
            "oteryn:quest-reward/m36-rock-steady-weapon",
        ];
        let added: BTreeSet<_> = legacy
            .iter()
            .map(|callback| callback.key.as_str())
            .filter(|key| added_keys.contains(key))
            .collect();
        assert_eq!(added, BTreeSet::from(added_keys));
        // Q03 adds the Swamp Fever medicine donation to origin/staging 06e9e18eed's 226.
        // Dark Trails adds the Doubleday probe report.
        assert_eq!(legacy.len(), 229);
        let original: Vec<_> = legacy
            .iter()
            .filter(|callback| !added_keys.contains(&callback.key.as_str()))
            .collect();
        // Dark Trails' Doubleday probe report is not one of the added keys.
        assert_eq!(original.len(), 188);
        let programmes = parse(include_str!(
            "../../../../../content/quests/npc-callbacks/questpc7-programmes.json"
        ))?;
        let wayland_exchanges = BTreeSet::from([
            "oteryn:quest-reward/questpc7-illuminated-basic",
            "oteryn:quest-reward/questpc7-illuminated-halo",
            "oteryn:quest-reward/questpc7-illuminated-insignia",
        ]);
        let actual_wayland_exchanges = programmes
            .iter()
            .filter(|callback| wayland_exchanges.contains(callback.key.as_str()))
            .map(|callback| callback.key.as_str())
            .collect::<BTreeSet<_>>();
        assert_eq!(actual_wayland_exchanges, wayland_exchanges);
        let friends_exchanges = BTreeSet::from([
            "oteryn:quest-reward/questpc7-friends-draconian-steel",
            "oteryn:quest-reward/questpc7-friends-hand-in-skirts",
            "oteryn:quest-reward/questpc7-friends-request-friendship",
        ]);
        let actual_friends_exchanges = programmes
            .iter()
            .map(|callback| callback.key.as_str())
            .filter(|key| friends_exchanges.contains(key))
            .collect::<BTreeSet<_>>();
        let owners = load()?;
        let steel: Vec<_> = owners
            .iter()
            .filter(|callback| {
                callback.npc == "oteryn:npc.a_sweaty_cyclops"
                    && callback.topic == 6
                    && callback.keywords.iter().any(|word| word == "yes")
            })
            .collect();
        assert_eq!(steel.len(), 1);
        if steel[0].key == "oteryn:quest-reward/qc-obsidian-draconian-steel" {
            assert!(actual_friends_exchanges.is_empty());
        } else {
            assert_eq!(actual_friends_exchanges, friends_exchanges);
        }
        let alternate_goldens = programmes
            .iter()
            .filter(|callback| {
                callback
                    .key
                    .starts_with("oteryn:quest-reward/questpc7-commission-golden-")
            })
            .count();
        assert_eq!(alternate_goldens, 14);
        assert_eq!(
            programmes.len()
                - actual_wayland_exchanges.len()
                - actual_friends_exchanges.len()
                - alternate_goldens,
            184
        );
        let published = published_markers::keys()?;
        for callback in &programmes {
            assert!(callback.key.starts_with("oteryn:quest-reward/questpc7-"));
            assert!(
                published.contains(&callback.key)
                    || friends_exchanges.contains(callback.key.as_str())
                    || callback
                        .key
                        .starts_with("oteryn:quest-reward/questpc7-commission-golden-")
            );
            assert!(
                !(published.contains(&callback.key)
                    && callback
                        .key
                        .starts_with("oteryn:quest-reward/questpc7-commission-golden-"))
            );
            assert!(legacy.iter().all(|old| old.key != callback.key));
        }
        for callback in original {
            let crown = callback.key == "oteryn:quest-reward/l4-royal-costume-crown";
            let completes = crown
                || matches!(
                    callback.key.as_str(),
                    "oteryn:quest-reward/l3-glooth-engineer-first-high"
                        | "oteryn:quest-reward/l3-glooth-engineer-second-after-first"
                        | "oteryn:quest-reward/l3-glooth-engineer-complete-owned"
                        | "oteryn:quest-reward/l2-battle-mage-book-complete"
                        | "oteryn:quest-reward/l2-battle-mage-epaulettes-complete"
                        | "oteryn:quest-reward/sven-mammoth-report"
                        | "oteryn:quest-reward/l10-nightmare-lord-protector"
                        | "oteryn:quest-reward/l11-issavi-second"
                        | "oteryn:quest-reward/l11-makeshift-reconcile"
                        | "oteryn:quest-reward/l10-golden-helmet"
                        | "oteryn:quest-reward/l10-golden-complete-owned"
                );
            assert_eq!(callback.completes, completes);
            assert_eq!(
                serde_json::to_value(callback)
                    .map_err(|e| e.to_string())?
                    .get("completes")
                    .is_some(),
                completes
            );
            if callback.key == "oteryn:quest-reward/l4-royal-costume-crown" {
                assert_eq!(callback.quest, "oteryn:quest.royal_costume_outfits_quest");
                assert_eq!(
                    (callback.storage[0].minimum, callback.storage[0].set),
                    (2, 3)
                );
            }
        }
        let completion = callbacks
            .iter()
            .find(|c| c.key == "oteryn:quest-reward/l6-spirit-confession")
            .ok_or("authored completion")?;
        assert!(completion.completes);
        assert_eq!(
            completion.quest,
            "oteryn:quest.the_spirit_will_get_you_quest"
        );
        assert!(completion.take.is_empty());
        assert_eq!(completion.present[0].count, 3);
        let catalogue = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        assert!(
            catalogue
                .catalogue()
                .transition(&completion.key)
                .ok_or("completion transition")?
                .completes
        );
        for callback in qb {
            assert!(
                catalogue.catalogue().transition(&callback.key).is_some(),
                "active QB outfit transition {}",
                callback.key
            );
        }
        assert!(parse_documents(&[DOCUMENTS[0], DOCUMENTS[0]]).is_err());
        let mut malformed: serde_json::Value =
            serde_json::from_str(DOCUMENTS[1]).map_err(|e| e.to_string())?;
        malformed["callbacks"][0]["completes"] = "yes".into();
        assert!(parse(&malformed.to_string()).is_err());
        Ok(())
    }
}

#[cfg(test)]
mod lane_tests {
    use super::*;
    #[test]
    fn reward_extension_preserves_native_npc_legacy_bindings() -> Result<(), String> {
        let loaded = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        assert!(
            !loaded.catalogue().npc_legacy.is_empty(),
            "adding rewards must preserve the native NPC source binding owner"
        );
        Ok(())
    }

    #[test]
    fn source_reward_predecessors_keep_saved_character_progress() -> Result<(), String> {
        let state = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = state.catalogue();
        let pins = crate::quest::definition_pins::pins()?;
        for (quest, predecessor) in crate::quest::definition_pins::borrowed(&pins.source_rewards) {
            assert_ne!(catalogue.definition_hash(quest), Some(predecessor));
            assert_eq!(
                super::super::npc_rules::legacy_defaults(catalogue, quest, &predecessor),
                Some(&BTreeMap::new()),
                "{quest} needs to accept progress persisted on the exact main base"
            );
        }
        let friends = "oteryn:quest.friends_and_traders";
        let hash = super::super::published_quest_pins::hash(
            b"0a665893aa6b602883c71bfee786a71e86b2b9d3fdbffedf0ce619f17156d223",
        );
        assert_ne!(catalogue.definition_hash(friends), Some(hash));
        let defaults = BTreeMap::from([
            (
                "oteryn:quest-progress/quest/u7_8/friends_and_traders/default_start".into(),
                0,
            ),
            (
                "oteryn:quest-progress/quest/u7_8/friends_and_traders/the_blessed_stake".into(),
                0,
            ),
            (
                "oteryn:quest-progress/quest/u7_8/friends_and_traders/the_blessed_stake_wait_time"
                    .into(),
                0,
            ),
            (
                "oteryn:quest-progress/quest/u7_8/friends_and_traders/the_mermaid_marina".into(),
                0,
            ),
            (
                "oteryn:quest-progress/quest/u7_8/friends_and_traders/the_sweaty_cyclops".into(),
                0,
            ),
            ("oteryn:quest-progress/questpc7/friends/program".into(), -1),
            (
                "oteryn:quest-progress/questpc7/friends/steel-uses".into(),
                0,
            ),
            ("oteryn:quest-progress/questpc7/friends/yarn-uses".into(), 0),
        ]);
        assert_eq!(
            super::super::npc_rules::legacy_defaults(catalogue, friends, &hash),
            Some(&defaults)
        );
        Ok(())
    }

    #[test]
    fn reward_extension_keeps_registered_predecessor_lookup_exact() -> Result<(), String> {
        let loaded = super::super::loader::parse_quest_state(
            include_str!("../../../../../content/quests/missions/quest-state.json"),
            "reward-predecessors",
        )
        .map_err(|error| format!("{error:?}"))?;
        let mut base = loaded.catalogue().clone();
        let fixture: BTreeMap<String, String> = serde_json::from_str(include_str!(
            "npc_rules/fixtures/m04_pre_completion_hashes.json"
        ))
        .map_err(|error| error.to_string())?;
        for (quest, text) in fixture {
            let mut hash = [0u8; 32];
            for (index, byte) in hash.iter_mut().enumerate() {
                *byte = u8::from_str_radix(&text[index * 2..index * 2 + 2], 16)
                    .map_err(|error| error.to_string())?;
            }
            base.predecessors.insert(
                quest,
                vec![super::super::NpcDefinitionPredecessor {
                    hash,
                    defaults: BTreeMap::new(),
                }],
            );
        }
        let expected = base.predecessors.clone();
        assert_eq!(expected.len(), 2);
        let extended = extend_document(
            base,
            parse_document(include_str!(
                "../../../../../content/quests/npc-callbacks/fibula.json"
            ))?,
        )?;
        assert!(
            extended
                .transition("oteryn:quest-reward/fibula-key-repeat")
                .is_some(),
            "the real reward extension must add its callback"
        );
        assert_eq!(extended.predecessors, expected);
        for (quest, entries) in &expected {
            for entry in entries {
                assert_eq!(
                    super::super::npc_rules::legacy_defaults(&extended, quest, &entry.hash),
                    Some(&entry.defaults)
                );
                let mut invalid = entry.hash;
                invalid[0] ^= 1;
                assert!(
                    super::super::npc_rules::legacy_defaults(&extended, quest, &invalid).is_none()
                );
                assert!(
                    super::super::npc_rules::legacy_defaults(
                        &extended,
                        "oteryn:quest.unknown_predecessor",
                        &entry.hash,
                    )
                    .is_none()
                );
            }
        }
        Ok(())
    }

    #[test]
    fn qpkg3_zalamon_binds_the_phantom_army_report() -> Result<(), String> {
        let callback = load()?
            .into_iter()
            .find(|callback| {
                callback.key == "oteryn:quest-reward/chosen/children/phantom-army-report"
            })
            .ok_or("missing live Phantom Army report")?;
        assert_eq!(callback.npc, "oteryn:npc.zalamon");
        assert_eq!(callback.keywords, ["mission"]);
        assert_eq!(callback.experience, Some(10_000));
        let item = callback.give.as_ref().ok_or("missing serpent crest")?;
        assert_eq!(
            (item.item.as_str(), item.count),
            ("oteryn:item.tibia.i10199", 1)
        );
        let effects: Vec<_> = callback
            .storage
            .iter()
            .map(|rule| (rule.track.as_str(), rule.minimum, rule.maximum, rule.set))
            .collect();
        assert_eq!(
            effects,
            [
                (
                    "oteryn:quest-progress/quest/u8_54/children_of_the_revolution/questline",
                    20,
                    20,
                    21
                ),
                (
                    "oteryn:quest-progress/quest/u8_54/children_of_the_revolution/mission05",
                    -1,
                    3,
                    3
                ),
            ]
        );
        let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        assert!(loaded.catalogue().transition(&callback.key).is_some());
        Ok(())
    }

    #[test]
    fn reward_document_tracks_equal_the_registered_ones() -> Result<(), String> {
        let source =
            include_str!("../../../../../content/quests/npc-callbacks/r4_quarry_survey.json");
        let mut value: serde_json::Value =
            serde_json::from_str(source).map_err(|error| error.to_string())?;
        let mut document = parse_document(source)?;
        // Declared, then created by the conversation storage alone.
        for declared in [true, false] {
            if !declared {
                value["tracks"] = serde_json::json!([]);
                document.tracks.clear();
            }
            let catalogue = extend_callbacks(
                QuestStateCatalogue::empty("content-1").ok_or("catalogue")?,
                document.callbacks.clone(),
                document.tracks.clone(),
            )?;
            assert!(!catalogue.tracks.is_empty());
            let expected: BTreeSet<_> = crate::r4_entries::document_tracks(&value)
                .into_iter()
                .collect();
            assert!(catalogue.tracks.keys().eq(&expected), "declared {declared}");
        }
        Ok(())
    }

    #[test]
    fn reward_amount_is_part_of_the_quest_definition_hash() -> Result<(), String> {
        let quest = super::super::grizzly_adams::QUEST;
        let document = parse_document(include_str!(
            "../../../../../content/quests/chosen-reward-callbacks.json"
        ))?;
        let reward = document
            .callbacks
            .into_iter()
            .find(|callback| callback.key == "oteryn:quest-reward/chosen/hunting-campaign")
            .ok_or("hunting campaign reward")?;
        let tracks: Vec<_> = document
            .tracks
            .into_iter()
            .filter(|track| track.quest == quest)
            .collect();
        let mut changed = reward.clone();
        changed.give.as_mut().ok_or("reward payout")?.count = 51;
        let empty = receipt_test_base::catalogue;
        let before = extend_callbacks(empty()?, vec![reward], tracks.clone())?;
        let changed = extend_callbacks(empty()?, vec![changed], tracks)?;
        assert_ne!(
            before.definition_hash(quest).ok_or("original quest hash")?,
            changed.definition_hash(quest).ok_or("mutated quest hash")?,
            "a changed payout must not reuse a running quest's pinned value plan"
        );
        Ok(())
    }

    #[test]
    fn reward_receipt_predicates_require_the_same_quest_and_declared_value() -> Result<(), String> {
        let base = receipt_test_base::catalogue()?;
        // Include every receipt-gated callback and its production receipt owner;
        // unrelated participant prerequisites are covered separately.
        let callbacks: Vec<_> = load()?
            .into_iter()
            .filter(|callback| !callback.required_receipts.is_empty())
            .collect();
        assert!(!callbacks.is_empty());
        let extend_receipts = |base| extend_callbacks(base, callbacks.clone(), vec![]);
        extend_receipts(base.clone())?;
        let transition = "oteryn:quest-transition/grizzly/report-boss-1";
        let track = super::super::grizzly_adams::storage_track(34100);
        let mut foreign_transition = base.clone();
        foreign_transition
            .transitions
            .get_mut(transition)
            .ok_or("report")?
            .quest = "oteryn:quest.foreign".into();
        assert!(extend_receipts(foreign_transition).is_err());
        let mut foreign_track = base.clone();
        foreign_track
            .tracks
            .get_mut(&track)
            .ok_or("boss track")?
            .quest = "oteryn:quest.foreign".into();
        assert!(extend_receipts(foreign_track).is_err());
        let mut bounded = base;
        bounded.tracks.get_mut(&track).ok_or("boss track")?.max = 2;
        assert!(extend_receipts(bounded).is_err());
        Ok(())
    }
}

#[cfg(test)]
mod lane_counter_tests {
    use super::*;
    #[test]
    fn service_counter_uses_real_add_owner_and_refuses_at_its_bound() -> Result<(), String> {
        let mut callback = load()?
            .into_iter()
            .find(|c| c.key.ends_with("questpc7-friends-royal-steel"))
            .ok_or("service")?;
        callback.counter.as_mut().ok_or("counter")?.maximum = 2;
        let counter = callback.counter.as_ref().ok_or("counter")?.track.clone();
        let parent = callback.storage[0].track.clone();
        let catalogue = extend_fixture_callbacks(
            QuestStateCatalogue::new("counter-test", vec![], vec![])
                .map_err(|e| format!("{e:?}"))?,
            std::slice::from_ref(&callback),
        )?;
        let transition = catalogue.transition(&callback.key).ok_or("transition")?;
        assert_eq!(
            *transition,
            primary_transition(&callback)?,
            "bound admission must validate the same counter operation as lowering"
        );
        let mut stored = BTreeMap::from([(parent.clone(), 1)]);
        for value in 1..=2 {
            let changes = catalogue
                .evaluate(transition, &stored, 0)
                .map_err(|e| format!("{e:?}"))?;
            let change = changes
                .iter()
                .find(|c| c.track == counter)
                .ok_or("missing counted receipt")?;
            assert_eq!((change.before, change.after), (value - 1, value));
            assert!(
                changes
                    .iter()
                    .any(|c| c.track == parent && c.before == 1 && c.after == 1)
            );
            stored.insert(counter.clone(), value);
        }
        assert!(
            catalogue.evaluate(transition, &stored, 0).is_err(),
            "exhausted counter cannot overflow or consume another input"
        );
        for maximum in [0, 1_000_000_000_001] {
            let mut invalid = callback.clone();
            invalid.counter.as_mut().ok_or("counter")?.maximum = maximum;
            assert!(
                parse(&serde_json::json!({"schema":1,"callbacks":[invalid]}).to_string()).is_err()
            );
        }
        callback.counter.as_mut().ok_or("counter")?.track = parent;
        assert!(
            parse(&serde_json::json!({"schema":1,"callbacks":[callback]}).to_string()).is_err(),
            "counter cannot take over its prerequisite track"
        );
        Ok(())
    }
    #[test]
    fn npc_rewards_reject_mixed_or_unbounded_backpack_outputs() -> Result<(), String> {
        let mut document: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/quests/shared-reward-callbacks.json"
        ))
        .map_err(|error| error.to_string())?;
        document["callbacks"][0]["outfit"] = serde_json::Value::Null;
        let valid = serde_json::json!({"item":"oteryn:item.tibia.i2853","count":1,
            "contents":[],"backpack_outputs":[{"item":"oteryn:item.tibia.i3034","count":1}]});
        document["callbacks"][0]["give"] = valid.clone();
        let parsed = parse(&document.to_string());
        assert!(parsed.is_ok(), "bounded backpack delivery: {parsed:?}");
        let mut mixed = valid.clone();
        mixed["contents"] = serde_json::json!([{"item":"oteryn:item.tibia.i3031","count":1}]);
        let mut excessive = valid.clone();
        excessive["backpack_outputs"] = serde_json::json!(vec![
            serde_json::json!({"item":"oteryn:item.tibia.i3034","count":1});
            20
        ]);
        let mut empty_quantity = valid;
        empty_quantity["backpack_outputs"][0]["count"] = serde_json::json!(0);
        for invalid in [mixed, excessive, empty_quantity] {
            document["callbacks"][0]["give"] = invalid;
            assert!(parse(&document.to_string()).is_err());
        }
        Ok(())
    }
    #[test]
    fn quest_fees_preserve_free_callback_identity_and_reject_coin_double_charge()
    -> Result<(), String> {
        let source = include_str!("../../../../../content/quests/shared-reward-callbacks.json");
        let mut document: serde_json::Value =
            serde_json::from_str(source).map_err(|error| error.to_string())?;
        let free = parse(source)?.remove(0);
        assert!(free.fee.is_none());
        assert!(
            serde_json::to_value(&free)
                .map_err(|error| error.to_string())?
                .get("fee")
                .is_none()
        );
        document["callbacks"][0]["fee"] = serde_json::json!({"gold":100,"include_bank":true});
        assert!(parse(&document.to_string()).is_ok());
        for gold in [0_u64, 1_000_000_000_001] {
            let mut invalid = document.clone();
            invalid["callbacks"][0]["fee"]["gold"] = gold.into();
            assert!(parse(&invalid.to_string()).is_err());
        }
        for coin in [3031, 3035, 3043] {
            let mut invalid = document.clone();
            invalid["callbacks"][0]["take"] = serde_json::json!([
                {"item":format!("oteryn:item.tibia.i{coin}"),"count":1}
            ]);
            assert!(parse(&invalid.to_string()).is_err());
        }
        Ok(())
    }

    fn state_ops_callback() -> Result<RewardCallback, String> {
        serde_json::from_value(serde_json::json!({
            "key":"oteryn:quest-reward/state_ops_test/start","quest":"oteryn:quest.state_ops_test",
            "npc":"oteryn:npc.test","keywords":["start"],"topic":0,"next_topic":0,
            "storage":[{"track":"oteryn:quest-progress/state_ops_test/stage","minimum":-1,"maximum":-1,"set":1}],
            "take":[],"give":null,"outfit":null,"achievement":null,"reply":["Start."],"sources":["test:state-ops"]
        })).map_err(|error|error.to_string())
    }

    fn clock_declaration() -> TrackDeclaration {
        TrackDeclaration {
            writable: true,
            key: "oteryn:quest-progress/state_ops_test/clock".into(),
            quest: "oteryn:quest.state_ops_test".into(),
            initial: 0,
            min: 0,
            max: i64::MAX,
            sources: vec!["test:clock".into()],
        }
    }

    fn callback_hash(
        callback: RewardCallback,
        declarations: Vec<TrackDeclaration>,
    ) -> Result<String, String> {
        let quest = callback.quest.clone();
        let catalogue = extend_callbacks(
            QuestStateCatalogue::empty("content-1").ok_or("empty catalogue")?,
            vec![callback],
            declarations,
        )?;
        Ok(catalogue
            .definition_hash(&quest)
            .ok_or("definition hash")?
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect())
    }

    #[test]
    fn free_legacy_hash_is_stable_and_fees_premium_operations_and_guards_are_bound()
    -> Result<(), String> {
        let legacy = state_ops_callback()?;
        // Snapshot computed from the pre-port reward tuple and version2 quest encoding.
        let baseline = callback_hash(legacy.clone(), Vec::new())?;
        assert_eq!(
            baseline,
            "4a17ff7834109f75619e0aac06f022d0485ef3a7f9ca89973479c244c4d7ffea"
        );
        let encoded = serde_json::to_value(&legacy).map_err(|error| error.to_string())?;
        for omitted in ["state_ops", "fee", "requires_premium"] {
            assert!(encoded.get(omitted).is_none());
        }
        let mut paid = legacy.clone();
        paid.fee = Some(MonetaryFee {
            gold: 50,
            include_bank: false,
        });
        let first = callback_hash(paid.clone(), Vec::new())?;
        assert_ne!(first, baseline);
        paid.fee.as_mut().ok_or("fee")?.gold = 51;
        assert_ne!(callback_hash(paid.clone(), Vec::new())?, first);
        paid.fee = Some(MonetaryFee {
            gold: 50,
            include_bank: true,
        });
        assert_ne!(callback_hash(paid, Vec::new())?, first);
        let mut premium = legacy.clone();
        premium.requires_premium = true;
        assert_ne!(callback_hash(premium, Vec::new())?, baseline);
        let clock = clock_declaration();
        let mut operation = legacy;
        operation.state_ops.push(StateOperation {
            track: clock.key.clone(),
            from: StateCondition::ElapsedLessThan { seconds: 1800 },
            effect: StateMutation::Add { value: 0 },
        });
        let with_guard = callback_hash(operation.clone(), vec![clock.clone()])?;
        operation.state_ops[0].from = StateCondition::ElapsedLessThan { seconds: 1801 };
        assert_ne!(
            callback_hash(operation.clone(), vec![clock.clone()])?,
            with_guard
        );
        operation.state_ops[0].from = StateCondition::ElapsedLessThan { seconds: 1800 };
        operation.state_ops[0].effect = StateMutation::SetNow;
        assert_ne!(callback_hash(operation, vec![clock])?, with_guard);
        Ok(())
    }

    #[test]
    fn state_operations_require_exact_writable_owned_declarations() -> Result<(), String> {
        let mut callback = state_ops_callback()?;
        let clock = clock_declaration();
        callback.state_ops.push(StateOperation {
            track: clock.key.clone(),
            from: StateCondition::Any,
            effect: StateMutation::SetNow,
        });
        assert!(callback_hash(callback.clone(), Vec::new()).is_err());
        callback_hash(callback.clone(), vec![clock.clone()])?;
        let mut foreign = clock.clone();
        foreign.quest = "oteryn:quest.other".into();
        assert!(callback_hash(callback.clone(), vec![foreign]).is_err());
        let mut untyped = clock.clone();
        untyped.initial = -1;
        untyped.min = -1;
        assert!(callback_hash(callback.clone(), vec![untyped]).is_err());
        let serialized = serde_json::to_value(&callback).map_err(|error| error.to_string())?;
        let mut document = serde_json::json!({"schema":1,"tracks":[{"writable":true,"key":clock.key,"quest":clock.quest,"initial":0,"min":0,"max":i64::MAX,"sources":["test:clock"]}],"callbacks":[serialized]});
        parse_document(&document.to_string())?;
        for edit in 0..4 {
            let mut invalid = document.clone();
            match edit {
                0 => invalid["tracks"][0]["writable"] = false.into(),
                1 => invalid["tracks"][0]["quest"] = "oteryn:quest.other".into(),
                2 => invalid["tracks"][0]["initial"] = (-1).into(),
                _ => {
                    invalid["callbacks"][0]["state_ops"][0]["track"] =
                        invalid["callbacks"][0]["storage"][0]["track"].clone()
                }
            }
            assert!(
                parse_document(&invalid.to_string()).is_err(),
                "invalid declaration/operator case {edit}"
            );
        }
        document["tracks"] = serde_json::json!([]);
        let undeclared = parse_document(&document.to_string())?;
        assert!(
            extend_callbacks(
                QuestStateCatalogue::empty("content-1").ok_or("empty")?,
                undeclared.callbacks,
                undeclared.tracks
            )
            .is_err()
        );
        Ok(())
    }
    #[test]
    fn rottin_lucky_loop_weighted_bundles_bind_the_value_plan() -> Result<(), String> {
        let mut callback = parse(DOCUMENTS[0])?
            .into_iter()
            .find(|callback| !callback.storage.is_empty() && callback.give.is_some())
            .ok_or("published item callback")?;
        let bundle = |item: &str, count, additional| ItemReward {
            premium: false,
            item: item.into(),
            count,
            contents: Vec::new(),
            key_number: None,
            backpack_outputs: Vec::new(),
            text: None,
            additional,
        };
        let platinum = "oteryn:item.tibia.i3035";
        callback.give = Some(bundle(platinum, 5, vec![]));
        let baseline = value_plan(&callback)?;
        let fixed_transition = primary_transition(&callback)?;
        callback.weighted_rewards = vec![
            WeightedReward {
                chance: 9,
                reward: bundle(
                    platinum,
                    3,
                    vec![ItemAmount {
                        item: "oteryn:item.tibia.i3053".into(),
                        count: 1,
                        fluid_subtype: None,
                    }],
                ),
            },
            WeightedReward {
                chance: 1,
                reward: bundle("oteryn:item.tibia.i12260", 1, vec![]),
            },
        ];
        assert!(callback.valid_weighted_rewards());
        assert_ne!(value_plan(&callback)?, baseline);
        assert_ne!(primary_transition(&callback)?, fixed_transition);
        assert!(published_markers::needs_marker(
            &callback,
            &published_markers::keys()?
        ));
        for percentile in 0..100 {
            let reward = callback.reward_for_percentile(percentile).ok_or("bundle")?;
            match percentile {
                90..=98 => {
                    assert_eq!((&*reward.item, reward.count), (platinum, 3));
                    assert_eq!(&reward.additional[0].item, "oteryn:item.tibia.i3053");
                }
                99 => assert_eq!(&reward.item, "oteryn:item.tibia.i12260"),
                _ => assert_eq!((&*reward.item, reward.count), (platinum, 5)),
            }
        }
        assert!(callback.reward_for_percentile(100).is_none());
        let weighted_transition = primary_transition(&callback)?;
        callback.weighted_rewards[0].chance = 8;
        assert_ne!(primary_transition(&callback)?, weighted_transition);
        callback.weighted_rewards[0].chance = 99;
        assert!(!callback.valid_weighted_rewards());

        callback.uniform_rewards = true;
        assert!(!callback.valid_weighted_rewards());
        callback.weighted_rewards[0].chance = 1;
        assert!(callback.valid_weighted_rewards());
        assert_eq!(callback.reward_draws(), 3);
        let counts: Vec<_> = (0..4)
            .map(|draw| {
                callback
                    .reward_for_percentile(draw)
                    .map(|reward| reward.count)
            })
            .collect();
        assert_eq!(counts, [Some(5), Some(3), Some(1), None]);
        let uniform = primary_transition(&callback)?;
        callback.uniform_rewards = false;
        assert_ne!(primary_transition(&callback)?, uniform);

        // Only a corpse that stays as it is may give a drawn bundle to a carried tool.
        callback.carried_item = Some("oteryn:item.tibia.i5908".into());
        callback.carried_exchange = false;
        assert!(!callback.valid_weighted_rewards());
        callback.take.clear();
        callback.corpse_target = Some(CorpseTarget {
            appearance: 8133,
            maximum_age_ms: 310_000,
            transform: None,
            advance_decay: false,
        });
        assert!(callback.valid_weighted_rewards());
        if let Some(target) = &mut callback.corpse_target {
            target.advance_decay = true;
        }
        assert!(!callback.valid_weighted_rewards());
        Ok(())
    }

    #[test]
    fn published_marker_compatibility_keeps_new_value_terms_bound() -> Result<(), String> {
        let published = published_markers::keys()?;
        let callback = parse(DOCUMENTS[0])?
            .into_iter()
            // An empty catalogue declares no foreign prerequisite tracks.
            .find(|callback| {
                !callback.storage.is_empty()
                    && callback.give.is_some()
                    && callback.requires.is_empty()
            })
            .ok_or("published item callback")?;
        assert!(!published_markers::needs_marker(&callback, &published));
        let before = callback_hash(callback.clone(), Vec::new())?;
        let mut occurrence = callback.clone();
        occurrence.per_occurrence_mint = true;
        assert!(published_markers::needs_marker(&occurrence, &published));
        assert_ne!(callback_hash(occurrence, Vec::new())?, before);
        let mut carried = callback.clone();
        carried.carried_exchange = true;
        assert!(published_markers::needs_marker(&carried, &published));
        let mut outputs = callback.clone();
        outputs
            .give
            .as_mut()
            .ok_or("give")?
            .backpack_outputs
            .push(ItemAmount {
                item: "oteryn:item.tibia.i3031".into(),
                count: 1,
                fluid_subtype: None,
            });
        assert!(published_markers::needs_marker(&outputs, &published));
        let mut receipt = callback;
        receipt.required_receipts.push(ReceiptPredicate {
            transition: "oteryn:quest-reward/fixture".into(),
            track: "oteryn:quest-progress/fixture/stage".into(),
            value: 1,
        });
        assert!(published_markers::needs_marker(&receipt, &published));
        let chosen = parse(include_str!(
            "../../../../../content/quests/chosen-reward-callbacks.json"
        ))?
        .into_iter()
        .next()
        .ok_or("chosen")?;
        assert!(published_markers::needs_marker(&chosen, &published));
        assert!(published_markers::needs_marker(
            &state_ops_callback()?,
            &published
        ));
        Ok(())
    }

    #[test]
    fn occurrence_mint_is_explicit_portable_and_part_of_the_value_hash() -> Result<(), String> {
        let mut callback = load()?
            .into_iter()
            .find(|c| c.key.ends_with("/venore-daily/maintenance/accept"))
            .ok_or("accept")?;
        let legacy = value_plan(&callback)?;
        let encoded = serde_json::to_value(&callback).map_err(|e| e.to_string())?;
        assert!(encoded.get("per_occurrence_mint").is_none());
        callback.per_occurrence_mint = true;
        assert_ne!(legacy, value_plan(&callback)?);
        let document = serde_json::json!({"schema":1,"callbacks":[callback]});
        assert!(parse(&document.to_string()).is_ok());
        for case in 0..3 {
            let mut bad = document.clone();
            match case {
                0 => bad["callbacks"][0]["give"] = serde_json::Value::Null,
                1 => {
                    bad["callbacks"][0]["outfit"] =
                        serde_json::json!({"outfit":"oteryn:outfit.revenant","addons":0})
                }
                _ => bad["callbacks"][0]["per_occurrence_mint"] = "true".into(),
            }
            assert!(
                parse(&bad.to_string()).is_err(),
                "occurrence option case {case}"
            );
        }
        callback.per_occurrence_mint = false;
        assert_eq!(legacy, value_plan(&callback)?);
        Ok(())
    }
}

#[cfg(test)]
mod world_track_owner_tests {
    use super::*;

    #[test]
    fn world_only_track_declarations_preserve_exact_quest_ownership() -> Result<(), String> {
        let source = include_str!("../../../../../content/quests/chosen-reward-callbacks.json");
        let document = parse_document(source)?;
        assert!(
            document
                .tracks
                .iter()
                .any(|track| track.key == "oteryn:quest-progress/chosen/winterlight/stage")
        );
        let mut wrong: serde_json::Value =
            serde_json::from_str(source).map_err(|e| e.to_string())?;
        let track = wrong["tracks"]
            .as_array_mut()
            .ok_or("tracks")?
            .iter_mut()
            .find(|track| track["key"] == "oteryn:quest-progress/chosen/winterlight/stage")
            .ok_or("stage")?;
        track["quest"] = "oteryn:quest.authored.venore_daily_tasks_quest".into();
        let wrong = serde_json::to_string(&wrong).map_err(|e| e.to_string())?;
        assert!(
            parse_document(&wrong).is_err(),
            "world/death ownership cannot be reassigned by a declaration"
        );
        Ok(())
    }
}

#[cfg(test)]
mod outfit_reward_predecessor_tests {
    use super::*;

    const QUEST: &str = "oteryn:quest.outfit_and_addon_quests";

    fn fixture() -> Result<(QuestStateCatalogue, QuestStateCatalogue), String> {
        let lowered = super::super::loader::parse_quest_state(
            include_str!("../../../../../content/quests/missions/quest-state.json"),
            "outfit-predecessor",
        )
        .map_err(|error| format!("{error:?}"))?;
        let bindings = lowered
            .catalogue()
            .tracks
            .keys()
            .filter_map(|key| {
                lowered
                    .source_track(key)
                    .map(|source| (key.clone(), source.to_owned()))
            })
            .collect();
        let before = declare_tracks(lowered.catalogue().clone())?;
        let active = super::super::npc_rules::extend(before.clone(), &bindings)?;
        Ok((before, active))
    }

    #[test]
    fn outfit_accepts_exact_main_active_definition() -> Result<(), String> {
        let loaded = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        for hash in [MAIN_OUTFIT_DEFINITION, OUTFIT_BEFORE_SOURCE_ACTIONS] {
            assert_ne!(catalogue.definition_hash(QUEST), Some(hash));
            assert_eq!(
                super::super::npc_rules::legacy_defaults(catalogue, QUEST, &hash),
                Some(&BTreeMap::new())
            );
        }
        Ok(())
    }

    #[test]
    fn sams_backpack_keeps_the_exact_published_definition() -> Result<(), String> {
        let loaded = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        let quest = "oteryn:quest.sam_s_old_backpack_quest";
        let hash = SAMS_BACKPACK_BEFORE_KROOX_ALIAS;
        assert_ne!(catalogue.definition_hash(quest), Some(hash));
        assert_eq!(
            super::super::npc_rules::legacy_defaults(catalogue, quest, &hash),
            Some(&BTreeMap::new())
        );
        Ok(())
    }

    fn complete_rewards(before: &QuestStateCatalogue) -> Result<QuestStateCatalogue, String> {
        let mut document = embedded_document(&[], &[])?;
        assert_eq!(
            document
                .callbacks
                .iter()
                .filter(|callback| callback.quest == QUEST)
                .count(),
            // 114 retained rows, 31 QB rows, nine Hunter callbacks, 14
            // later full-outfit branches. Chondur's four commission callbacks and the
            // Dream Warden commission callback are held.
            169
        );
        document.callbacks.retain(|callback| {
            !later_outfit_reward(callback) && !callback.key.ends_with("-full-outfit")
        });
        document.callbacks = document
            .callbacks
            .into_iter()
            .map(citizen_era_outfit_reward)
            .collect();
        let owned = document
            .callbacks
            .iter()
            .filter(|callback| callback.quest == QUEST)
            .count();
        assert_eq!(owned, 114);
        let participants = document
            .callbacks
            .iter()
            .flat_map(|callback| {
                callback
                    .participants
                    .iter()
                    .enumerate()
                    .filter(|(_, participant)| participant.quest == QUEST)
                    .map(move |(index, _)| participant_key(&callback.key, index))
            })
            .collect::<BTreeSet<_>>();
        assert_eq!(
            participants,
            BTreeSet::from([
                "oteryn:quest-reward/l5-norseman-base/participant/0".into(),
                "oteryn:quest-reward/l5-norseman-first-reward/participant/0".into(),
                "oteryn:quest-reward/l5-norseman-second-reward/participant/0".into(),
                "oteryn:quest-reward/l6-citizen-rook-backpack/participant/0".into(),
                "oteryn:quest-reward/l6-citizen-rook-backpack-start/participant/0".into(),
            ])
        );
        extend_callbacks(
            before.clone(),
            document
                .callbacks
                .into_iter()
                .filter(|callback| {
                    callback.quest == QUEST
                        || callback
                            .participants
                            .iter()
                            .any(|participant| participant.quest == QUEST)
                })
                .collect(),
            document
                .tracks
                .into_iter()
                .filter(|track| !later_outfit_track(&track.key))
                .collect(),
        )
    }

    #[test]
    fn outfit_reward_predecessors_keep_full_pins_defaults_and_active_definitions()
    -> Result<(), String> {
        let (before, mut active) = fixture()?;
        let old_active = active.clone();
        let declared = active
            .npc_legacy
            .get(QUEST)
            .ok_or("captured Outfit")?
            .clone();
        let rewards = complete_rewards(&before)?;
        let full_hash = rewards.definition_hash(QUEST).ok_or("full Outfit")?;
        let full_defaults = rewards
            .tracks
            .values()
            .filter(|track| track.quest == QUEST)
            .map(|track| (track.key.clone(), track.initial))
            .collect::<BTreeMap<_, _>>();
        let hex = |hash: &[u8; 32]| {
            hash.iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        };
        assert_eq!(
            hex(&declared.0),
            "8ae9fff068d9af51c1be88777aad3ac82e5c6551314a5ac185b17ce766a6ef1f"
        );
        assert_eq!(
            hex(&full_hash),
            "97baa2233c218843fe0f6064ba4c8d4d79e079ffe1e229a7ffc59afe23042d2f"
        );
        assert_eq!((declared.1.len(), full_defaults.len()), (51, 52));
        assert!(
            declared
                .1
                .iter()
                .all(|(key, value)| full_defaults.get(key) == Some(value))
        );
        let navigator = "oteryn:quest-progress/navigator";
        assert!(!declared.1.contains_key(navigator));
        assert_eq!(full_defaults.get(navigator), Some(&-1));

        retain_outfit_reward_predecessor(before.clone(), &mut active)?;
        assert_eq!(
            active.npc_legacy.get(QUEST),
            Some(&(full_hash, full_defaults.clone()))
        );
        for (hash, defaults) in [(&declared.0, &declared.1), (&full_hash, &full_defaults)] {
            assert_eq!(
                super::super::npc_rules::legacy_defaults(&active, QUEST, hash),
                Some(defaults)
            );
            let mut altered = *hash;
            altered[0] ^= 1;
            assert!(super::super::npc_rules::legacy_defaults(&active, QUEST, &altered).is_none());
            for foreign in [
                "oteryn:quest.the_ice_islands_quest",
                "oteryn:quest.foreign",
                "oteryn:quest.dawnport_quest",
            ] {
                assert!(super::super::npc_rules::legacy_defaults(&active, foreign, hash).is_none());
            }
            // The durable consumers fill only missing rows with these defaults.
            let track = rewards
                .tracks
                .values()
                .find(|track| {
                    track.quest == QUEST
                        && defaults.contains_key(&track.key)
                        && track.initial != track.max
                })
                .ok_or("existing progress track")?;
            let key = &track.key;
            let mut stored = BTreeMap::from([(key.clone(), track.max)]);
            for (key, value) in defaults {
                stored.entry(key.clone()).or_insert(*value);
            }
            assert_eq!(stored.get(key), Some(&track.max));
            assert!(
                defaults
                    .iter()
                    .filter(|(other, _)| *other != key)
                    .all(|(key, value)| stored.get(key) == Some(value))
            );
        }

        let mut without_compatibility = active.clone();
        without_compatibility.npc_legacy = old_active.npc_legacy.clone();
        without_compatibility.predecessors = old_active.predecessors.clone();
        assert_eq!(without_compatibility, old_active);
        assert_eq!(
            active.npc_legacy.keys().collect::<Vec<_>>(),
            old_active.npc_legacy.keys().collect::<Vec<_>>()
        );
        let mut old_other = old_active.npc_legacy.clone();
        let mut new_other = active.npc_legacy.clone();
        old_other.remove(QUEST);
        new_other.remove(QUEST);
        assert_eq!(new_other, old_other);
        let mut old_other = old_active.predecessors.clone();
        let mut new_other = active.predecessors.clone();
        old_other.remove(QUEST);
        new_other.remove(QUEST);
        assert_eq!(new_other, old_other);
        let once = active.clone();
        retain_outfit_reward_predecessor(before, &mut active)?;
        assert_eq!(active, once);
        Ok(())
    }

    #[test]
    fn outfit_reward_predecessor_refuses_foreign_or_incomplete_capture_atomically()
    -> Result<(), String> {
        let (before, active) = fixture()?;
        let declared = active
            .npc_legacy
            .get(QUEST)
            .ok_or("captured Outfit")?
            .clone();
        let mut accepted = active.clone();
        retain_outfit_reward_predecessor(before.clone(), &mut accepted)?;
        for case in 0..7 {
            let mut invalid = active.clone();
            match case {
                0 => {
                    invalid.npc_legacy.remove(QUEST);
                }
                1 => {
                    invalid.npc_legacy.get_mut(QUEST).ok_or("capture")?.0[0] ^= 1;
                }
                2 => {
                    *invalid
                        .npc_legacy
                        .get_mut(QUEST)
                        .ok_or("capture")?
                        .1
                        .values_mut()
                        .next()
                        .ok_or("default")? += 1;
                }
                3 => {
                    let mut defaults = declared.1.clone();
                    defaults.insert("oteryn:quest-progress/navigator".into(), 0);
                    invalid.predecessors.entry(QUEST.into()).or_default().push(
                        super::super::NpcDefinitionPredecessor {
                            hash: declared.0,
                            defaults,
                        },
                    );
                }
                4 => {
                    invalid
                        .npc_legacy
                        .insert(QUEST.into(), accepted.npc_legacy[QUEST].clone());
                }
                5 => {
                    invalid.content_revision = "foreign-content".into();
                }
                _ => {
                    invalid.hashes.insert(QUEST.into(), declared.0);
                }
            }
            let unchanged = invalid.clone();
            assert!(
                retain_outfit_reward_predecessor(before.clone(), &mut invalid).is_err(),
                "case {case}"
            );
            assert_eq!(invalid, unchanged, "case {case}");
        }
        Ok(())
    }
}

#[cfg(test)]
mod daily_tests {
    use super::*;

    #[test]
    fn matchmaker_package_exchanges_the_exact_carried_package() -> Result<(), String> {
        let loaded = crate::quest::loader::load_embedded_quest_state("ctdaily")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = load_for(loaded.catalogue())?;
        let package = callbacks
            .iter()
            .find(|callback| callback.key == "oteryn:quest-reward/bigfoot-daily/unpack-crystal")
            .ok_or("Matchmaker package use")?;
        assert!(package.carried_exchange);
        assert!(package.per_occurrence_mint);
        assert_eq!(
            package.carried_item.as_deref(),
            Some("oteryn:item.tibia.i15802")
        );
        assert_eq!(
            package.take.as_slice(),
            &[ItemAmount {
                item: "oteryn:item.tibia.i15802".into(),
                count: 1,
                fluid_subtype: None
            }]
        );
        assert_eq!(
            package.give.as_ref().map(|reward| reward.item.as_str()),
            Some("oteryn:item.tibia.i15801")
        );
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn jorge_selects_the_first_matching_souvenir_from_the_live_catalogue() -> Result<(), String> {
    let loaded = super::loader::load_embedded_quest_state("jorge-source-order")
        .map_err(|error| format!("{error:?}"))?;
    let callbacks = offered_for(loaded.catalogue())?;
    for (text, expected) in [
        ("music box or abacus", "oteryn:item.tibia.i19151"),
        ("music box or assassin doll", "oteryn:item.tibia.i28897"),
    ] {
        let mut matches = callbacks.iter().filter(|callback| {
            callback.npc == "oteryn:npc.jorge"
                && callback.topic == 101
                && callback.matches_keyword(text)
        });
        let first = matches.next().ok_or("missing first souvenir match")?;
        assert_eq!(
            first.give.as_ref().map(|reward| reward.item.as_str()),
            Some(expected),
            "{text}"
        );
        let another_match = matches.next().is_some();
        assert!(
            another_match,
            "both souvenir names match the same utterance"
        );
        assert!(
            first.accepts_npc_match(another_match),
            "the first match must win"
        );
    }
    Ok(())
}

#[cfg(test)]
mod battle_mage_source_tests {
    use super::*;

    #[test]
    fn dedoras_reports_increment_permission_and_both_addon_orders_award_exalted()
    -> Result<(), String> {
        let loaded = super::super::loader::load_embedded_quest_state("battle-mage")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = offered_for(loaded.catalogue())?;
        for (keyword, from, to) in [
            ("isle", 3, 4),
            ("fishmen", 7, 8),
            ("asuri", 6, 7),
            ("order", 2, 3),
            ("desert", 8, 9),
            ("museum", 7, 8),
        ] {
            let callback = callbacks
                .iter()
                .find(|c| {
                    c.npc == "oteryn:npc.dedoras" && c.key.ends_with(&format!("report-{keyword}"))
                })
                .ok_or_else(|| format!("missing Dedoras report for {keyword}"))?;
            assert_eq!(callback.keywords, [keyword]);
            assert!(
                callback
                    .storage
                    .iter()
                    .any(|s| s.track.ends_with("/questline")
                        && (s.minimum, s.maximum, s.set) == (from, from, to))
            );
            assert!(
                callback
                    .state_ops
                    .iter()
                    .any(|s| s.track.ends_with("/library_permission")
                        && s.effect
                            == StateMutation::AddAtLeast {
                                value: 1,
                                minimum: 1
                            })
            );
        }
        for (keyword, taken, other) in [("book", 5, "addon2"), ("epaulettes", 20, "addon1")] {
            let exalted = callbacks
                .iter()
                .find(|c| {
                    c.npc == "oteryn:npc.dedoras"
                        && c.keywords.iter().any(|key| key == keyword)
                        && c.achievement.as_deref()
                            == Some("oteryn:achievement/exalted_battle_mage")
                })
                .ok_or_else(|| format!("missing exalted grant for {keyword}"))?;
            assert!(
                exalted
                    .requires
                    .iter()
                    .any(|r| r.track.ends_with(other) && (r.minimum, r.maximum) == (1, 1))
            );
            assert_eq!(exalted.take[0].count, taken);
            assert_eq!(exalted.inventory[0].minimum, u32::from(taken));
        }
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn too_hot_intake_and_white_gem_require_earned_crypt_progress() -> Result<(), String> {
    let loaded = super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    let callbacks = load_for(catalogue)?;
    let find = |suffix| {
        callbacks
            .iter()
            .find(|row| row.key.strip_prefix("oteryn:quest-reward/too-hot-") == Some(suffix))
            .ok_or_else(|| format!("missing Too Hot callback {suffix}"))
    };
    let request = find("investigation")?;
    let mut tracks = BTreeMap::new();
    assert_eq!(request.npc, "oteryn:npc.gnomystery");
    assert_eq!(request.keywords, ["yes"]);
    assert!(
        request
            .requires
            .iter()
            .any(|guard| !guard.holds(catalogue, &tracks))
    );
    tracks.insert(
        "oteryn:quest-progress/quest/u9_60/bigfoots_burden/quest_line_complete".into(),
        2,
    );
    assert!(
        request
            .requires
            .iter()
            .all(|guard| guard.holds(catalogue, &tracks))
    );

    let commission = find("repair-commission")?;
    assert_eq!(commission.npc, "oteryn:npc.brodraem_orcbeard");
    assert_eq!(commission.storage[0].minimum, 1);
    let report = find("repair-report")?;
    assert_eq!(report.npc, commission.npc);
    assert_eq!(report.storage[0].minimum, 2);
    for (track, count) in [
        ("oteryn:quest-progress/too-hot/sarcophagus-total", 5),
        ("oteryn:quest-progress/m07/too_hot/columns_repaired", 3),
        ("oteryn:quest-progress/too-hot/marble-total", 4),
    ] {
        let guard = report
            .requires
            .iter()
            .find(|guard| guard.track == track)
            .ok_or(track)?;
        tracks.insert(track.into(), count - 1);
        assert!(!guard.holds(catalogue, &tracks));
        tracks.insert(track.into(), count);
        assert!(guard.holds(catalogue, &tracks));
    }
    assert_eq!(
        report
            .give
            .as_ref()
            .map(|reward| (reward.item.as_str(), reward.count)),
        Some(("oteryn:item.tibia.i32769", 1))
    );
    assert!(!report.completes);
    Ok(())
}

#[cfg(test)]
#[test]
fn unnatural_selection_materials_and_crystal_lead_to_firewater() -> Result<(), String> {
    let loaded = super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    let callbacks = load_for(catalogue)?;
    let prefix = "oteryn:quest-progress/quest/u8_54/unnatural_selection/";
    let questline = format!("{prefix}questline");
    let mut tracks = BTreeMap::from([(questline.clone(), 7)]);
    let report = catalogue
        .transition("oteryn:quest-reward/unnatural-selection/crystal-report")
        .ok_or("Fasuon report")?;

    for (step, stage, mission, progress) in [
        ("sacrifice-start", 8, "mission04", 1),
        ("sacrifice-return", 9, "mission04", 2),
        ("crystal-start", 10, "mission05", 1),
        ("ray-of-light", 11, "mission05", 2),
        ("crystal-report", 12, "mission05", 3),
        ("firewater-handoff", 13, "mission06", 1),
    ] {
        let key = if step == "ray-of-light" {
            assert_eq!(
                catalogue.evaluate(report, &tracks, 0),
                Err(super::QuestRefusal::StageMismatch)
            );
            "oteryn:quest-callback/unnatural-selection-ray-of-light".to_owned()
        } else {
            let key = format!("oteryn:quest-reward/unnatural-selection/{step}");
            let row = callbacks.iter().find(|row| row.key == key).ok_or(&key)?;
            assert_eq!(row.npc, "oteryn:npc.ulala");
            if step == "sacrifice-return" {
                assert_eq!(
                    row.take
                        .iter()
                        .map(|item| (item.item.as_str(), item.count))
                        .collect::<Vec<_>>(),
                    [
                        ("oteryn:item.tibia.i10196", 5),
                        ("oteryn:item.tibia.i5878", 5),
                        ("oteryn:item.tibia.i5876", 5),
                    ]
                );
                assert!(!row.failure_reply.is_empty());
            }
            key
        };
        let transition = catalogue.transition(&key).ok_or(&key)?;
        for change in catalogue
            .evaluate(transition, &tracks, 0)
            .map_err(|error| format!("{error:?}"))?
        {
            tracks.insert(change.track, change.after);
        }
        assert_eq!(tracks.get(&questline), Some(&stage));
        assert_eq!(tracks.get(&format!("{prefix}{mission}")), Some(&progress));
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn firewater_typed_hand_in_is_admitted() -> Result<(), String> {
    let loaded = super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let callbacks = load_for(loaded.catalogue())?;
    let callback = callbacks
        .iter()
        .find(|row| row.key == "oteryn:quest-reward/unnatural-selection/firewater-return")
        .ok_or("Firewater Burn hand-in")?;
    assert_eq!(callback.take.len(), 1);
    assert_eq!(callback.take[0].fluid_subtype, Some(3));
    assert!(callback.completes);
    let crest = callback.give.as_ref().ok_or("Firewater Tribal Crest")?;
    assert_eq!(
        (crest.item.as_str(), crest.count),
        ("oteryn:item.tibia.i10198", 1)
    );
    let exchange = callbacks
        .iter()
        .find(|row| row.key == "oteryn:quest-reward/l1-warmaster-tribal")
        .ok_or("Cael Tribal Crest exchange")?;
    assert_eq!(exchange.npc, "oteryn:npc.cael");
    let [debit] = exchange.take.as_slice() else {
        return Err("expected one Tribal Crest debit".into());
    };
    assert_eq!((&debit.item, debit.count), (&crest.item, crest.count));
    let addon = exchange.outfit.as_ref().ok_or("Warmaster addon")?;
    assert_eq!(
        (addon.outfit.as_str(), addon.addons),
        ("oteryn:outfit.warmaster", 2)
    );
    let mut invalid = serde_json::from_str::<serde_json::Value>(include_str!(
        "../../../../../content/quests/npc-callbacks/unnatural-selection-journey.json"
    ))
    .map_err(|error| error.to_string())?;
    let rows = invalid["callbacks"].as_array_mut().ok_or("callback rows")?;
    let row = rows
        .iter_mut()
        .find(|row| row["key"] == callback.key)
        .ok_or("Firewater row")?;
    row["take"][0]["count"] = 2.into();
    assert!(parse(&invalid.to_string()).is_err());
    Ok(())
}

#[cfg(test)]
#[test]
fn foolish_wine_hand_in_takes_exactly_the_donor_vials() -> Result<(), String> {
    let loaded = super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let callbacks = load_for(loaded.catalogue())?;
    let callback = callbacks
        .iter()
        .find(|row| row.key == "oteryn:quest-reward/foolish-stage-07")
        .ok_or("Foolish wine hand-in")?;
    assert_eq!(callback.take.len(), 1);
    assert_eq!(
        (callback.take[0].count, callback.take[0].fluid_subtype),
        (18, Some(2))
    );
    let document = serde_json::from_str::<serde_json::Value>(include_str!(
        "../../../../../content/quests/npc-callbacks/what-a-foolish-quest.json"
    ))
    .map_err(|error| error.to_string())?;
    for (field, value) in [
        ("count", serde_json::json!(17)),
        ("fluid_subtype", serde_json::json!(3)),
        ("item", serde_json::json!("oteryn:item.tibia.i2875")),
    ] {
        let mut invalid = document.clone();
        let rows = invalid["callbacks"].as_array_mut().ok_or("callback rows")?;
        let row = rows
            .iter_mut()
            .find(|row| row["key"] == callback.key)
            .ok_or("Foolish row")?;
        row["take"][0][field] = value;
        assert!(parse(&invalid.to_string()).is_err(), "{field}");
    }
    Ok(())
}

#[cfg(test)]
mod raid_reset_tests {
    use super::*;

    #[test]
    fn q115_base_outfit_requires_defeat_and_a_later_reset() -> Result<(), String> {
        for (defeat, reset, eligible) in [
            (None, 7, false),
            (Some(7), 6, false),
            (Some(7), 7, false),
            (Some(7), 8, true),
            (Some(7), 9, true),
        ] {
            assert_eq!(RaidResetRequirement::holds(defeat, reset), eligible);
        }
        let lowered = super::super::loader::load_embedded_quest_state("q115-test")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = offered_for(lowered.catalogue())?;
        let base = callbacks
            .iter()
            .find(|row| row.key == "oteryn:quest-reward/q115-dream-warden-base")
            .ok_or("base outfit callback")?;
        assert_eq!(base.requires.len(), 4);
        assert_eq!(
            base.requires_raid_reset
                .as_ref()
                .map(|gate| gate.raid_key.as_str()),
            Some("raid:roshamuul.gaz_haragoth_opening")
        );
        assert_eq!(base.outfit.as_ref().map(|outfit| outfit.addons), Some(0));
        for part in ["mask", "claw"] {
            let key = format!("oteryn:quest-reward/l8-dream-warden-{part}");
            let addon = callbacks.iter().find(|row| row.key == key).ok_or(key)?;
            assert!(addon.addon_only);
            assert_eq!(addon.requires_outfits, ["oteryn:outfit.dream_warden"]);
        }
        Ok(())
    }
}

#[cfg(test)]
mod swamp_fever_tests {
    use super::*;

    #[test]
    fn swamp_fever_native_donation_and_personal_exchange_load_independently() -> Result<(), String>
    {
        let callbacks = load()?;
        let donation = callbacks
            .iter()
            .find(|row| row.world_contribution.as_deref() == Some("swamp_fever"))
            .ok_or("missing Swamp Fever donation")?;
        let exchange = callbacks
            .iter()
            .find(|row| row.key == "oteryn:quest-reward/l9-afflicted-pouch")
            .ok_or("missing Ottokar's exchange")?;
        assert!(donation.repeatable);
        assert_eq!(donation.npc, exchange.npc);
        assert_ne!(donation.topic, exchange.topic);
        assert_eq!(donation.take, exchange.take);
        assert!(donation.give.is_none());
        assert!(exchange.world_contribution.is_none());
        let lowered = crate::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        assert!(lowered.catalogue().transition(&donation.key).is_some());
        Ok(())
    }
}
