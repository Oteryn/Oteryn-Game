#[cfg(test)]
mod reward_door_tests {
    use super::*;

    #[test]
    fn reward_door_checks_the_claim_without_shadow_progress_or_other_effects() -> Result<(), String>
    {
        let callback = super::super::load()?
            .into_iter()
            .find(|row| row.key == "oteryn:quest-callback/annihilator-reward-door")
            .ok_or("reward door")?;
        assert!(valid(&callback));
        for change in 0..5 {
            let mut invalid = callback.clone();
            match change {
                0 => {
                    invalid.effects.reward_door.as_mut().ok_or("door")?.claim =
                        "oteryn:quest.shadow".into()
                }
                1 => invalid.reversible = false,
                2 => invalid.selector.action = None,
                3 => invalid.effects.transform = Some(5114),
                _ => invalid.storage.push(Storage {
                    set_if: None,
                    track: "oteryn:quest.shadow".into(),
                    minimum: 0,
                    maximum: 1,
                    set: 0,
                    preserve: true,
                    increment: false,
                    at_least: false,
                    add: None,
                    read_only: false,
                }),
            }
            assert!(!valid(&invalid));
        }
        Ok(())
    }
}

#[cfg(test)]
mod party_transfer_tests {
    use super::*;

    #[test]
    fn source_party_rite_is_bounded_and_exclusive() -> Result<(), String> {
        let source = super::super::load()?
            .into_iter()
            .find(|row| row.key.ends_with("desert-dungeon-party-rite"))
            .ok_or("source rite")?;
        assert!(valid(&source));
        for change in 0..8 {
            let mut row = source.clone();
            match change {
                0 => row
                    .effects
                    .party_transfer
                    .as_mut()
                    .ok_or("party")?
                    .stations
                    .clear(),
                1 => {
                    let party = row.effects.party_transfer.as_mut().ok_or("party")?;
                    party.stations[1].to = party.stations[0].to;
                }
                2 => {
                    row.effects.party_transfer.as_mut().ok_or("party")?.stations[0].vocation =
                        "none".into()
                }
                3 => {
                    row.effects
                        .party_transfer
                        .as_mut()
                        .ok_or("party")?
                        .activation_appearance = 2774
                }
                4 => row.offerings.pop().map(|_| ()).ok_or("offering")?,
                5 => row.storage.clear(),
                6 => {
                    row.effects.encounter = super::super::load()?
                        .into_iter()
                        .find(|row| row.key.ends_with("annihilator-entry"))
                        .ok_or("encounter")?
                        .effects
                        .encounter
                        .clone()
                }
                7 => row.reversible = false,
                _ => unreachable!(),
            }
            assert!(!valid(&row), "invalid party change {change}");
        }
        Ok(())
    }
}

#[cfg(test)]
mod speech_tests {
    use super::*;

    #[test]
    fn qm46_public_speech_is_bounded_and_player_only() -> Result<(), String> {
        let original = super::super::load()?
            .into_iter()
            .find(|c| c.key == "oteryn:quest-callback/children-grease")
            .ok_or("grease callback")?;
        assert!(valid(&original));
        for text in [
            String::new(),
            "x".repeat(256),
            " whitespace ".into(),
            "tab\t".into(),
            "line\nbreak".into(),
            "nul\0".into(),
        ] {
            let mut callback = original.clone();
            callback.effects.player_speech = Some(text);
            assert!(!valid(&callback));
        }
        let mut monster = original;
        monster.actor_kind = ActorKind::Monster;
        assert!(!valid(&monster));
        Ok(())
    }
}

#[cfg(test)]
mod unicode_speech_tests {
    #[test]
    fn qm46_authored_public_speech_accepts_chat_unicode_boundaries() -> Result<(), String> {
        let mut callback = super::super::load()?
            .into_iter()
            .find(|c| c.key == "oteryn:quest-callback/children-grease")
            .ok_or("grease callback")?;
        for scalar in ["x", "é", "界", "🦋"] {
            callback.effects.player_speech = Some(scalar.repeat(255));
            let document = serde_json::json!({"schema": 1, "callbacks": [&callback]});
            super::super::parse(&document.to_string())?;
            callback.effects.player_speech = Some(scalar.repeat(256));
            let document = serde_json::json!({"schema": 1, "callbacks": [&callback]});
            assert!(super::super::parse(&document.to_string()).is_err());
        }
        Ok(())
    }
}

#[cfg(test)]
mod phase_tests {
    #[test]
    fn drume_source_registers_opposed_forces_and_fugue_entry() -> Result<(), String> {
        let callbacks = super::super::load()?;
        let drume = callbacks
            .iter()
            .find(|row| row.key.ends_with("lion-drume-entry"))
            .ok_or("Drume entry")?;
        let encounter = drume.effects.encounter.as_ref().ok_or("Drume room")?;
        let battle = encounter.skirmish.as_ref().ok_or("opposed forces")?;
        assert_eq!(encounter.phase, Some(super::EncounterPhase::OpposedForces));
        assert!(
            encounter
                .monsters
                .iter()
                .all(|monster| monster.creature != battle.boss.creature)
        );
        assert!(drume.selector.native.is_some());
        let mut invalid = drume.clone();
        invalid
            .effects
            .encounter
            .as_mut()
            .ok_or("room")?
            .skirmish
            .as_mut()
            .ok_or("battle")?
            .defenders = encounter.monsters.len();
        assert!(!super::valid(&invalid));
        for row in callbacks
            .iter()
            .filter(|row| row.key.contains("lion-fugue-entry"))
        {
            assert!(super::super::personal_trial::admitted(row));
        }
        super::super::super::loader::load_embedded_quest_state("drume-test")
            .map_err(|err| format!("{err:?}"))?;
        Ok(())
    }

    #[test]
    fn production_cults_callback_is_source_qualified() -> Result<(), String> {
        let callbacks = super::super::load()?;
        let callback = callbacks
            .iter()
            .find(|c| c.key == "oteryn:quest-callback/engenc2/cults-essence")
            .ok_or("Cults callback is not registered")?;
        let encounter = callback
            .effects
            .encounter
            .as_ref()
            .ok_or("Cults encounter missing")?;
        assert_eq!(encounter.phase, Some(super::EncounterPhase::Cults));
        assert_eq!(encounter.players.len(), 5);
        assert_eq!(encounter.monsters.len(), 10);
        assert!(
            encounter
                .players
                .iter()
                .all(|p| p.to == encounter.players[0].to)
        );
        Ok(())
    }

    #[test]
    fn cults_phase_is_an_authored_encounter_input() -> Result<(), serde_json::Error> {
        let encounter: super::Encounter = serde_json::from_value(serde_json::json!({
            "minimum_level": 0, "players": [], "monsters": [],
            "room_min": {"x":33084,"y":31907,"floor":-15},
            "room_max": {"x":33114,"y":31933,"floor":-15},
            "phase": "cults_boss_phase_closures"
        }))?;
        let encoded = serde_json::to_value(encounter)?;
        assert_eq!(encoded["phase"], "cults_boss_phase_closures");
        Ok(())
    }
}

#[cfg(test)]
mod timed_item_placement_tests {
    use super::*;

    #[test]
    fn timed_item_placement_requires_selected_payment_and_journal_write() -> Result<(), String> {
        let source = super::super::load()?
            .into_iter()
            .find(|row| row.key.ends_with("thieves-guild-cathedral-note"))
            .ok_or("Cathedral note")?;
        let placement = source
            .effects
            .timed_item_placement
            .ok_or("wall note placement")?;
        assert_eq!(
            (placement.appearance, placement.lifetime_ms),
            (7872, 300_000)
        );
        assert!(valid(&source));

        let mut invalid = source.clone();
        invalid
            .item_on_target
            .as_mut()
            .ok_or("note payment")?
            .selected_instance = false;
        assert!(!valid(&invalid));

        let mut invalid = source.clone();
        invalid.storage.clear();
        assert!(!valid(&invalid));

        let mut invalid = source;
        invalid.effects.shared.timed_item_placement = Some(TimedItemPlacement {
            lifetime_ms: 0,
            ..placement
        });
        assert!(!valid(&invalid));
        Ok(())
    }
}

#[cfg(test)]
mod hidden_threats_tests {
    use super::*;

    #[test]
    fn q115_hidden_threats_carried_transforms_are_disjoint_and_fenced() -> Result<(), String> {
        let callbacks = super::super::load()?;
        let find = |name: &str| {
            callbacks
                .iter()
                .find(|callback| {
                    callback
                        .key
                        .strip_prefix("oteryn:quest-callback/hidden-threats/")
                        == Some(name)
                })
                .ok_or_else(|| format!("missing Hidden Threats callback {name}"))
        };
        let left = find("merge-27265")?;
        let right = find("merge-27266")?;
        assert!(disjoint_operands(left, right));
        assert!(!disjoint_operands(left, left));
        assert!(valid(left));
        for change in 0..4 {
            let mut invalid = left.clone();
            match change {
                0 => invalid.requires_world_admission = false,
                1 => {
                    invalid
                        .item_on_target
                        .as_mut()
                        .ok_or("tool")?
                        .selected_instance = false
                }
                2 => invalid.item_on_target.as_mut().ok_or("tool")?.count = 2,
                _ => invalid.effects.transform = Some(7823),
            }
            assert!(!valid(&invalid));
        }
        let mut heat = find("heat-first")?.clone();
        assert!(disjoint_operands(&heat, find("heat-second")?));
        assert!(
            heat.effects.target_decay.is_none(),
            "the donor lava has no decay definition"
        );
        heat.effects.target_decay = Some(TargetDecay {
            to: 7824,
            after_ms: 1000,
        });
        assert!(valid(&heat));
        heat.effects.target_decay.as_mut().ok_or("decay")?.after_ms = 0;
        assert!(!valid(&heat));
        Ok(())
    }

    #[test]
    fn q115_hidden_threats_has_both_questline_claims_and_retained_room_routes() -> Result<(), String>
    {
        let callbacks = super::super::load()?;
        let catalogue = super::super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        for callback in callbacks
            .iter()
            .filter(|c| c.key.contains("/hidden-threats/"))
        {
            assert_eq!(callback.quest, "oteryn:quest.tibia_tales");
            assert!(
                catalogue.catalogue().transition(&callback.key).is_some(),
                "{}",
                callback.key
            );
        }
        let old_pin = crate::quest::published_quest_pins::hash(
            b"3e47096ea96ec29008c3666724672aeea3489bcd8e02ce3131c5be0a2837f05f",
        );
        assert!(
            crate::quest::npc_rules::legacy_defaults(
                catalogue.catalogue(),
                "oteryn:quest.tibia_tales",
                &old_pin,
            )
            .is_some(),
            "an existing Tibia Tales character must still be admitted"
        );
        let exits: Vec<_> = callbacks
            .iter()
            .filter(|c| c.key.contains("/hidden-threats/fragments-"))
            .collect();
        assert_eq!(exits.len(), 5);
        assert!(
            exits
                .iter()
                .all(|exit| exit.effects.required_claimed_rewards.len() == 2)
        );
        let rooms: Vec<_> = callbacks
            .iter()
            .filter(|c| c.key.contains("/hidden-threats/cave-spider-"))
            .collect();
        assert_eq!(rooms.len(), 2);
        assert!(
            rooms
                .iter()
                .all(|room| room.personal_room_entry().is_some())
        );
        Ok(())
    }
}

#[cfg(test)]
mod king_zelos_tests {
    use super::*;

    #[test]
    fn king_zelos_ritual_is_loaded_from_the_grave_danger_lever() -> Result<(), String> {
        let rows = super::super::load()?;
        let lever = rows
            .iter()
            .find(|row| row.key.ends_with("questpc7-grave-zelos-lever"))
            .ok_or("King Zelos lever")?;
        let encounter = lever
            .effects
            .encounter
            .as_ref()
            .ok_or("King Zelos encounter")?;
        assert_eq!(encounter.phase, Some(EncounterPhase::KingZelos));
        assert!(
            encounter
                .monsters
                .iter()
                .any(|monster| monster.creature == "oteryn:creature.king_zelos")
        );
        let objective = crate::quest::death_objectives::load()?
            .iter()
            .find(|rule| rule.key == crate::quest::grave_danger::ZELOS_DEATH)
            .ok_or("King Zelos death objective")?;
        assert!(objective.guardian.is_none());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn q115_elemental_machine_routes_and_latch_load() -> Result<(), String> {
        let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = crate::quest::world_callbacks::load_for(loaded.catalogue())?;
        let elemental: Vec<_> = callbacks
            .iter()
            .filter(|callback| callback.quest == crate::quest::elemental_spheres::QUEST)
            .collect();
        let transport: Vec<_> = elemental
            .iter()
            .filter(|row| row.effects.paired_transform.is_some() && row.teleport.is_some())
            .collect();
        assert_eq!(transport.len(), 8);
        for route in transport {
            let book = crate::quest::world_callbacks::primary_transition(route)?;
            assert!(matches!(book.effects.as_slice(), [effect]
                if matches!(effect.effect, crate::quest::QuestEffectKind::AddWithBinding { delta: -20, .. })));
            assert!(elemental.iter().any(|fallback| {
                fallback.selector == route.selector
                    && fallback.teleport.is_none()
                    && fallback.effects.paired_transform == route.effects.paired_transform
                    && crate::quest::world_callbacks::phase::exclusive(route, fallback)
            }));
        }
        let switches: Vec<_> = elemental
            .iter()
            .filter_map(|row| row.effects.shared_latch.as_ref().map(|latch| (row, latch)))
            .collect();
        assert_eq!(switches.len(), 4);
        let (_, latch) = switches[0];
        assert!(
            switches
                .iter()
                .all(|(row, config)| *config == latch && latch.valid(row))
        );
        assert_eq!(
            switches
                .iter()
                .flat_map(|(row, _)| row.effects.scene.iter().flat_map(|scene| &scene.open))
                .map(|edit| edit.position)
                .collect::<BTreeSet<_>>()
                .len(),
            20
        );
        Ok(())
    }
}

#[cfg(test)]
mod group_lease_tests {
    #[test]
    fn wrath_payback_group_lease_validates_source_and_modes()
    -> Result<(), Box<dyn std::error::Error>> {
        let document =
            include_str!("../../../../../../content/quests/world-callbacks/wrath-payback.json");
        let callback = super::super::parse_with_provenance(document, true)?
            .into_iter()
            .find(|callback| callback.key.ends_with("wrath-payback"))
            .ok_or("Payback lever")?;
        let encounter = callback
            .effects
            .encounter
            .as_ref()
            .ok_or("Payback encounter")?;
        let group = encounter.group_lease.as_ref().ok_or("Payback lease")?;
        assert!(group.contains(group.staging_min));
        assert!(group.contains(group.staging_max));
        assert!(!group.contains(group.arrival));
        assert!(encounter.overlaps_room(encounter));

        let malformed = [
            ("duration_ms", serde_json::json!(0)),
            ("staging_max", serde_json::json!(group.arrival)),
            ("arrival", serde_json::json!(encounter.monsters[0].position)),
            ("boss_forms", serde_json::json!([group.boss_forms.last()])),
        ];
        let source = serde_json::to_value(callback)?;
        for (field, value) in malformed {
            let mut bad = source.clone();
            bad["effects"]["encounter"]["group_lease"][field] = value;
            let bad = serde_json::json!({"schema": 1, "callbacks": [bad]});
            assert!(
                super::super::parse_with_provenance(&bad.to_string(), true).is_err(),
                "{field}"
            );
        }
        Ok(())
    }

    #[test]
    fn wrath_payback_loads_with_existing_crystal_and_reward_tracks()
    -> Result<(), Box<dyn std::error::Error>> {
        let published = super::super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = published.catalogue();
        let callbacks = super::super::load_for(catalogue)?;
        for key in [
            "authored-wrath-crystal-4",
            "authored-wrath-payback-entrance",
            "authored-wrath-payback",
            "authored-wrath-payback-exit",
            "l1-wayfarer-wardrobe",
        ] {
            assert!(callbacks.iter().any(|row| row.key.ends_with(key)), "{key}");
        }
        assert!(
            super::super::super::death_objectives::load()?
                .iter()
                .any(|row| {
                    row.key == "oteryn:quest-death/authored-wrath-payback-zalamon"
                        && row.required == 2
                })
        );
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn foolish_transient_spawn_requires_once_only_native_use() -> Result<(), Box<dyn std::error::Error>>
{
    let mut data = serde_json::json!({
        "key":"oteryn:quest-callback/transient-test",
        "quest":"oteryn:quest.transient_test",
        "trigger":"use",
        "selector":{"native":{"position":{"x":100,"y":100,"floor":-7},"ordinal":1,"appearance":122}},
        "requires_world_admission":true,
        "reversible":false,"passages":[],
        "storage":[{"track":"oteryn:quest-progress/transient-test/stage","minimum":0,"maximum":0,"set":1}],
        "offerings":[], "return_on_failure":false,"sources":["test"],
        "effects":{
            "floor_reward":"oteryn:item.tibia.i123",
            "transient_spawn":{"creature":"oteryn:creature.cat","direction":"south","lifetime_ms":10000}
        }
    });
    assert!(valid(&serde_json::from_value(data.clone())?));
    data["effects"]["floor_reward"] = "oteryn:item.tibia.i0".into();
    assert!(!valid(&serde_json::from_value(data.clone())?));
    data["effects"]["floor_reward"] = "oteryn:item.tibia.i123".into();
    data["storage"][0]["set"] = 0.into();
    assert!(!valid(&serde_json::from_value(data.clone())?));
    data["storage"][0]["set"] = 1.into();
    data["effects"]["transient_spawn"]["lifetime_ms"] = 0.into();
    assert!(!valid(&serde_json::from_value(data)?));
    Ok(())
}

#[cfg(test)]
#[test]
fn foolish_basket_and_bozo_programme_load() -> Result<(), String> {
    let loaded = crate::quest::loader::load_embedded_quest_state("foolish-quest")
        .map_err(|error| format!("{error:?}"))?;
    let basket = super::load()?
        .into_iter()
        .find(|callback| callback.key == "oteryn:quest-callback/foolish-cat-basket")
        .ok_or("basket callback")?;
    assert!(loaded.catalogue().transition(&basket.key).is_some());
    assert!(basket.effects.floor_reward.is_some());
    for name in [
        "cut_flower",
        "watch_era",
        "shave_emperor",
        "crate_swapped",
        "collect_sulphur",
    ] {
        let track = format!("oteryn:quest-progress/quest/u8_1/what_afoolish_quest/{name}");
        assert_eq!(
            loaded.catalogue().track(&track).map(|track| track.initial),
            Some(0)
        );
    }
    let final_stage = loaded
        .catalogue()
        .transition("oteryn:quest-reward/foolish-stage-35")
        .ok_or("Bozo finale")?;
    assert!(final_stage.completes);
    Ok(())
}

#[cfg(test)]
mod probability_tests {
    use super::*;

    #[test]
    fn drefia_amphora_is_admitted_as_a_fenced_world_callback() -> Result<(), String> {
        let callbacks = super::super::load()?;
        let amphora = callbacks
            .iter()
            .find(|callback| callback.key == "oteryn:quest-callback/gravedigger-amphora")
            .ok_or("missing amphora callback")?;
        assert!(amphora.requires_world_admission);
        assert!(amphora.item_reward().is_some());
        let chance = amphora
            .effects
            .reward_chance
            .as_ref()
            .ok_or("missing odds")?;
        assert_eq!((chance.numerator, chance.denominator), (1, 30));
        assert_eq!((1..=30).filter(|&draw| chance.wins(draw)).count(), 1);
        assert!(!chance.wins(0));
        assert!(!chance.wins(31));

        let mut invalid = amphora.clone();
        invalid.requires_world_admission = false;
        assert!(!valid_reward_chance(&invalid, chance));
        invalid.requires_world_admission = true;
        invalid.completes = true;
        assert!(!valid_reward_chance(&invalid, chance));
        Ok(())
    }

    #[test]
    fn drefia_heart_progress_is_available_to_omrabas() -> Result<(), String> {
        let loaded = crate::quest::loader::load_embedded_quest_state("drefia-test")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        let callbacks = super::super::load()?;
        let amphora = callbacks
            .iter()
            .find(|callback| callback.key == "oteryn:quest-callback/gravedigger-amphora")
            .ok_or("amphora")?;
        let [accepted, found] = amphora.storage.as_slice() else {
            return Err("amphora guards".to_owned());
        };
        let transition = catalogue
            .transition(&amphora.key)
            .ok_or("search transition")?;
        assert_eq!(
            catalogue.evaluate(transition, &Default::default(), 0),
            Err(crate::quest::QuestRefusal::StageMismatch)
        );
        let stored = std::collections::BTreeMap::from([(accepted.track.clone(), accepted.set)]);
        let changes = catalogue
            .evaluate(transition, &stored, 0)
            .map_err(|error| format!("{error:?}"))?;
        let hand_in = "oteryn:quest-reward/gravedigger-of-drefia/mission07";
        let return_heart = catalogue
            .transition(hand_in)
            .ok_or("heart hand-in transition")?;
        assert_eq!(
            catalogue.evaluate(return_heart, &stored, 0),
            Err(crate::quest::QuestRefusal::StageMismatch)
        );
        let success = changes
            .into_iter()
            .map(|change| (change.track, change.after))
            .collect();
        assert!(catalogue.evaluate(return_heart, &success, 0).is_ok());
        assert_eq!(success.get(&found.track), Some(&found.set));
        Ok(())
    }

    #[test]
    fn drefia_registered_progress_reaches_the_final_reward() -> Result<(), String> {
        let loaded = crate::quest::loader::load_embedded_quest_state("drefia-test")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        let quest = "oteryn:quest.the_gravedigger_of_drefia_quest";
        let mut stages: Vec<_> = catalogue
            .transitions
            .values()
            .filter(|stage| {
                stage.quest == quest
                    && (stage
                        .key
                        .starts_with("oteryn:quest-reward/gravedigger-of-drefia/")
                        || stage.key.starts_with("oteryn:quest-callback/gravedigger-")
                        || stage.key == "oteryn:quest-death/gravedigger-necromancer-servant")
            })
            .collect();
        let mut stored = std::collections::BTreeMap::new();
        let finish = "oteryn:quest-reward/gravedigger-of-drefia/mission76";
        loop {
            let Some((index, changes)) = stages.iter().enumerate().find_map(|(index, stage)| {
                catalogue
                    .evaluate(stage, &stored, 0)
                    .ok()
                    .map(|changes| (index, changes))
            }) else {
                return Err(format!("Drefia progression stopped at {stored:?}"));
            };
            let stage = stages.remove(index);
            if stage.key == finish {
                assert!(stage.completes);
                break;
            }
            stored.extend(
                changes
                    .into_iter()
                    .map(|change| (change.track, change.after)),
            );
        }
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn q115_generated_arenas_load_and_bad_timed_selectors_are_refused() -> Result<(), String> {
    let document = super::DREAM_COURTS_ENCOUNTERS;
    let callbacks = super::parse(document)?;
    assert_eq!(callbacks.len(), 2);
    assert!(
        super::load()?
            .iter()
            .filter(|callback| callbacks.contains(callback))
            .count()
            == 2
    );
    let mut invalid: serde_json::Value =
        serde_json::from_str(document).map_err(|error| error.to_string())?;
    let tiles = &mut invalid["callbacks"][0]["effects"]["encounter"]["phase"]["timed_interaction"]
        ["mechanic"]["tile_window"]["tiles"];
    tiles[1] = tiles[0].clone();
    assert!(super::parse(&invalid.to_string()).is_err());
    Ok(())
}

#[cfg(test)]
mod ward_waves_tests {
    use super::*;

    #[test]
    fn ward_waves_embedded_finale_uses_the_existing_quest_catalogue() -> Result<(), String> {
        let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = super::super::load_for(loaded.catalogue())?;
        let lever = callbacks
            .iter()
            .find(|callback| callback.key.ends_with("/brainstealer-lever"))
            .ok_or("lever binding")?;
        let encounter = lever.effects.encounter.as_ref().ok_or("ward encounter")?;
        let Some(EncounterPhase::WardWaves(config)) = &encounter.phase else {
            return Err("ward waves missing".into());
        };
        assert_eq!(config.thresholds, [50, 25]);
        assert_eq!(config.wards.len(), 2);
        let mut invalid = lever.clone();
        let invalid_config = invalid
            .effects
            .encounter
            .as_mut()
            .and_then(|e| e.phase.as_mut());
        if let Some(EncounterPhase::WardWaves(waves)) = invalid_config {
            waves.thresholds.reverse();
        }
        assert!(!valid(&invalid));
        let access = callbacks
            .iter()
            .find(|callback| callback.key.ends_with("/brainstealer-access"))
            .ok_or("access binding")?;
        assert!(access.is_read_only() && access.effects.scripted_teleport);
        for key in [
            "oteryn:quest-transition/too-hot/brainstealer-defeated",
            "oteryn:quest-reward/too-hot-brainstealer-hand-in",
        ] {
            assert!(loaded.catalogue().transition(key).is_some(), "{key}");
        }
        Ok(())
    }
}

#[cfg(test)]
mod encounter_deployment_tests {
    #[test]
    fn blood_brothers_deployments_require_an_admitted_world_write() -> Result<(), String> {
        let callbacks = super::super::load()?;
        let mut checked = 0;
        for row in callbacks.into_iter().filter(|callback| {
            callback.key.contains("blood-brothers-")
                && callback.effects.encounter_deployment.is_some()
        }) {
            let mut document = serde_json::json!({"schema": 1, "callbacks": [row]});
            super::super::parse(&document.to_string())?;
            document["callbacks"][0]["requires_world_admission"] = serde_json::json!(false);
            assert!(super::super::parse(&document.to_string()).is_err());
            checked += 1;
        }
        assert!(checked >= 2);
        Ok(())
    }

    #[test]
    fn blood_brothers_native_catalogue_has_the_ash_and_crest_transitions() -> Result<(), String> {
        let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        for row in crate::quest::reward_callbacks::load_for(loaded.catalogue())?
            .into_iter()
            .filter(|row| row.key.contains("questpc7-blood-brothers-"))
        {
            let transition = loaded.catalogue().transition(&row.key).ok_or(&row.key)?;
            assert_eq!(transition.completes, row.key.ends_with("report-10"));
        }
        Ok(())
    }
}
