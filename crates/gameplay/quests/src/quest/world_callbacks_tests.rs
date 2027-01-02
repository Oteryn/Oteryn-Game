#[cfg(test)]
mod tests {
    #[test]
    fn a_malformed_world_document_is_refused() {
        assert_eq!(check(), Ok(()));
        assert!(load_callback_documents(&[("broken.json", "{")], &[]).is_err());
    }

    #[test]
    fn r4a2_world_documents_extend_the_shared_registry() -> Result<(), String> {
        let shared = load_callback_documents(&[], &[])?;
        let original = shared
            .iter()
            .find(|callback| callback.key.ends_with("/postman-folda-mailbox"))
            .ok_or("shared callback")?;
        let wire = |callback: &Callback| {
            serde_json::json!({"schema": 1, "callbacks": [callback]}).to_string()
        };
        let mut added = original.clone();
        added.key.push_str("-test-entry");
        added.selector.action = Some(42);
        let collision = wire(&added);
        added.selector.action = original.selector.action;
        added
            .selector
            .native
            .as_mut()
            .ok_or("native selector")?
            .position
            .x = 1;
        let valid = wire(&added);
        let loaded = load_callback_documents(&[("fixture.json", &valid)], &[])?;
        assert_eq!(loaded.len(), shared.len() + 1);
        assert!(loaded.contains(&added));
        assert!(loaded.contains(original));

        // A written null is neither a donor row nor an authored one, in both document kinds.
        parse(&valid)?;
        let null = valid.replacen('{', "{\"provenance\":null,", 1);
        assert!(parse(&null).is_err());
        let error = load_callback_documents(&[("null.json", &null)], &[])
            .err()
            .ok_or("null provenance was admitted")?;
        assert!(error.starts_with("null.json"), "{error}");

        parse(&collision)?;
        let error = load_callback_documents(&[("collision.json", &collision)], &[])
            .err()
            .ok_or("duplicate placement was admitted")?;
        assert!(error.contains("conflicts with"), "{error}");
        assert!(error.starts_with("collision.json: "), "{error}");

        // Two entries on one placement: the error names both files.
        let mut second = added.clone();
        second.key.push_str("-second");
        let error = load_callback_documents(
            &[("first.json", &valid), ("second.json", &wire(&second))],
            &[],
        )
        .err()
        .ok_or("duplicate selector was admitted")?;
        assert!(error.starts_with("first.json, second.json: "), "{error}");

        let duplicate = wire(original);
        for bad in [
            "{",
            r#"{"schema":2,"callbacks":[]}"#,
            r#"{"schema":1,"callbacks":[],"extra":true}"#,
            &duplicate,
        ] {
            assert!(
                load_callback_documents(&[("bad.json", bad)], &[]).is_err(),
                "{bad}"
            );
        }
        assert!(
            load_callback_documents(&[("first.json", &valid), ("second.json", &valid)], &[])
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn tibia_tales_kit_rules_admit_the_rectangle_and_keep_distinct_receipts() -> Result<(), String>
    {
        let loaded = crate::quest::loader::load_embedded_quest_state("q115-tibia-tales")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = super::load_for(loaded.catalogue())?;
        let kits: Vec<_> = callbacks
            .iter()
            .filter(|row| {
                row.key
                    .starts_with("oteryn:quest-callback/tibia-tales/jack-kit-")
            })
            .collect();
        assert_eq!(kits.len(), 5);
        let mut receipts = std::collections::BTreeSet::new();
        for kit in kits {
            let [first, last] = kit.effects.direct_use_area.ok_or("room")?;
            assert!(kit.admits_direct_use(first));
            assert!(kit.admits_direct_use(last));
            assert!(!kit.admits_direct_use(super::Position {
                x: first.x - 1,
                ..first
            }));
            assert!(!kit.admits_direct_use(super::Position {
                floor: first.floor + 1,
                ..first
            }));
            let item = kit.item_on_target.as_ref().ok_or("kit tool")?;
            assert_eq!(item.count, 1);
            assert!(item.selected_instance && !item.reusable);
            let receipt = kit.storage.last().ok_or("kit receipt")?;
            assert_eq!((receipt.minimum, receipt.maximum, receipt.set), (0, 0, 1));
            assert!(receipts.insert(&receipt.track));
            assert!(loaded.catalogue().transition(&kit.key).is_some());
        }
        Ok(())
    }

    #[test]
    fn life_ring_cache_mounts_a_completing_container_claim() -> Result<(), String> {
        let callbacks = super::load()?;
        let cache = callbacks
            .iter()
            .find(|callback| callback.key == "oteryn:quest-callback/authored-life-ring-cache")
            .ok_or("Life Ring cache")?;
        let reward = cache.item_reward().as_ref().ok_or("cache reward")?;
        assert_eq!(reward.item, "oteryn:item.tibia.i2853");
        assert_eq!(reward.count, 1);
        assert!(reward.backpack_outputs.is_empty());
        assert_eq!(reward.contents.len(), 2);
        assert_eq!(reward.contents[0].item, "oteryn:item.tibia.i3052");
        assert_eq!(reward.contents[1].item, "oteryn:item.tibia.i3085");
        assert!(reward.contents.iter().all(|child| child.count == 1));
        assert!(super::primary_transition(cache)?.completes);
        Ok(())
    }

    #[test]
    fn liquid_black_mounts_coordinates_and_quick_access() -> Result<(), String> {
        use super::{Position, Trigger, load, primary_transition};
        let callbacks = load()?;
        for (name, x, y, floor, ordinal, appearance) in [
            ("coordinates", 33519, 31308, -8, 2, 2472),
            ("quick-access", 33478, 31312, -7, 2, 1949),
        ] {
            let key = format!("oteryn:quest-callback/authored-liquid-black-{name}");
            let callback = callbacks
                .iter()
                .find(|callback| callback.key == key)
                .ok_or_else(|| format!("missing {key}"))?;
            let selector = callback.selector.native.as_ref().ok_or("native selector")?;
            assert_eq!(selector.position, Position { x, y, floor });
            assert_eq!(
                (selector.ordinal, selector.appearance),
                (ordinal, appearance)
            );
            let visitor = &callback.storage[0];
            assert_eq!(visitor.track, crate::quest::liquid_black::VISITOR);
            if name == "coordinates" {
                assert_eq!(callback.trigger, Trigger::Use);
                assert_eq!((visitor.minimum, visitor.maximum, visitor.set), (1, 1, 2));
                let reward = callback.item_reward().as_ref().ok_or("coordinates")?;
                assert_eq!(reward.item, "oteryn:item.tibia.i14176");
                assert_eq!(reward.count, 1);
                assert_eq!(primary_transition(callback)?.effects.len(), 1);
            } else {
                assert_eq!(callback.trigger, Trigger::StepIn);
                assert!(callback.return_on_failure && callback.is_read_only());
                assert_eq!(callback.effects.teleport_effect, Some(11));
                assert_eq!(visitor.minimum, 4);
                let destination = (name == "quick-access").then_some(Position {
                    x: 33446,
                    y: 31288,
                    floor: -14,
                });
                assert_eq!(callback.teleport, destination);
            }
        }
        Ok(())
    }

    #[test]
    fn lion_inscriptions_mount_once_only_scroll_milestones() -> Result<(), String> {
        use super::{Position, Trigger, load, primary_transition};
        let callbacks = load()?;
        for (name, x, y, appearance) in [
            ("snake", 33095, 32244, 499),
            ("lizard", 33130, 32300, 518),
            ("scorpion", 33109, 32329, 499),
            ("hyena", 33127, 32340, 499),
        ] {
            let key = format!("oteryn:quest-callback/authored-lions-rock-inscription-{name}");
            let callback = callbacks
                .iter()
                .find(|callback| callback.key == key)
                .ok_or_else(|| format!("missing {key}"))?;
            assert_eq!(callback.trigger, Trigger::StepIn);
            let selector = callback.selector.native.as_ref().ok_or("native selector")?;
            assert_eq!(selector.position, Position { x, y, floor: -9 });
            assert_eq!((selector.ordinal, selector.appearance), (0, appearance));
            assert_eq!(callback.present.len(), 1);
            assert_eq!(callback.present[0].item, "oteryn:item.tibia.i21467");
            assert_eq!(callback.present[0].count, 1);
            assert!(
                callback
                    .success_message
                    .as_deref()
                    .is_some_and(|text| text.contains(name) || text.contains("hyaena"))
            );
            let transition = primary_transition(callback)?;
            assert_eq!(transition.effects.len(), 2);
            let flag = &callback.storage[0];
            assert!(flag.track.ends_with(&format!("/{name}_sign")));
            assert_eq!((flag.minimum, flag.maximum, flag.set), (0, 0, 1));
            let questline = &callback.storage[1];
            assert_eq!(questline.track, crate::quest::lions_rock::QUESTLINE);
            assert!(questline.increment);
            assert_eq!(questline.set, 1);
        }
        Ok(())
    }

    #[test]
    fn tibia_tales_spider_cult_binds_all_four_native_eggs() -> Result<(), String> {
        let loaded = crate::quest::loader::load_embedded_quest_state("q115-tibia-tales")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = super::load_for(loaded.catalogue())?;
        let eggs: Vec<_> = callbacks
            .iter()
            .filter(|row| {
                row.key
                    .starts_with("oteryn:quest-callback/tibia-tales/spider-egg-")
            })
            .collect();
        assert_eq!(eggs.len(), 4);
        for egg in eggs {
            assert_eq!(egg.selector.appearance, Some(233));
            assert_eq!(egg.effects.transform, Some(234));
            let spawn = egg.effects.weapon_destruction.as_ref().ok_or("spawn")?;
            assert_eq!(spawn.creature, "oteryn:creature.giant_spider");
            assert!(egg.requires_world_admission);
            assert!(loaded.catalogue().transition(&egg.key).is_some());
        }
        Ok(())
    }

    #[test]
    fn classic_quest_readables_bind_world_use_at_the_written_items() -> Result<(), String> {
        use super::{Position, Trigger, load};

        let callbacks = load()?;
        for (key, position, appearance, phrase) in [
            (
                "oteryn:quest-callback/iron-helmet-porgol-account",
                Position {
                    x: 32769,
                    y: 32224,
                    floor: -7,
                },
                3506,
                "Dear Muriel! My apprentice behaves strangely lately.",
            ),
            (
                "oteryn:quest-callback/isle-of-the-mists-book",
                Position {
                    x: 32855,
                    y: 32331,
                    floor: -7,
                },
                2838,
                "leave the Isle of the Mists",
            ),
        ] {
            let row = callbacks.iter().find(|row| row.key == key).ok_or(key)?;
            assert_eq!(row.trigger, Trigger::Use);
            assert_eq!(row.selector.position, Some(position));
            assert_eq!(row.selector.appearance, Some(appearance));
            assert!(!row.requires_durable_commit());
            assert!(
                row.success_message
                    .as_deref()
                    .is_some_and(|text| text.contains(phrase))
            );
        }
        Ok(())
    }

    #[test]
    fn mastermind_source_caches_load_with_exact_container_allocations() -> Result<(), String> {
        let callbacks = super::load()?;
        for (suffix, position, appearance, ordinal, contents) in [
            (
                "first",
                (32216, 31168, -11),
                2473,
                1,
                vec![(7440, 1), (3031, 78)],
            ),
            (
                "second",
                (32084, 31062, -10),
                2472,
                2,
                vec![(7440, 1), (3031, 100), (3031, 23), (7159, 1), (7158, 2)],
            ),
        ] {
            let key = format!("oteryn:quest-callback/authored-mastermind-{suffix}");
            let callback = callbacks.iter().find(|c| c.key == key).ok_or(key)?;
            let (x, y, floor) = position;
            assert_eq!(
                callback.selector.position,
                Some(super::Position { x, y, floor })
            );
            assert_eq!(callback.selector.appearance, Some(appearance));
            assert_eq!(callback.selector.ordinal, Some(ordinal));
            let reward = callback.effects.item_reward.as_ref().ok_or("source bag")?;
            assert_eq!(reward.item, "oteryn:item.tibia.i2853");
            assert_eq!(reward.count, 1);
            assert!(reward.backpack_outputs.is_empty());
            assert_eq!(reward.contents.len(), contents.len());
            for (actual, (item, count)) in reward.contents.iter().zip(contents) {
                assert_eq!(actual.item, format!("oteryn:item.tibia.i{item}"));
                assert_eq!(actual.count, count);
            }
        }
        Ok(())
    }

    #[test]
    fn kormarak_binds_the_native_body_and_coffin_room() -> Result<(), String> {
        let callbacks = super::load()?;
        let body = callbacks
            .iter()
            .find(|c| c.key == "oteryn:quest-callback/authored-kormarak-reward")
            .ok_or("Kormarak body")?;
        assert_eq!(
            body.selector.position,
            Some(super::Position {
                x: 32552,
                y: 32200,
                floor: -11
            })
        );
        assert_eq!(body.selector.appearance, Some(4240));
        assert_eq!(body.selector.ordinal, Some(1));
        let objectives = super::super::death_objectives::load()?;
        let objective = objectives
            .iter()
            .find(|objective| objective.quest == body.quest)
            .ok_or("Kormarak death objective")?;
        assert!(objective.matches("oteryn:creature.demon_skeleton", 32552, 32198, 11));
        assert!(
            objective.guardian.is_none(),
            "the source map already spawns the creature"
        );

        Ok(())
    }

    #[test]
    fn temple_poison_route_gates_the_forcefield_room() -> Result<(), String> {
        let callbacks = super::load()?;
        let route = callbacks
            .iter()
            .find(|c| c.key == "oteryn:quest-callback/authored-kormarak-poison-route")
            .ok_or("poison route callback")?;
        assert_eq!(route.trigger, super::Trigger::StepIn);
        assert_eq!(
            route.selector.position,
            Some(super::Position {
                x: 32497,
                y: 32216,
                floor: -12
            })
        );
        assert_eq!(route.selector.ordinal, Some(0));
        let room = callbacks
            .iter()
            .find(|c| c.key == "oteryn:quest-callback/authored-kormarak-inner")
            .ok_or("forcefield room callback")?;
        assert!(room.storage.iter().any(|s| s.track
            == "oteryn:quest-progress/chosen/kormarak/gas-route"
            && s.minimum == 1
            && s.preserve));
        Ok(())
    }

    #[test]
    fn inukaya_sled_requires_the_native_cure_checkpoint_and_a_ham_each_way() -> Result<(), String> {
        let callbacks = super::load()?;
        for (direction, source, destination) in [
            ("east", (32367, 31058), (32407, 31067)),
            ("west", (32409, 31066), (32365, 31059)),
        ] {
            let key = format!("oteryn:quest-callback/ice-islands/inukaya-sled-{direction}");
            let callback = callbacks.iter().find(|c| c.key == key).ok_or(key)?;
            let selector = callback.selector.native.as_ref().ok_or("native sled")?;
            assert_eq!(
                selector.position,
                super::Position {
                    x: source.0,
                    y: source.1,
                    floor: -7
                }
            );
            assert_eq!(selector.ordinal, 1);
            assert_eq!(selector.appearance, 7266);
            assert_eq!(
                callback.teleport,
                Some(super::Position {
                    x: destination.0,
                    y: destination.1,
                    floor: -7
                })
            );
            assert!(callback.return_on_failure);
            assert!(callback.requires_world_admission);
            assert!(
                callback
                    .storage
                    .iter()
                    .any(|s| s.track.ends_with("/mission06")
                        && s.minimum == 8
                        && s.maximum == 8
                        && s.preserve)
            );
            let input = callback.item_on_target.as_ref().ok_or("Ham input")?;
            assert!(input.on_step);
            assert_eq!(input.item, "oteryn:item.tibia.i3582");
            assert_eq!(input.count, 1);
        }
        Ok(())
    }

    #[test]
    fn valley_uses_the_three_placed_shrines() -> Result<(), String> {
        let callbacks = super::load()?;
        for (suffix, x, y, floor, item, progress) in [
            ("inukaya", 32463, 31092, -5, 50336, (-1, 1, 2)),
            ("muggy-plains", 33187, 31191, -6, 50337, (2, 2, 3)),
            ("kilmaresh", 33836, 31677, -4, 50338, (3, 3, 4)),
        ] {
            let key = format!("oteryn:quest-callback/authored-mystery-{suffix}");
            let callback = callbacks.iter().find(|c| c.key == key).ok_or(key)?;
            assert_eq!(
                callback.selector.position,
                Some(super::Position { x, y, floor })
            );
            assert_eq!(callback.selector.appearance, Some(10225));
            assert_eq!(callback.selector.ordinal, Some(1));
            let [storage] = callback.storage.as_slice() else {
                return Err("expected the Valley fragment stage".into());
            };
            assert_eq!((storage.minimum, storage.maximum, storage.set), progress);
            assert_eq!(
                callback
                    .effects
                    .item_reward
                    .as_ref()
                    .ok_or("shrine reward")?
                    .item,
                format!("oteryn:item.tibia.i{item}")
            );
        }
        Ok(())
    }

    #[test]
    fn completion_is_bounded_terminal_and_requires_unique_claim_identities() -> Result<(), String> {
        let document: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/quests/shared-access-callbacks.json"
        ))
        .map_err(|error| error.to_string())?;
        let callback = document["callbacks"]
            .as_array()
            .ok_or("callbacks")?
            .iter()
            .find(|row| row["key"] == "oteryn:quest-callback/elvenbane-return-after-defenders")
            .ok_or("completion")?
            .clone();
        let input = serde_json::json!({"schema":1,"callbacks":[callback]});
        let parsed = super::parse(&input.to_string())?;
        assert!(super::primary_transition(&parsed[0])?.completes);
        assert_eq!(
            parsed[0]
                .effects
                .quest_completion
                .as_ref()
                .ok_or("completion gate")?
                .claimed_rewards()
                .ok_or("current quest completion")?
                .len(),
            4
        );
        assert_eq!(
            parsed[0].storage.len(),
            8,
            "one atomic terminal phase and source counter write"
        );
        for bad in [
            serde_json::json!(["invalid"]),
            serde_json::json!(["oteryn:reward-claim.x", "oteryn:reward-claim.x"]),
            serde_json::json!(
                (0..9)
                    .map(|i| format!("oteryn:reward-claim.x{i}"))
                    .collect::<Vec<_>>()
            ),
        ] {
            let mut changed = input.clone();
            changed["callbacks"][0]["effects"]["quest_completion"]["claimed_rewards"] = bad;
            assert!(super::parse(&changed.to_string()).is_err());
        }
        let mut changed_source = input.clone();
        changed_source["callbacks"][0]["sources"][0] = serde_json::json!(
            "crystal:9f5a72c64b87b222a0c8f7c130dadf8e2f125c6d:data-global/startup/tables/chest.lua:2551-2580#sha256:changed"
        );
        assert!(
            super::parse(&changed_source.to_string()).is_err(),
            "current donor citation remains exact"
        );
        let mut changed = input;
        for storage in changed["callbacks"][0]["storage"]
            .as_array_mut()
            .ok_or("storage")?
        {
            storage["preserve"] = serde_json::json!(true);
        }
        assert!(
            super::parse(&changed.to_string()).is_err(),
            "read-only storage cannot finish a quest"
        );
        Ok(())
    }

    #[test]
    fn bounded_position_aliases_share_one_step_callback() -> Result<(), String> {
        let document: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/quests/shared-access-callbacks.json"
        ))
        .map_err(|error| error.to_string())?;
        let callback = document["callbacks"]
            .as_array()
            .ok_or("callbacks")?
            .iter()
            .find(|c| c["key"] == "oteryn:quest-callback/elvenbane-basement-entry")
            .ok_or("activation")?
            .clone();
        let mut input = serde_json::json!({"schema":1,"callbacks":[callback]});
        let alias = serde_json::json!({"x":32598,"y":31653,"floor":-8});
        input["callbacks"][0]["selector"]["position_aliases"] = serde_json::json!([alias.clone()]);
        assert!(
            parse(&input.to_string()).is_ok(),
            "bounded alternate source position must retain one callback identity"
        );
        for bad in 0..6 {
            let mut value = input.clone();
            match bad {
                0 => {
                    value["callbacks"][0]["selector"]["position_aliases"] =
                        serde_json::json!([alias.clone(), alias.clone()])
                }
                1 => {
                    value["callbacks"][0]["selector"]["position_aliases"] =
                        serde_json::json!([{"x":1,"y":1,"floor":1}])
                }
                2 => value["callbacks"][0]["selector"]["position"] = serde_json::Value::Null,
                3 => value["callbacks"][0]["trigger"] = "use".into(),
                4 => {
                    value["callbacks"][0]["selector"]["position_aliases"] = serde_json::Value::Array(
                        (0..MAX_SELECTOR_POSITIONS)
                            .map(|x| serde_json::json!({"x":x,"y":1,"floor":-8}))
                            .collect(),
                    )
                }
                _ => {
                    value["callbacks"][0]["selector"]["position_aliases"] =
                        serde_json::json!([value["callbacks"][0]["selector"]["position"].clone()])
                }
            }
            assert!(
                parse(&value.to_string()).is_err(),
                "invalid alias case{bad}"
            );
        }
        Ok(())
    }

    use super::*;

    #[test]
    fn qengine_shared_access_rejects_ambiguous_or_unbounded_effects() -> Result<(), String> {
        let source: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/quests/shared-access-callbacks.json"
        ))
        .map_err(|e| e.to_string())?;
        parse(&source.to_string())?;
        let callbacks = source["callbacks"].as_array().ok_or("callbacks")?;
        let index = |name: &str| {
            callbacks
                .iter()
                .position(|c| c["key"].as_str().is_some_and(|k| k.ends_with(name)))
                .ok_or(name.to_owned())
        };
        let portals = index("thais-lighthouse-portals")?;
        let encounter = index("annihilator-entry")?;
        let cycle = index("triangle-tower-lever")?;
        for case in 0..8 {
            let mut bad = source.clone();
            match case {
                0 => {
                    bad["callbacks"][portals]["effects"]["portals"]["portals"][1]["position"] = bad
                        ["callbacks"][portals]["effects"]["portals"]["portals"][0]["position"]
                        .clone()
                }
                1 => bad["callbacks"][portals]["effects"]["portals"]["lifetime_us"] = 0.into(),
                2 => {
                    bad["callbacks"][encounter]["effects"]["encounter"]["players"] =
                        serde_json::json!([])
                }
                3 => {
                    bad["callbacks"][encounter]["effects"]["encounter"]["players"][1]["to"] =
                        bad["callbacks"][encounter]["effects"]["encounter"]["players"][0]["to"]
                            .clone()
                }
                4 => {
                    bad["callbacks"][encounter]["effects"]["encounter"]["monsters"][0]["position"]
                        ["floor"] = 1.into()
                }
                5 => bad["callbacks"][cycle]["effects"]["item_cycle"]["create"] = 0.into(),
                6 => bad["callbacks"][cycle]["effects"]["facing"] = "north".into(),
                _ => bad["callbacks"][cycle]["effects"]["unknown"] = true.into(),
            }
            assert!(
                parse(&bad.to_string()).is_err(),
                "invalid effect case {case}"
            );
        }
        Ok(())
    }

    #[test]
    fn conditional_storage_compiles_exact_value_effect_and_rejects_guard_overloading()
    -> Result<(), String> {
        let callback = serde_json::json!({
            "key":"oteryn:quest-callback/conditional-reset", "quest":"oteryn:quest/conditional-reset",
            "trigger":"use", "selector":{"position":{"x":1,"y":2,"floor":-7}},
            "reversible":false, "passages":[], "offerings":[], "return_on_failure":false,
            "storage":[{"track":"oteryn:quest-progress/conditional-reset/flag", "minimum":-1,"maximum":2,"set":0,"set_if":1}],
            "sources":["crystal:201189f871d23597b82caf88fd611454a2ddefb8:fixture.lua:1"]
        });
        let encoded = |callback: serde_json::Value| {
            serde_json::json!({"schema":1,"callbacks":[callback]}).to_string()
        };
        let callbacks = parse(&encoded(callback.clone()))?;
        let catalogue = extend_callbacks(
            QuestStateCatalogue::empty("content-1").ok_or("catalogue")?,
            &callbacks,
        )?;
        let effect = catalogue
            .transition("oteryn:quest-callback/conditional-reset")
            .ok_or("transition")?
            .effects[0]
            .effect;
        assert_eq!(
            effect,
            QuestEffectKind::SetIf {
                equals: 1,
                value: 0
            }
        );
        for (field, value) in [
            ("set_if", serde_json::json!(3)),
            ("read_only", serde_json::json!(true)),
            ("preserve", serde_json::json!(true)),
        ] {
            let mut invalid = callback.clone();
            invalid["storage"][0][field] = value;
            assert!(parse(&encoded(invalid)).is_err());
        }
        Ok(())
    }

    #[test]
    fn conditional_failure_destination_requires_returning_step_and_native_floor()
    -> Result<(), String> {
        let document: serde_json::Value =
            serde_json::from_str(EMBEDDED).map_err(|e| e.to_string())?;
        let mut callback = document["callbacks"]
            .as_array()
            .ok_or("callbacks")?
            .iter()
            .find(|c| {
                c["key"]
                    .as_str()
                    .is_some_and(|k| k.ends_with("liquid-black-shortcut"))
            })
            .cloned()
            .ok_or("returning step")?;
        callback["failure_teleport"] = serde_json::json!({"x":32818,"y":31599,"floor":-9});
        let encoded = |callback: serde_json::Value| {
            serde_json::json!({"schema":1,"callbacks":[callback]}).to_string()
        };
        assert!(parse(&encoded(callback.clone())).is_ok());
        for (field, value) in [
            ("trigger", serde_json::json!("use")),
            ("return_on_failure", serde_json::json!(false)),
            (
                "failure_teleport",
                serde_json::json!({"x":1,"y":2,"floor":-16}),
            ),
        ] {
            let mut invalid = callback.clone();
            invalid[field] = value;
            assert!(parse(&encoded(invalid)).is_err());
        }
        Ok(())
    }

    #[test]
    fn native_counterparts_and_teleport_cues_fail_closed() -> Result<(), String> {
        let callback = load()?
            .into_iter()
            .find(|c| c.key.ends_with("/ancient-tombs-morguthis-entry"))
            .ok_or("native room")?;
        let wire = |c: &Callback| serde_json::json!({"schema":1,"callbacks":[c]}).to_string();
        parse(&wire(&callback))?;
        let mut invalid = callback.clone();
        invalid
            .selector
            .native
            .as_mut()
            .ok_or("native binding")?
            .position
            .floor = 1;
        assert!(parse(&wire(&invalid)).is_err());
        let mut invalid = callback.clone();
        invalid
            .selector
            .native
            .as_mut()
            .ok_or("native binding")?
            .appearance = 0;
        assert!(parse(&wire(&invalid)).is_err());
        for effect in [0, MAX_MAGIC_EFFECT + 1] {
            let mut invalid = callback.clone();
            invalid.effects.teleport_effect = Some(effect);
            assert!(parse(&wire(&invalid)).is_err());
        }
        let mut invalid = callback.clone();
        invalid.teleport = None;
        assert!(parse(&wire(&invalid)).is_err());
        let mut native_only = callback;
        native_only.selector.unique = None;
        parse(&wire(&native_only))?;
        native_only.selector.native = None;
        assert!(parse(&wire(&native_only)).is_err(), "no wildcard selector");
        let mut closed_rule = load()?
            .into_iter()
            .find(|c| c.native_rule.is_some())
            .ok_or("closed source rule")?;
        parse(&wire(&closed_rule))?;
        closed_rule.selector.native = Some(NativeSelector {
            position: Position {
                x: 7,
                y: 1,
                floor: -7,
            },
            ordinal: 0,
            appearance: 415,
        });
        assert!(
            parse(&wire(&closed_rule)).is_err(),
            "closed source rule cannot acquire an unrelated alias"
        );
        Ok(())
    }

    #[test]
    fn monster_puzzles_and_world_predicates_reject_value_participants() -> Result<(), String> {
        let mut callback = load()?
            .into_iter()
            .find(|c| c.key.ends_with("/behemoth"))
            .ok_or("template")?;
        callback.actor_kind = ActorKind::Monster;
        callback.trigger = Trigger::StepIn;
        callback.selector.position = Some(Position {
            x: 32478,
            y: 31904,
            floor: -5,
        });
        callback.selector.unique = None;
        callback.selector.action = None;
        callback.selector.appearance = Some(431);
        callback.lever = None;
        callback.reversible = false;
        callback.storage.clear();
        callback.passages.clear();
        callback.offerings.clear();
        callback.teleport = None;
        callback.effects.transform = Some(430);
        callback.effects.item_presence = Some(ItemPresence {
            position: Position {
                x: 32478,
                y: 31904,
                floor: -5,
            },
            appearance: 1948,
        });
        let wire = |c: &Callback| serde_json::json!({"schema":1,"callbacks":[c]}).to_string();
        parse(&wire(&callback))?;
        for field in [
            "storage",
            "experience",
            "teleport",
            "minimum_level",
            "item_on_target",
        ] {
            let mut value = serde_json::to_value(&callback).map_err(|e| e.to_string())?;
            value[field] = match field {
                "storage" => {
                    serde_json::json!([{"track":"oteryn:quest-progress/fixture/test","minimum":-1,"maximum":0,"set":1}])
                }
                "experience" => 1.into(),
                "minimum_level" => 30.into(),
                "teleport" => serde_json::json!({"x":1,"y":1,"floor":-7}),
                _ => {
                    serde_json::json!({"item":"oteryn:item.tibia.i3031","count":1,"replacement":null,"target_replacement":null})
                }
            };
            assert!(
                parse(&serde_json::json!({"schema":1,"callbacks":[value]}).to_string()).is_err(),
                "monster accepted {field}"
            );
        }
        callback.actor_kind = ActorKind::Player;
        callback.world_requirements = vec![WorldRequirement {
            hidden: false,
            ground: None,
            position: Position {
                x: 1,
                y: 1,
                floor: -7,
            },
            appearance: 2773,
            ground_stack: None,
        }];
        parse(&wire(&callback))?;
        callback.experience = Some(1);
        assert!(parse(&wire(&callback)).is_err());
        Ok(())
    }

    #[test]
    fn registry_accepts_only_disjoint_phases_of_one_quest() -> Result<(), String> {
        // The Adventurers Guild magic door now sorts first and uses a Use trigger.
        let mut phase_zero = load()?
            .into_iter()
            .find(|row| row.key == "oteryn:quest-callback/alawars-vault-entrance")
            .ok_or("Alawar step entrance")?;
        assert_eq!(phase_zero.trigger, Trigger::StepIn);
        phase_zero.storage = vec![Storage {
            track: "oteryn:quest-progress/fixture/phase".into(),
            minimum: 0,
            maximum: 0,
            set: 1,
            preserve: false,
            increment: false,
            at_least: false,
            read_only: false,
            set_if: None,
            add: None,
        }];
        let mut phase_one = phase_zero.clone();
        phase_one.key.push_str("-phase-one");
        phase_one.storage[0].minimum = 1;
        phase_one.storage[0].maximum = 1;
        validate_registry(&[phase_zero.clone(), phase_one.clone()])?;
        let peers = std::slice::from_ref(&phase_zero);
        validate_entry_ownership(&phase_one, peers.iter())?;
        let mut repeated_zero = phase_zero.clone();
        repeated_zero.key.push_str("-repeated-zero");
        assert!(
            validate_registry(&[phase_zero.clone(), phase_one.clone(), repeated_zero,]).is_err()
        );
        for case in 0..4 {
            let mut invalid = phase_one.clone();
            match case {
                0 => invalid.storage[0].minimum = 0,
                1 => invalid.quest.push_str("-other"),
                2 => invalid.storage.clear(),
                _ => invalid.actor_kind = ActorKind::Monster,
            }
            assert!(validate_entry_ownership(&invalid, peers.iter()).is_err());
            assert!(validate_registry(&[phase_zero.clone(), invalid]).is_err());
        }
        // The range alone admits a phase, so a phase that raises its stage stays disjoint
        // (the Demon Oak entrance), and one whose range reaches into the other does not.
        phase_one.storage[0].at_least = true;
        validate_registry(&[phase_zero.clone(), phase_one.clone()])?;
        phase_zero.storage[0].at_least = true;
        validate_registry(&[phase_zero.clone(), phase_one.clone()])?;
        phase_zero.storage[0].maximum = 1;
        assert!(validate_registry(&[phase_zero, phase_one]).is_err());
        Ok(())
    }

    #[test]
    fn registry_refuses_different_keys_on_the_same_selector() -> Result<(), String> {
        let original = load()?
            .into_iter()
            .find(|callback| callback.key.ends_with("triangle-tower-lever"))
            .ok_or("triangle callback")?;
        let mut alias = original.clone();
        alias.key = "oteryn:quest-callback/triangle-selector-alias".into();
        let expected = format!(
            "callback {} and {}: duplicate callback selector across registries",
            original.key, alias.key
        );
        // Isolate the duplicate selector from the separate registry size bound.
        assert_eq!(validate_registry(&[original, alias]), Err(expected));
        Ok(())
    }

    #[test]
    fn effect_wire_forms_preserve_receipt_serialization_and_reject_mixing() -> Result<(), String> {
        for wire in [
            serde_json::json!([{"position": {"x": 32968, "y": 32630, "floor": -7}, "effect": 54}]),
            serde_json::json!({"transform": null, "facing": "south", "magic": null,
                "portals": null, "item_cycle": null, "encounter": null}),
        ] {
            let effects: CallbackEffectSet =
                serde_json::from_value(wire.clone()).map_err(|e| e.to_string())?;
            assert_eq!(
                serde_json::to_value(&effects).map_err(|e| e.to_string())?,
                wire
            );
        }
        let mut mixed: CallbackEffectSet = serde_json::from_value(serde_json::json!([
            {"position": {"x": 32968, "y": 32630, "floor": -7}, "effect": 54}
        ]))
        .map_err(|e| e.to_string())?;
        mixed.facing = Some(Facing::South);
        assert!(serde_json::to_value(&mixed).is_err());
        assert!(
            serde_json::from_value::<CallbackEffectSet>(serde_json::json!({"unknown": true}))
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn qengine_shared_access_rejects_ambiguous_or_unbounded_effects_questpc4() -> Result<(), String>
    {
        let mut source: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/quests/shared-access-callbacks.json"
        ))
        .map_err(|e| e.to_string())?;
        let fixtures: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../tools/content-schema/quest-authoring/samples/qengine-access-test-fixtures.json"
        ))).map_err(|error| error.to_string())?;
        // The committed canonical row now owns Triangle. Supplement only missing
        // fixture keys, retaining the actual production callback under test.
        let fixture_callbacks = fixtures["callbacks"].as_array().ok_or("fixtures")?;
        let rows = source["callbacks"].as_array_mut().ok_or("callbacks")?;
        for fixture in fixture_callbacks {
            if !rows.iter().any(|row| row["key"] == fixture["key"]) {
                rows.push(fixture.clone());
            }
        }
        parse(&source.to_string())?;
        let callbacks = source["callbacks"].as_array().ok_or("callbacks")?;
        let index = |name: &str| {
            callbacks
                .iter()
                .position(|c| c["key"].as_str().is_some_and(|k| k.ends_with(name)))
                .ok_or(name.to_owned())
        };
        let portals = index("thais-lighthouse-portals")?;
        let encounter = index("annihilator-entry")?;
        let cycle = index("triangle-tower-lever")?;
        for case in 0..8 {
            let mut bad = source.clone();
            match case {
                0 => {
                    bad["callbacks"][portals]["effects"]["portals"]["portals"][1]["position"] = bad
                        ["callbacks"][portals]["effects"]["portals"]["portals"][0]["position"]
                        .clone()
                }
                1 => bad["callbacks"][portals]["effects"]["portals"]["lifetime_us"] = 0.into(),
                2 => {
                    bad["callbacks"][encounter]["effects"]["encounter"]["players"] =
                        serde_json::json!([])
                }
                3 => {
                    bad["callbacks"][encounter]["effects"]["encounter"]["players"][1]["to"] =
                        bad["callbacks"][encounter]["effects"]["encounter"]["players"][0]["to"]
                            .clone()
                }
                4 => {
                    bad["callbacks"][encounter]["effects"]["encounter"]["monsters"][0]["position"]
                        ["floor"] = 1.into()
                }
                5 => bad["callbacks"][cycle]["effects"]["item_cycle"]["create"] = 0.into(),
                6 => bad["callbacks"][cycle]["effects"]["facing"] = "north".into(),
                _ => bad["callbacks"][cycle]["effects"]["unknown"] = true.into(),
            }
            assert!(
                parse(&bad.to_string()).is_err(),
                "invalid effect case {case}"
            );
        }
        Ok(())
    }

    #[test]
    fn reusable_tools_require_one_unchanged_item_and_bounded_increments() -> Result<(), String> {
        let source: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/quests/world-callbacks/l6-tools.json"
        ))
        .map_err(|error| error.to_string())?;
        assert!(parse(&source.to_string()).is_ok());
        for count in [0, 2] {
            let mut bad = source.clone();
            bad["callbacks"][0]["item_on_target"]["count"] = count.into();
            assert!(parse(&bad.to_string()).is_err());
        }
        let mut bad = source.clone();
        bad["callbacks"][0]["item_on_target"]["replacement"] = "oteryn:item.tibia.i3304".into();
        assert!(parse(&bad.to_string()).is_err());
        for alternatives in [
            serde_json::json!(["oteryn:item.tibia.i3304"]),
            serde_json::json!(["oteryn:item.tibia.i9598", "oteryn:item.tibia.i9598"]),
            serde_json::json!([""]),
            serde_json::json!([
                "oteryn:item.a",
                "oteryn:item.b",
                "oteryn:item.c",
                "oteryn:item.d"
            ]),
        ] {
            let mut bad = source.clone();
            bad["callbacks"][0]["item_on_target"]["alternatives"] = alternatives;
            assert!(parse(&bad.to_string()).is_err());
        }
        for (field, value) in [
            ("preserve", serde_json::json!(true)),
            ("maximum", serde_json::json!(i64::MAX)),
            ("set", serde_json::json!(0)),
        ] {
            let mut bad = source.clone();
            bad["callbacks"][0]["storage"][1][field] = value;
            assert!(parse(&bad.to_string()).is_err(), "{field}");
        }
        Ok(())
    }

    #[test]
    fn authored_world_provenance_cannot_enter_the_pinned_source_registry() -> Result<(), String> {
        let source = include_str!("../../../../../content/quests/authored-world-callbacks.json");
        assert!(parse(source).is_err());
        parse_with_provenance(source, true)?;
        let lantern =
            include_str!("../../../../../content/quests/world-callbacks/lantern-standard.json");
        assert!(parse(lantern).is_err());
        parse_with_provenance(lantern, true)?;
        let mut value: serde_json::Value =
            serde_json::from_str(source).map_err(|e| e.to_string())?;
        value["callbacks"][0]["key"] = "oteryn:quest-callback/source-masquerade".into();
        assert!(parse_with_provenance(&value.to_string(), true).is_err());
        Ok(())
    }

    #[test]
    fn authored_world_entry_registers_from_its_document_alone() -> Result<(), String> {
        let mut document = serde_json::json!({
            "schema": 1,
            "provenance": "authored",
            "callbacks": [{
                "key": "oteryn:quest-callback/authored-entry-test/inspect",
                "quest": "oteryn:quest.authored.entry_test",
                "trigger": "step_in",
                "selector": {
                    "position": {"x": 1, "y": 1, "floor": -9},
                    "unique": null, "action": null, "appearance": null
                },
                "lever": null,
                "reversible": false,
                "passages": [],
                "teleport": null,
                "storage": [{
                    "track": "oteryn:quest-progress/entry-test/stage",
                    "minimum": 1, "maximum": 1, "set": 2
                }],
                "offerings": [],
                "return_on_failure": false,
                "success_message": "Noted.",
                "requires_world_admission": true,
                "sources": ["oteryn-authored:content/quests/authored-recipes/entry-test.json"]
            }]
        });
        let load = |document: &serde_json::Value| {
            load_callback_documents(&[("r4_entry_test.json", &document.to_string())], &[])
        };
        let key = "oteryn:quest-callback/authored-entry-test/inspect";
        let callbacks = load(&document)?;
        assert!(callbacks.iter().any(|callback| callback.key == key));
        // Only an entry names its provenance.
        for authored in [false, true] {
            assert!(parse_with_provenance(&document.to_string(), authored).is_err());
        }

        for (pointer, value) in [
            ("/provenance", serde_json::json!("donor")),
            ("/provenance", serde_json::Value::Null),
            (
                "/callbacks/0/key",
                serde_json::json!("oteryn:quest-callback/entry-test/inspect"),
            ),
            (
                "/callbacks/0/sources/0",
                serde_json::json!("oteryn:content/quests/authored-recipes/entry-test.json"),
            ),
        ] {
            let mut bad = document.clone();
            *bad.pointer_mut(pointer).ok_or(pointer)? = value;
            let error = load(&bad).err().ok_or(pointer)?;
            assert!(error.starts_with("r4_entry_test.json: "), "{error}");
        }
        document["callbacks"][0]["unknown"] = true.into();
        assert!(load(&document).is_err());
        Ok(())
    }

    #[test]
    fn lane_qengine_shared_access_rejects_ambiguous_or_unbounded_effects() -> Result<(), String> {
        let source: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/quests/shared-access-callbacks.json"
        ))
        .map_err(|e| e.to_string())?;
        parse(&source.to_string())?;
        let callbacks = source["callbacks"].as_array().ok_or("callbacks")?;
        let index = |name: &str| {
            callbacks
                .iter()
                .position(|c| c["key"].as_str().is_some_and(|k| k.ends_with(name)))
                .ok_or(name.to_owned())
        };
        let portals = index("thais-lighthouse-portals")?;
        let encounter = index("annihilator-entry")?;
        let cycle = index("triangle-tower-lever")?;
        for case in 0..8 {
            let mut bad = source.clone();
            match case {
                0 => {
                    bad["callbacks"][portals]["effects"]["portals"]["portals"][1]["position"] = bad
                        ["callbacks"][portals]["effects"]["portals"]["portals"][0]["position"]
                        .clone()
                }
                1 => bad["callbacks"][portals]["effects"]["portals"]["lifetime_us"] = 0.into(),
                2 => {
                    bad["callbacks"][encounter]["effects"]["encounter"]["players"] =
                        serde_json::json!([])
                }
                3 => {
                    bad["callbacks"][encounter]["effects"]["encounter"]["players"][1]["to"] =
                        bad["callbacks"][encounter]["effects"]["encounter"]["players"][0]["to"]
                            .clone()
                }
                4 => {
                    bad["callbacks"][encounter]["effects"]["encounter"]["monsters"][0]["position"]
                        ["floor"] = 1.into()
                }
                5 => bad["callbacks"][cycle]["effects"]["item_cycle"]["create"] = 0.into(),
                6 => bad["callbacks"][cycle]["effects"]["facing"] = "north".into(),
                _ => bad["callbacks"][cycle]["effects"]["unknown"] = true.into(),
            }
            assert!(
                parse(&bad.to_string()).is_err(),
                "invalid effect case {case}"
            );
        }
        Ok(())
    }

    #[test]
    fn passage_state_guard_requires_a_reversible_removal_lever() -> Result<(), String> {
        let callback = parse(EMBEDDED)?
            .into_iter()
            .find(|c| c.key == "oteryn:quest-callback/giant-smithhammer")
            .ok_or("giant callback")?;
        assert!(callback.passages[0].require_state);
        let row = serde_json::to_value(&callback).map_err(|e| e.to_string())?;
        for case in 0..5 {
            let mut bad = row.clone();
            match case {
                0 => bad["passages"][0]["require_state"] = 1.into(),
                1 => bad["passages"][0]["replacement"] = 390.into(),
                2 => bad["reversible"] = false.into(),
                3 => bad["lever"] = serde_json::Value::Null,
                _ => {
                    bad["trigger"] = "step_in".into();
                    bad["lever"] = serde_json::Value::Null;
                }
            }
            assert!(
                parse(&serde_json::json!({"schema": 1, "callbacks": [bad]}).to_string()).is_err()
            );
        }
        let mut legacy = row;
        legacy["passages"][0]
            .as_object_mut()
            .ok_or("passage")?
            .remove("require_state");
        let parsed = parse(&serde_json::json!({"schema": 1, "callbacks": [legacy]}).to_string())?;
        assert!(!parsed[0].passages[0].require_state);
        Ok(())
    }

    #[test]
    fn read_only_world_callback_has_no_quest_write_transition() -> Result<(), String> {
        let held: serde_json::Value = serde_json::from_str(include_str!("../../../../../tools/content-schema/quest-authoring/batch3_c/held-world/the_order_of_the_stag.json")).map_err(|e| e.to_string())?;
        let callbacks = parse(&serde_json::json!({"schema": 1, "callbacks": [held["callbacks"][1].clone(), held["callbacks"][3].clone()]}).to_string())?;
        let catalogue = extend_callbacks(
            QuestStateCatalogue::empty("content-1").ok_or("catalogue")?,
            &callbacks,
        )?;
        for callback in callbacks {
            assert!(
                catalogue.transition(&callback.key).is_none(),
                "read-only USE acquired a write transition"
            );
            assert!(catalogue.track(&callback.storage[0].track).is_some());
        }
        Ok(())
    }

    #[test]
    fn world_document_tracks_equal_the_registered_ones() -> Result<(), String> {
        let held: serde_json::Value = serde_json::from_str(include_str!("../../../../../tools/content-schema/quest-authoring/batch3_c/held-world/the_order_of_the_stag.json")).map_err(|e| e.to_string())?;
        let gate = serde_json::json!({"schema": 1, "callbacks": [held["callbacks"][1].clone()]});
        let quarry: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/quests/world-callbacks/r4_quarry_survey.json"
        ))
        .map_err(|e| e.to_string())?;
        let mut catalogue = QuestStateCatalogue::empty("content-1").ok_or("catalogue")?;
        let mut expected = BTreeSet::new();
        // The second gate finds its track registered and creates nothing.
        for (document, created) in [(&gate, true), (&gate, false), (&quarry, true)] {
            let known = catalogue.tracks.len();
            catalogue = extend_callbacks(catalogue, &parse_entry(&document.to_string())?)?;
            expected.extend(crate::r4_entries::document_tracks(document));
            assert_eq!(catalogue.tracks.len() > known, created);
            assert!(catalogue.tracks.keys().eq(&expected));
        }
        Ok(())
    }

    #[test]
    fn read_only_world_callbacks_reject_mixed_mutations() -> Result<(), String> {
        let held: serde_json::Value = serde_json::from_str(include_str!("../../../../../tools/content-schema/quest-authoring/batch3_c/held-world/the_order_of_the_stag.json")).map_err(|e| e.to_string())?;
        for case in 0..4 {
            let mut callback = held["callbacks"][1].clone();
            match case {
                0 => callback["experience"] = 1.into(),
                1 => callback["storage"][0]["preserve"] = true.into(),
                2 => callback["lever"] = serde_json::json!([2772, 2773]),
                _ => callback["teleport"] = serde_json::Value::Null,
            }
            assert!(
                parse(&serde_json::json!({"schema": 1, "callbacks": [callback]}).to_string())
                    .is_err()
            );
        }
        Ok(())
    }

    #[test]
    fn read_only_step_world_callback_has_no_quest_write_transition() -> Result<(), String> {
        let mut row: serde_json::Value = serde_json::from_str::<serde_json::Value>(EMBEDDED)
            .map_err(|e| e.to_string())?["callbacks"]
            .as_array()
            .ok_or("callbacks")?
            .iter()
            .find(|row| row["key"] == "oteryn:quest-callback/formogar-hoist-3059")
            .ok_or("hoist")?
            .clone();
        for storage in row["storage"].as_array_mut().ok_or("storage")? {
            storage.as_object_mut().ok_or("storage")?.remove("preserve");
            storage["read_only"] = true.into();
        }
        let callbacks = parse(&serde_json::json!({"schema": 1, "callbacks": [row]}).to_string())?;
        let catalogue = extend_callbacks(
            QuestStateCatalogue::empty("content-1").ok_or("catalogue")?,
            &callbacks,
        )?;
        assert!(catalogue.transition(&callbacks[0].key).is_none());
        let mut row = serde_json::to_value(&callbacks[0]).map_err(|e| e.to_string())?;
        row["remote_teleport"] = serde_json::json!({
            "position": {"x": 32156, "y": 31125, "floor": -10},
            "appearance": 2772,
            "destination": {"x": 32157, "y": 31125, "floor": -11},
        });
        parse(&serde_json::json!({"schema": 1, "callbacks": [row.clone()]}).to_string())?;
        for case in 0..5 {
            let mut bad = row.clone();
            match case {
                0 => bad["remote_teleport"]["appearance"] = 0.into(),
                1 => bad["remote_teleport"]["position"]["floor"] = 1.into(),
                2 => bad["remote_teleport"]["destination"]["floor"] = 1.into(),
                3 => bad["storage"] = serde_json::json!([]),
                _ => bad["teleport"] = serde_json::Value::Null,
            }
            assert!(
                parse(&serde_json::json!({"schema": 1, "callbacks": [bad]}).to_string()).is_err()
            );
        }
        Ok(())
    }

    #[test]
    fn dryad_garden_uses_source_unique_ids_in_both_directions() -> Result<(), String> {
        let callbacks = load()?;
        for (suffix, unique, destination) in [
            (
                "enter",
                33331,
                Position {
                    x: 33202,
                    y: 32012,
                    floor: -11,
                },
            ),
            (
                "leave",
                33332,
                Position {
                    x: 33264,
                    y: 32012,
                    floor: -7,
                },
            ),
        ] {
            let key = format!("oteryn:quest-callback/dryad-garden-{suffix}");
            let callback = callbacks.iter().find(|c| c.key == key).ok_or(key)?;
            assert_eq!(callback.trigger, Trigger::Use);
            assert_eq!(callback.selector.unique, Some(unique));
            assert_eq!(callback.teleport, Some(destination));
            assert!(!callback.has_state());
            assert!(callback.sources.iter().all(|source| {
                source.starts_with("crystal:201189f871d23597b82caf88fd611454a2ddefb8:")
            }));
        }
        Ok(())
    }

    #[test]
    fn galthen_internal_teleport_selectors_load() -> Result<(), String> {
        let callbacks = load()?;
        for (key, from, appearance, to) in [
            (
                "galthen-iksupan-internal-1",
                (34038, 31726, -10),
                33017,
                (34000, 31733, -9),
            ),
            (
                "galthen-iksupan-internal-2",
                (34000, 31732, -9),
                33017,
                (34038, 31727, -10),
            ),
        ] {
            let position = |(x, y, floor)| Position { x, y, floor };
            let callback = callbacks
                .iter()
                .find(|callback| callback.key == format!("oteryn:quest-callback/{key}"))
                .ok_or(key)?;
            assert_eq!(callback.trigger, Trigger::Use);
            assert_eq!(callback.selector.position, Some(position(from)));
            assert_eq!(callback.selector.appearance, Some(appearance));
            assert_eq!(callback.teleport, Some(position(to)));
            assert_eq!(callback.effects.teleport_effect, Some(11));
            assert!(!callback.requires_durable_commit());
        }
        Ok(())
    }

    #[test]
    fn galthen_level_gated_routes_load_without_writing_quest_progress() -> Result<(), String> {
        let callbacks = load()?;
        for (suffix, trigger, from, to, level, appearance) in [
            (
                "forest-entry",
                Trigger::StepIn,
                (32424, 32500, -10),
                (32405, 32497, -10),
                250,
                None,
            ),
            (
                "forest-return",
                Trigger::StepIn,
                (32405, 32498, -10),
                (32424, 32498, -10),
                250,
                None,
            ),
        ] {
            let position = |(x, y, floor)| Position { x, y, floor };
            let key = format!("oteryn:quest-callback/galthen-{suffix}");
            let callback = callbacks
                .iter()
                .find(|callback| callback.key == key)
                .ok_or(suffix)?;
            assert_eq!(callback.trigger, trigger);
            assert_eq!(callback.selector.position, Some(position(from)));
            assert_eq!(callback.selector.appearance, appearance);
            assert_eq!(callback.teleport, Some(position(to)));
            assert_eq!(callback.minimum_level, Some(level));
            assert!(callback.storage.is_empty());
            assert!(!callback.requires_durable_commit());
            assert_eq!(callback.return_on_failure, trigger == Trigger::StepIn);
        }
        let state = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        for suffix in ["forest-entry", "forest-return"] {
            let key = format!("oteryn:quest-callback/galthen-{suffix}");
            assert!(state.catalogue().transition(&key).is_none());
        }
        Ok(())
    }

    #[test]
    fn quest_world_callbacks_accept_only_pinned_donor_revisions() -> Result<(), String> {
        let mut source: serde_json::Value =
            serde_json::from_str(EMBEDDED).map_err(|e| e.to_string())?;
        source["callbacks"]
            .as_array_mut()
            .ok_or("callbacks")?
            .truncate(1);
        for (provenance, accepted) in [
            (
                "canary:47dfd51f45280a59a1d3e50ba7edd573d7234446:script.lua:1",
                true,
            ),
            (
                "crystal:201189f871d23597b82caf88fd611454a2ddefb8:script.lua:1",
                true,
            ),
            ("crystal:unverified:script.lua:1", false),
            (
                "canary:201189f871d23597b82caf88fd611454a2ddefb8:script.lua:1",
                false,
            ),
            (
                "crystal:47dfd51f45280a59a1d3e50ba7edd573d7234446:script.lua:1",
                false,
            ),
            (
                "crystal:201189f871d23597b82caf88fd611454a2ddefb80:script.lua:1",
                false,
            ),
            ("tibiawiki:1203780", false),
        ] {
            source["callbacks"][0]["sources"] = serde_json::json!([provenance]);
            assert_eq!(parse(&source.to_string()).is_ok(), accepted, "{provenance}");
        }
        Ok(())
    }

    #[test]
    fn quest_world_callbacks_shortcut_preserves_the_source_storage_gate() -> Result<(), String> {
        let lowered = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        let c = load()?
            .into_iter()
            .find(|c| c.key.ends_with("liquid-black-shortcut"))
            .ok_or("shortcut")?;
        let catalogue = lowered.catalogue();
        let transition = catalogue.transition(&c.key).ok_or("transition")?;
        assert_eq!(
            catalogue.evaluate(transition, &Default::default(), 0),
            Err(super::super::QuestRefusal::StageMismatch)
        );
        for value in [4, 5] {
            let changes = catalogue
                .evaluate(
                    transition,
                    &std::collections::BTreeMap::from([(c.storage[0].track.clone(), value)]),
                    0,
                )
                .map_err(|e| format!("{e:?}"))?;
            assert_eq!((changes[0].before, changes[0].after), (value, 5));
        }
        Ok(())
    }

    #[test]
    fn quest_world_callbacks_reject_ambiguous_and_unbounded_authoring() -> Result<(), String> {
        let source: serde_json::Value =
            serde_json::from_str(EMBEDDED).map_err(|e| e.to_string())?;
        let callbacks = source["callbacks"].as_array().ok_or("callbacks")?;
        let offerings = callbacks
            .iter()
            .position(|c| c["key"] == "oteryn:quest-callback/paradox-skulls")
            .ok_or("offerings callback")?;
        let item = callbacks
            .iter()
            .position(|c| c["key"] == "oteryn:quest-callback/fish-napping-key")
            .ok_or("item callback")?;
        for case in 0..10 {
            let mut bad = source.clone();
            match case {
                0 => {
                    bad["callbacks"][0]["selector"] = serde_json::json!({"position":null,"unique":null,"action":null,"appearance":null})
                }
                1 => bad["callbacks"][0]["extra"] = true.into(),
                2 => {
                    bad["callbacks"][offerings]["offerings"][1] =
                        bad["callbacks"][offerings]["offerings"][0].clone()
                }
                3 => bad["callbacks"][offerings]["offerings"][0]["count"] = 101.into(),
                4 => bad["callbacks"][item]["item_on_target"]["target_replacement"] = 0.into(),
                5 => bad["callbacks"][0]["sources"] = serde_json::json!(["crystal:unverified"]),
                6 => bad["callbacks"][item]["item_on_target"]["replacement"] = "bad".into(),
                7 => {
                    bad["callbacks"][item]["item_on_target"]["replacement"] =
                        "oteryn:item.tibia.i3114".into();
                    bad["callbacks"][item]["item_on_target"]["count"] = 2.into();
                }
                8 => bad["callbacks"][item]["storage"] = serde_json::json!([]),
                _ => bad["callbacks"][0]["failure_message"] = "x".repeat(257).into(),
            }
            assert!(parse(&bad.to_string()).is_err(), "case {case}");
        }
        let mut bounded = source.clone();
        bounded["callbacks"] = serde_json::json!([]);
        for index in 0..MAX_CALLBACKS {
            let mut callback = source["callbacks"][0].clone();
            callback["key"] = format!("oteryn:quest-callback/bounded-{index}").into();
            bounded["callbacks"]
                .as_array_mut()
                .ok_or("callbacks")?
                .push(callback);
        }
        assert!(parse(&bounded.to_string()).is_ok());
        let mut extra = source["callbacks"][0].clone();
        extra["key"] = "oteryn:quest-callback/overflow".into();
        bounded["callbacks"]
            .as_array_mut()
            .ok_or("callbacks")?
            .push(extra);
        assert!(parse(&bounded.to_string()).is_err());
        for field in ["passages", "storage", "offerings"] {
            let mut bounded = source.clone();
            let entries = (0..MAX_EFFECTS).map(|index| match field {
                "passages" => serde_json::json!({"position":{"x":index,"y":1,"floor":-1},"appearance":1791}),
                "storage" => serde_json::json!({"track":format!("oteryn:quest-progress/bounded-{index}"),"minimum":-1,"maximum":1,"set":1}),
                _ => serde_json::json!({"position":{"x":index,"y":1,"floor":-1},"item":"oteryn:item.tibia.i3114","count":100}),
            }).collect::<Vec<_>>();
            bounded["callbacks"][offerings][field] = serde_json::json!(entries);
            assert!(parse(&bounded.to_string()).is_ok(), "{field} at its bound");
            let mut extra = bounded["callbacks"][offerings][field][0].clone();
            if field == "storage" {
                extra["track"] = "oteryn:quest-progress/overflow".into();
            } else {
                extra["position"]["x"] = 100.into();
            }
            bounded["callbacks"][offerings][field]
                .as_array_mut()
                .ok_or("entries")?
                .push(extra);
            assert!(
                parse(&bounded.to_string()).is_err(),
                "{field} past its bound"
            );
        }
        let mut bounded = source;
        bounded["callbacks"][0]["failure_message"] = "x".repeat(256).into();
        assert!(parse(&bounded.to_string()).is_ok());
        Ok(())
    }

    #[test]
    fn dream_courts_nexus_gateways_need_all_three_cleansed() -> Result<(), String> {
        let callbacks = load()?;
        let lowered = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        for (name, from, to) in [
            ("entry", (33618, 32546, -13), (32723, 32270, -8)),
            ("return", (32720, 32270, -8), (33618, 32544, -13)),
        ] {
            let key = format!("oteryn:quest-callback/dream-courts/nexus-gateway-{name}");
            let gate = callbacks
                .iter()
                .find(|callback| callback.key == key)
                .ok_or("nexus gateway")?;
            let source = gate.selector.native.as_ref().ok_or("native source")?;
            let position = |(x, y, floor)| Position { x, y, floor };
            assert_eq!(source.position, position(from));
            assert_eq!(gate.teleport, Some(position(to)));
            assert!(gate.is_read_only() && gate.return_on_failure);
            let [storage] = gate.storage.as_slice() else {
                return Err("one questline guard".into());
            };
            assert_eq!(storage.minimum, 2);
            assert_eq!(
                lowered
                    .catalogue()
                    .track(&storage.track)
                    .ok_or("questline track")?
                    .quest,
                gate.quest
            );
        }
        Ok(())
    }

    #[test]
    fn quest_world_callbacks_three_bounded_action_classes_are_source_witnessed()
    -> Result<(), String> {
        let callbacks = load()?;
        let lowered = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        #[derive(Deserialize)]
        struct Witness {
            quest: String,
            tracks: BTreeMap<String, Option<String>>,
        }
        let witnesses: BTreeMap<String, Witness> = serde_json::from_str(include_str!(
            "../../tests/fixtures/authored_item_tracks.json"
        ))
        .map_err(|e| e.to_string())?;
        let mut witnessed = BTreeSet::new();
        for callback in callbacks.iter().filter(|c| {
            c.item_on_target.is_some()
                || c.key.ends_with("outlaw-camp-door")
                || c.key.ends_with("travelling-trader-delivery")
        }) {
            for storage in &callback.storage {
                if callback.key.starts_with("oteryn:quest-callback/authored-") {
                    // Older flat callback keys use a dash before the action.
                    let (group, _) = callback.key.rsplit_once('/').ok_or("callback group")?;
                    let group = if group == "oteryn:quest-callback" {
                        callback
                            .key
                            .rsplit_once('-')
                            .map_or(group, |(prefix, _)| prefix)
                    } else {
                        group
                    };
                    let expected_source = if let Some(witness) = witnesses.get(group) {
                        assert_eq!(callback.quest, witness.quest);
                        let source = witness.tracks.get(&storage.track).ok_or_else(|| {
                            format!("{}: unexpected track {}", callback.key, storage.track)
                        })?;
                        witnessed.insert((group, storage.track.as_str()));
                        source.as_deref()
                    } else {
                        let namespace = if callback.key
                            == "oteryn:quest-callback/authored-wrath-city-feed-prisoners"
                        {
                            assert_eq!(callback.quest, "oteryn:quest.wrath_of_the_emperor_quest");
                            "oteryn:quest-progress/wrath-city/"
                        } else if callback
                            .key
                            .starts_with("oteryn:quest-callback/authored-q115-face-")
                            || callback
                                .key
                                .starts_with("oteryn:quest-callback/authored-q115-spring-water")
                        {
                            assert_eq!(callback.quest, "oteryn:quest.roshamuul_quest");
                            "oteryn:quest-progress/roshamuul/dream-warden/"
                        } else {
                            "oteryn:quest-progress/chosen/"
                        };
                        assert!(storage.track.starts_with(namespace));
                        None
                    };
                    assert!(
                        callback
                            .sources
                            .iter()
                            .any(|s| s.starts_with("oteryn-authored:"))
                    );
                    assert_eq!(
                        lowered.source_track(&storage.track),
                        expected_source,
                        "donor source for {}",
                        storage.track
                    );
                } else {
                    assert!(
                        lowered.source_track(&storage.track).is_some(),
                        "{}",
                        storage.track
                    );
                }
                assert_eq!(
                    lowered
                        .catalogue()
                        .track(&storage.track)
                        .ok_or("track")?
                        .quest,
                    callback.quest
                );
            }
        }
        assert_eq!(
            witnessed.len(),
            witnesses.values().map(|w| w.tracks.len()).sum::<usize>()
        );
        let outlaw = callbacks
            .iter()
            .find(|callback| callback.key.ends_with("outlaw-camp-door"))
            .ok_or("outlaw door")?;
        assert_eq!(
            (outlaw.selector.action, outlaw.lever),
            (Some(1108), Some([1642, 1643]))
        );
        assert_eq!(
            (outlaw.storage[0].minimum, outlaw.storage[0].maximum),
            (3, 3)
        );

        let key = callbacks
            .iter()
            .find(|callback| callback.key.ends_with("fish-napping-key"))
            .ok_or("fish key")?;
        let item = key.item_on_target.as_ref().ok_or("item target")?;
        assert_eq!((&*item.item, item.count), ("oteryn:item.tibia.i7934", 1));
        assert_eq!(key.selector.action, Some(51394));

        let door = callbacks
            .iter()
            .find(|callback| callback.key.ends_with("travelling-trader-delivery"))
            .ok_or("trader delivery")?;
        assert_eq!(
            (
                door.storage[0].minimum,
                door.storage[0].maximum,
                door.storage[0].set
            ),
            (3, 3, 4)
        );
        assert_eq!(door.selector.unique, Some(3020));
        Ok(())
    }

    /// PAR-W15: lever/step callbacks against Crystal `201189f8`
    /// (`quests/behemoth/action-lever.lua`, `others/actions_hellgate_lever.lua`,
    /// `liquid_black/movements_shortcut.lua`). Oteryn floors are stored as `-z`.
    #[test]
    fn w15_crystal_world_callback_parity() -> Result<(), String> {
        let callbacks = load()?;
        let find = |suffix: &str| {
            callbacks
                .iter()
                .find(|c| c.key.ends_with(suffix))
                .ok_or(suffix.to_string())
        };
        let row = |x: u16, y: u16, floor: i8, n: u16| -> Vec<Position> {
            (0..n).map(|i| Position { x: x + i, y, floor }).collect()
        };
        // Behemoth: uid 30009, one-way lever 2772 -> 2773, removes wall 1791 at
        // 33295..=33299, 31677, 15. MATCH.
        let behemoth = find("behemoth")?;
        assert_eq!(behemoth.trigger, Trigger::Use);
        assert_eq!(behemoth.selector.unique, Some(30009));
        assert_eq!(
            (behemoth.lever, behemoth.reversible),
            (Some([2772, 2773]), false)
        );
        assert_eq!(
            behemoth
                .passages
                .iter()
                .map(|p| p.position)
                .collect::<Vec<_>>(),
            row(33295, 31677, -15, 5)
        );
        assert!(
            behemoth
                .passages
                .iter()
                .all(|p| p.appearance == 1791 && p.replacement.is_none())
        );
        // Hellgate bridge: aid 50027, reversible lever, water 622 <-> bridge 5770 at
        // 32627..=32629, 31699, 10. MATCH. DIFF: Crystal also moves a creature standing on
        // the bridge to 32630, 31699, 10; the Oteryn record has no creature push.
        let hellgate = find("hellgate-bridge")?;
        assert_eq!(hellgate.selector.action, Some(50027));
        assert_eq!(
            (hellgate.lever, hellgate.reversible),
            (Some([2772, 2773]), true)
        );
        assert_eq!(
            hellgate
                .passages
                .iter()
                .map(|p| p.position)
                .collect::<Vec<_>>(),
            row(32627, 31699, -10, 3)
        );
        assert!(
            hellgate
                .passages
                .iter()
                .all(|p| p.appearance == 622 && p.replacement == Some(5770))
        );
        assert_eq!(hellgate.teleport, None);
        // Liquid Black shortcut: aid 57746 step-in, Visitor >= 4 sets 5 and teleports to
        // 33478, 31314, 7, otherwise pushes back. MATCH (the track's maximum is 5).
        let shortcut = find("liquid-black-shortcut")?;
        assert_eq!(shortcut.trigger, Trigger::StepIn);
        assert_eq!(shortcut.selector.action, Some(57746));
        assert_eq!(
            shortcut.teleport,
            Some(Position {
                x: 33478,
                y: 31314,
                floor: -7
            })
        );
        assert_eq!(
            (
                shortcut.storage[0].minimum,
                shortcut.storage[0].set,
                shortcut.return_on_failure
            ),
            (4, 5, true)
        );
        // uid 30015 is the third switch of the Queen of the Banshees (Crystal `lever.lua`),
        // and nothing else uses it.
        let third_switch: Vec<_> = callbacks
            .iter()
            .filter(|c| c.selector.unique == Some(30015))
            .map(|c| c.key.as_str())
            .collect();
        assert_eq!(
            third_switch,
            ["oteryn:quest-callback/banshees-third-switch-30015"]
        );
        Ok(())
    }
    #[test]
    fn qengine_l1_world_outfit_sources_are_narrowly_admitted() -> Result<(), String> {
        let source = include_str!("../../../../../content/quests/shared-outfit-callbacks.json");
        assert_eq!(parse(source)?.len(), 2);
        for edit in 0..3 {
            let mut value: serde_json::Value =
                serde_json::from_str(source).map_err(|e| e.to_string())?;
            // Isolate the outfit-only Crystal citation. The second, general
            // 201189f citation independently admits a message-only callback.
            let sources = value["callbacks"][0]["sources"]
                .as_array_mut()
                .ok_or("sources")?;
            assert_eq!(sources.len(), 2);
            assert!(
                sources[1]
                    .as_str()
                    .is_some_and(|source| source.starts_with("crystal:201189f"))
            );
            sources.truncate(1);
            assert_eq!(parse(&value.to_string())?.len(), 2);
            match edit {
                0 => value["callbacks"][0]["effects"]["outfit_reward"] = serde_json::Value::Null,
                1 => value["callbacks"][0]["effects"]["outfit_reward"]["addons"] = 4.into(),
                _ => {
                    for state in value["callbacks"][0]["storage"]
                        .as_array_mut()
                        .ok_or("storage")?
                    {
                        state["set"] = state["minimum"].clone();
                    }
                }
            }
            assert!(
                parse(&value.to_string()).is_err(),
                "invalid wardrobe edit {edit}"
            );
        }
        Ok(())
    }
    #[test]
    fn lane_qengine_l1_world_outfit_sources_are_narrowly_admitted() -> Result<(), String> {
        let source = include_str!("../../../../../content/quests/shared-outfit-callbacks.json");
        assert_eq!(parse(source)?.len(), 2);
        for edit in 0..3 {
            let mut value: serde_json::Value =
                serde_json::from_str(source).map_err(|e| e.to_string())?;
            // Isolate the outfit-only Crystal citation. The second, general
            // 201189f citation independently admits a message-only callback.
            let sources = value["callbacks"][0]["sources"]
                .as_array_mut()
                .ok_or("sources")?;
            assert_eq!(sources.len(), 2);
            assert!(
                sources[1]
                    .as_str()
                    .is_some_and(|source| source.starts_with("crystal:201189f"))
            );
            sources.truncate(1);
            assert_eq!(parse(&value.to_string())?.len(), 2);
            match edit {
                0 => value["callbacks"][0]["effects"]["outfit_reward"] = serde_json::Value::Null,
                1 => value["callbacks"][0]["effects"]["outfit_reward"]["addons"] = 4.into(),
                _ => {
                    for state in value["callbacks"][0]["storage"]
                        .as_array_mut()
                        .ok_or("storage")?
                    {
                        state["set"] = state["minimum"].clone();
                    }
                }
            }
            assert!(
                parse(&value.to_string()).is_err(),
                "invalid wardrobe edit {edit}"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod reusable_tool_tests {
    use super::*;

    #[test]
    fn reusable_tools_require_one_item_and_forbid_inventory_replacement() -> Result<(), String> {
        let source = include_str!("../../../../../content/quests/authored-world-callbacks.json");
        let valid: serde_json::Value = serde_json::from_str(source).map_err(|e| e.to_string())?;
        let callbacks = parse_with_provenance(source, true)?;
        let index = callbacks
            .iter()
            .position(|callback| callback.key == "oteryn:quest-callback/authored-life-ring-pick")
            .ok_or("pick")?;
        assert!(
            callbacks[index]
                .item_on_target
                .as_ref()
                .ok_or("tool")?
                .reusable
        );
        for case in 0..3 {
            let mut invalid = valid.clone();
            let tool = &mut invalid["callbacks"][index]["item_on_target"];
            match case {
                0 => tool["count"] = 0.into(),
                1 => tool["count"] = 2.into(),
                _ => tool["replacement"] = "oteryn:item.tibia.i3031".into(),
            }
            assert!(
                parse_with_provenance(&invalid.to_string(), true).is_err(),
                "invalid reusable tool case {case}"
            );
        }
        // The absent default remains absent in old callback receipt hashes.
        let mut legacy = valid;
        legacy["callbacks"][index]["item_on_target"]["reusable"] = false.into();
        let parsed = parse_with_provenance(&legacy.to_string(), true)?;
        let encoded = serde_json::to_value(parsed[index].item_on_target.as_ref().ok_or("tool")?)
            .map_err(|e| e.to_string())?;
        assert!(encoded.get("reusable").is_none());
        Ok(())
    }
}

#[cfg(test)]
mod disguise_tests {
    use super::*;
    #[test]
    fn quest_disguise_requires_an_exact_earning_transition_and_bounded_native_identity()
    -> Result<(), String> {
        let mut callback = load()?
            .into_iter()
            .find(|c| c.key == "oteryn:quest-callback/authored-venore-machine-9")
            .ok_or("fixture callback")?;
        // Maintenance now records each machine independently. Exercise the
        // disguise validator with an earning transition into the test range.
        callback.storage[0].set = 10;
        let rule = Disguise {
            track: callback.storage[0].track.clone(),
            minimum: 10,
            maximum: 12,
            creature: "oteryn:creature.percht".into(),
        };
        assert!(rule.valid_for(&callback));
        let legacy = serde_json::to_vec(&callback).map_err(|e| e.to_string())?;
        callback.disguise = None;
        assert_eq!(
            serde_json::to_vec(&callback).map_err(|e| e.to_string())?,
            legacy
        );
        for mut bad in [rule.clone(), rule.clone(), rule.clone(), rule.clone()]
            .into_iter()
            .enumerate()
        {
            match bad.0 {
                0 => bad.1.minimum = 0,
                1 => bad.1.maximum = 9,
                2 => bad.1.maximum = 65536,
                _ => bad.1.creature = "client:creature/percht".into(),
            }
            assert!(!bad.1.valid_for(&callback));
        }
        callback.storage[0].preserve = true;
        assert!(!rule.valid_for(&callback));
        let mut tracks = std::collections::BTreeMap::new();
        for value in [9, 10, 12, 13] {
            tracks.insert(rule.track.clone(), value);
            assert_eq!(rule.active(&tracks), (10..=12).contains(&value));
        }
        Ok(())
    }
}

#[cfg(test)]
mod worldchg_grimvale_tests {
    #![allow(
        clippy::expect_used,
        reason = "canonical native source fixtures must exist"
    )]
    use super::*;

    #[test]
    fn worldchg_mage_native_entry_and_escape_are_stateless() {
        let callbacks = load().expect("canonical callbacks");
        let entry = callbacks
            .iter()
            .find(|c| c.key == "oteryn:quest-callback/mages-tower-entry")
            .expect("native Mage entry callback");
        let exit = callbacks
            .iter()
            .find(|c| c.key == "oteryn:quest-callback/mages-tower-exit")
            .expect("native Mage escape callback");
        assert_eq!(
            entry.selector.position,
            Some(Position {
                x: 33143,
                y: 31527,
                floor: -2
            })
        );
        assert_eq!(entry.selector.appearance, Some(10840));
        assert_eq!(
            entry.selector.unique, None,
            "startup UID is not retained B3 metadata"
        );
        assert_eq!(
            entry.teleport,
            Some(Position {
                x: 32942,
                y: 31594,
                floor: -8
            })
        );
        assert_eq!(
            world_change_requirement(&entry.key),
            Some(("the_mage_s_tower", None))
        );
        assert_eq!(
            exit.selector.position,
            Some(Position {
                x: 32942,
                y: 31592,
                floor: -8
            })
        );
        assert_eq!(exit.selector.appearance, Some(10842));
        assert_eq!(
            exit.teleport,
            Some(Position {
                x: 33143,
                y: 31528,
                floor: -2
            })
        );
        assert_eq!(
            world_change_requirement(&exit.key),
            None,
            "escape always remains available"
        );
        assert!(entry.storage.is_empty() && exit.storage.is_empty());
    }

    #[test]
    fn worldchg_grimvale_source_entry_is_exact_and_leaves_travel_stateless() -> Result<(), String> {
        let callbacks = load()?;
        let entry = callbacks
            .iter()
            .find(|callback| callback.key == "oteryn:quest-callback/grimvale-full-moon-entry")
            .ok_or("Grimvale's source encounter entry has no native callback")?;
        assert_eq!(entry.trigger, Trigger::StepIn);
        assert_eq!(
            entry.selector.position,
            Some(Position {
                x: 33430,
                y: 31537,
                floor: -11
            })
        );
        assert_eq!(entry.selector.appearance, Some(22761));
        assert_eq!(
            entry.selector.action, None,
            "literal source position binds bootstrap markers absent from B3"
        );
        assert_eq!(
            entry.teleport,
            Some(Position {
                x: 33419,
                y: 31539,
                floor: -10
            })
        );
        assert!(
            entry.storage.is_empty(),
            "the moon gate must not fabricate personal quest progress"
        );
        assert_eq!(
            world_change_requirement(&entry.key),
            Some(("grimvale", None))
        );
        assert!(entry.offerings.is_empty());
        assert!(entry.return_on_failure);
        let ordinary = callbacks
            .iter()
            .filter(|callback| {
                callback.key.starts_with("oteryn:quest-callback/grimvale-")
                    && callback.key != entry.key
            })
            .collect::<Vec<_>>();
        assert_eq!(ordinary.len(), 9);
        assert!(
            ordinary
                .iter()
                .all(|callback| !callback.has_personal_state()
                    && world_change_requirement(&callback.key).is_none())
        );
        Ok(())
    }
}

#[cfg(test)]
mod srv7_mount_reward_tests {
    #[test]
    fn srv7_world_mount_reward_requires_once_only_progress() -> Result<(), String> {
        let mut value: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/quests/shared-outfit-callbacks.json"
        ))
        .map_err(|e| e.to_string())?;
        let callback = &mut value["callbacks"][0];
        callback["effects"]
            .as_object_mut()
            .ok_or("effects")?
            .remove("outfit_reward");
        callback["requires_world_admission"] = true.into();
        callback["effects"]["mount_reward"] =
            serde_json::json!({"mount":"oteryn:content.mount.reliable_ram"});
        callback["sources"] = serde_json::json!([
            "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/targuna/actions_reliable_ram.lua:20-50"
        ]);
        super::parse(&value.to_string())?;
        for storage in value["callbacks"][0]["storage"]
            .as_array_mut()
            .ok_or("storage")?
        {
            storage["set"] = storage["minimum"].clone();
        }
        assert!(
            super::parse(&value.to_string()).is_err(),
            "repeatable mount grants must fail closed"
        );
        Ok(())
    }
}

#[cfg(test)]
mod qn1_lifecycle_tests {
    #[test]
    fn uneasy_alliance_crystal_has_fenced_ten_second_reset() -> Result<(), String> {
        let callbacks = super::load()?;
        let callback = callbacks
            .iter()
            .find(|c| c.key.ends_with("uneasy-alliance-crystal"))
            .ok_or("missing native crystal callback")?;
        assert_eq!(callback.selector.action, Some(40030));
        assert_eq!(callback.effects.transform, Some(10187));
        let value = serde_json::to_value(&callback.effects).map_err(|e| e.to_string())?;
        assert_eq!(value["reset_after_ms"], 10000);
        assert_eq!(callback.storage[0].minimum, 3);
        assert_eq!(callback.storage[0].maximum, 3);
        assert_eq!(callback.storage[0].set, 4);
        let lowered =
            crate::quest::loader::load_embedded_quest_state("qn1").map_err(|e| format!("{e:?}"))?;
        let catalogue = lowered.catalogue();
        super::parse(&serde_json::json!({"schema": 1, "callbacks": [callback]}).to_string())?;
        let transition = catalogue.transition(&callback.key).ok_or("transition")?;
        let track = callback.storage[0].track.clone();
        let stored = std::collections::BTreeMap::from([(track.clone(), 3)]);
        let changes = catalogue
            .evaluate(transition, &stored, 0)
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!((changes[0].before, changes[0].after), (3, 4));
        for wrong_stage in [0, 2, 4, 5] {
            assert!(
                catalogue
                    .evaluate(
                        transition,
                        &std::collections::BTreeMap::from([(track.clone(), wrong_stage)]),
                        0
                    )
                    .is_err()
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod qn1_cells_tests {
    #[test]
    fn children_levers_bind_both_completion_branches() -> Result<(), String> {
        let callbacks = super::load()?;
        let levers: Vec<_> = callbacks
            .iter()
            .filter(|c| c.key.contains("qn1-children-lever-"))
            .collect();
        assert_eq!(levers.len(), 10);
        for callback in levers {
            assert!(
                callback.selector.native.is_none(),
                "Children lever inherited another quest's alias"
            );
            super::parse(&serde_json::json!({"schema":1,"callbacks":[callback]}).to_string())?;
            assert_eq!(callback.lever, Some([9125, 9126]));
            assert_eq!(callback.effects.reset_after_ms, Some(5000));
            assert_eq!(callback.storage[0].minimum, 14);
            assert_eq!(callback.storage[0].maximum, 14);
        }
        Ok(())
    }
}

#[cfg(test)]
mod srv7_mount_reward_replay_tests {}

#[cfg(test)]
mod srvenc_live_requirements_tests {
    use super::*;

    #[test]
    fn m03_chosen_entry_refuses_loosened_guards_and_unqualified_sources() -> Result<(), String> {
        let callback = load()?
            .into_iter()
            .find(|callback| callback.key == "oteryn:quest-callback/m03/pits-of-inferno-entry")
            .ok_or("registered PoI")?;
        let original = serde_json::to_value(callback).map_err(|error| error.to_string())?;
        for case in 0..5 {
            let mut value = original.clone();
            match case {
                0 => value["minimum_level"] = 79.into(),
                1 => value["character_requirements"]["premium"] = false.into(),
                2 => value["character_requirements"] = serde_json::Value::Null,
                3 => value["sources"] = serde_json::json!(["https://example.com/unqualified"]),
                _ => value["selector"]["native"]["ordinal"] = 1.into(),
            }
            assert!(
                parse(&serde_json::json!({"schema":1,"callbacks":[value]}).to_string()).is_err(),
                "M03 accepted altered profile {case}"
            );
        }
        Ok(())
    }

    #[test]
    fn m03_live_premium_requirement_is_native_bound() -> Result<(), String> {
        let callback = load()?
            .into_iter()
            .find(|callback| callback.requires_world_admission && !callback.storage.is_empty())
            .ok_or("world fixture")?;
        let mut value = serde_json::to_value(callback).map_err(|error| error.to_string())?;
        value["character_requirements"] = serde_json::json!({"premium":true});
        let packet = |value: &serde_json::Value| {
            serde_json::json!({"schema":1,"callbacks":[value]}).to_string()
        };
        let admitted = parse(&packet(&value))?;
        assert!(gated_binding(&admitted[0])?.is_some());
        value["character_requirements"]["premium"] = false.into();
        assert!(parse(&packet(&value)).is_err());
        Ok(())
    }

    #[test]
    fn m03_character_requirements_are_registered_and_bound() -> Result<(), String> {
        let callback = load()?
            .into_iter()
            .find(|callback| callback.requires_world_admission && !callback.storage.is_empty())
            .ok_or("world fixture")?;
        let baseline = gated_binding(&callback);
        let mut value = serde_json::to_value(callback).map_err(|error| error.to_string())?;
        value["character_requirements"] = serde_json::json!({"promoted":true,"blessings":["oteryn:blessing.the_spiritual_shielding"]});
        let packet = |value: &serde_json::Value| {
            serde_json::json!({"schema":1,"callbacks":[value]}).to_string()
        };
        let admitted = parse(&packet(&value))?;
        assert_ne!(gated_binding(&admitted[0]), baseline);
        value["requires_world_admission"] = false.into();
        assert!(parse(&packet(&value)).is_err());
        value["requires_world_admission"] = true.into();
        for invalid in [
            serde_json::json!({}),
            serde_json::json!({"blessings":["invalid"]}),
            serde_json::json!({"blessings":["oteryn:blessing.a","oteryn:blessing.a"]}),
        ] {
            value["character_requirements"] = invalid;
            assert!(parse(&packet(&value)).is_err());
        }
        Ok(())
    }
}

#[cfg(test)]
mod daily_tests {
    use super::*;

    #[test]
    fn bigfoot_daily_tools_bind_the_selected_item_and_active_attempt() -> Result<(), String> {
        let loaded = crate::quest::loader::load_embedded_quest_state("ctdaily")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = load_for(loaded.catalogue())?;
        for target in 15809..=15815 {
            let key = format!("oteryn:quest-callback/bigfoot-daily/matchmaker-{target}");
            let callback = callbacks
                .iter()
                .find(|callback| callback.key == key)
                .ok_or(key)?;
            let tool = callback.item_on_target.as_ref().ok_or("matchmaker tool")?;
            assert_eq!(callback.selector.appearance, Some(target));
            assert_eq!(tool.item, "oteryn:item.tibia.i15801");
            assert!(tool.selected_instance);
            assert!(!tool.reusable);
            assert!(callback.storage.iter().any(|entry| {
                entry.track.ends_with("/matchmaker_id_needed")
                    && entry.minimum == i64::from(target)
                    && entry.maximum == i64::from(target)
            }));
            assert!(callback.storage.iter().any(
                |entry| entry.track.ends_with("/mission_matchmaker")
                    && entry.minimum == 1
                    && entry.maximum == 1
            ));
            assert!(callback.storage.iter().any(
                |entry| entry.track.ends_with("/matchmaker_status")
                    && entry.minimum == 0
                    && entry.maximum == 0
                    && entry.set == 1
            ));
        }
        let repairs: Vec<_> = callbacks
            .iter()
            .filter(|callback| {
                callback
                    .key
                    .starts_with("oteryn:quest-callback/bigfoot-daily/crystal-keeper-")
            })
            .collect();
        assert_eq!(repairs.len(), 34);
        let captured = include_str!(
            "../../../../../tools/content-schema/quest-authoring/batch3_status/bigfoot_burden.json"
        );
        let (_, range) = captured
            .split_once("reset po random")
            .ok_or("repair source")?;
        let (range, _) = range.split_once("s;").ok_or("repair delay")?;
        let (minimum, maximum) = range.split_once("..").ok_or("repair range")?;
        let source_delay = [
            minimum.parse::<u16>().map_err(|error| error.to_string())?,
            maximum.parse::<u16>().map_err(|error| error.to_string())?,
        ];
        for repair in repairs {
            let tool = repair.item_on_target.as_ref().ok_or("repair tool")?;
            assert_eq!(tool.item, "oteryn:item.tibia.i15703");
            assert!(tool.selected_instance && tool.reusable);
            assert!(matches!(repair.selector.appearance, Some(15712 | 15796)));
            assert_eq!(repair.effects.transform, Some(15800));
            assert_eq!(
                repair.effects.magic.as_ref().map(|magic| magic.effect),
                Some(38)
            );
            assert_eq!(repair.effects.reset_after_ms, None);
            assert_eq!(repair.effects.random_reset_seconds, Some(source_delay));
            assert!(repair.storage.iter().any(|entry| {
                entry.track.ends_with("/repaired_crystal_count")
                    && entry.minimum == 0
                    && entry.maximum == 4
                    && entry.increment
                    && entry.set == 1
            }));
        }
        Ok(())
    }
}

#[cfg(test)]
mod spike_daily_tests {
    use super::*;

    #[test]
    fn spike_tools_require_their_map_target_and_distinct_attempt_state() -> Result<(), String> {
        let loaded = crate::quest::loader::load_embedded_quest_state("ctdaily")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = load_for(loaded.catalogue())?;
        for (task, appearance, targets, steps) in [
            ("upper-pacifier", 19208, 18, 2),
            ("middle-mushroom", 19215, 10, 2),
            ("middle-charge", 19217, 6, 5),
        ] {
            let selected: Vec<_> = callbacks
                .iter()
                .filter(|callback| {
                    callback
                        .key
                        .starts_with(&format!("oteryn:quest-callback/spike-daily/{task}-"))
                })
                .collect();
            assert_eq!(selected.len(), targets * steps, "{task}");
            let positions: BTreeSet<_> = selected
                .iter()
                .filter_map(|callback| callback.selector.position)
                .collect();
            assert_eq!(positions.len(), targets, "{task}");
            for callback in selected {
                let tool = callback
                    .item_on_target
                    .as_ref()
                    .ok_or("selected quest tool")?;
                assert!(tool.selected_instance);
                assert_eq!(callback.selector.appearance, Some(appearance));
                let transition = primary_transition(callback)?;
                assert!(loaded.catalogue().transition(&transition.key).is_some());
                let last_charge =
                    callback.key.ends_with("-3") || callback.key.ends_with("-3-saved");
                let report = match task {
                    "upper-pacifier" if callback.key.ends_with("-final") => {
                        Some("Report the task to Gnomilly.")
                    }
                    "middle-mushroom" if callback.key.ends_with("-final") => {
                        Some("Report the task to Gnombold.")
                    }
                    "middle-charge" if last_charge => Some(
                        "You have charged your body with geomantic energy and can report about it.",
                    ),
                    _ => None,
                };
                assert_eq!(
                    callback.success_message.as_deref(),
                    report,
                    "{}",
                    callback.key
                );
                if task == "middle-mushroom" {
                    assert!(callback.storage.iter().any(|entry| {
                        entry.track.contains("/middle_mushroom/")
                            && entry.minimum == 0
                            && entry.maximum == 0
                            && entry.set == 1
                    }));
                } else {
                    assert_eq!(callback.effects.reset_after_ms, Some(120_000));
                    assert!(callback.effects.transform.is_some());
                }
                if task == "middle-charge" && tool.item == "oteryn:item.tibia.i19207" {
                    let guard = &callback.storage[0];
                    assert_eq!((guard.minimum, guard.maximum, guard.set), (0, 2, 1));
                }
                if task == "middle-charge" && last_charge {
                    // A charge that is spent leaves no magnet behind.
                    assert!(!tool.reusable && tool.replacement.is_none());
                    assert!(callback.effects.magic.is_none());
                    assert!(callback.effects.random_relocation.is_none());
                } else if task == "middle-charge" {
                    assert!(callback.effects.random_relocation.is_some());
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod depths_survey_tests {
    use super::*;

    #[test]
    fn dangerous_depths_surveys_register_tools_sites_and_per_attempt_mints() -> Result<(), String> {
        let loaded = crate::quest::loader::load_embedded_quest_state("ctdaily")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        let callbacks = load_for(catalogue)?;
        for (task, tool, site_count) in [
            ("measurements", "oteryn:item.tibia.i27307", 5),
            ("charting", "oteryn:item.tibia.i27308", 6),
        ] {
            let stem = format!("oteryn:quest-callback/dangerous-depths-daily/{task}-");
            let cache = callbacks
                .iter()
                .find(|callback| callback.key == format!("{stem}tool"))
                .ok_or("survey tool cache")?;
            assert_eq!(
                cache
                    .item_reward()
                    .as_ref()
                    .map(|reward| reward.item.as_str()),
                Some(tool)
            );
            assert!(cache.effects.item_reward_per_use);
            let empty = callbacks
                .iter()
                .find(|callback| callback.key == format!("{stem}tool-empty"))
                .ok_or("empty survey tool cache")?;
            assert_eq!(cache.selector, empty.selector);
            assert!(empty.is_read_only());
            assert_eq!(empty.storage[0].minimum, 2);
            assert_eq!(empty.storage[0].maximum, 2);
            assert_eq!(
                empty.success_message.as_deref(),
                Some(if task == "charting" {
                    "You can not use this item again."
                } else {
                    "It is empty."
                })
            );
            let sites: Vec<_> = callbacks
                .iter()
                .filter(|callback| {
                    callback.key.starts_with(&stem) && callback.item_on_target.is_some()
                })
                .collect();
            assert_eq!(sites.len(), site_count);
            let mut positions = BTreeSet::new();
            let mut unique_flags = BTreeSet::new();
            for site in sites {
                assert!(positions.insert(site.selector.position.ok_or("survey position")?));
                let [minimum, maximum] =
                    site.effects.direct_use_area.ok_or("direct survey area")?;
                let magic = site.effects.magic.as_ref().ok_or("survey success effect")?;
                assert!(
                    magic.position.is_none(),
                    "{} must publish at the surveyor's tile, including {minimum:?}",
                    site.key
                );
                assert!(site.admits_direct_use(minimum));
                assert!(site.admits_direct_use(maximum));
                assert!(!site.admits_direct_use(Position {
                    floor: minimum.floor + 1,
                    ..minimum
                }));
                assert!(!site.admits_direct_use(Position {
                    x: maximum.x + 1,
                    ..maximum
                }));
                assert!(
                    site.item_on_target
                        .as_ref()
                        .is_some_and(|item| item.item == tool
                            && item.selected_instance
                            && item.reusable)
                );
                let site_flag = site
                    .storage
                    .iter()
                    .find(|state| state.minimum == 0 && state.maximum == 0 && state.set == 1)
                    .ok_or("survey flag")?;
                assert!(unique_flags.insert(&site_flag.track));
                let transition = primary_transition(site)?;
                assert!(catalogue.transition(&transition.key).is_some());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod great_dragon_hunt_tests {
    #[test]
    fn explorer_use_lowers_the_donor_start_and_dragon_leather() -> Result<(), String> {
        let callback = super::load()?
            .into_iter()
            .find(|callback| callback.key == "oteryn:quest-callback/great-dragon-hunt-explorer")
            .ok_or("explorer USE callback")?;
        assert_eq!(callback.trigger, super::Trigger::Use);
        assert_eq!(callback.selector.action, Some(50806));
        assert_eq!(callback.selector.appearance, Some(21412));
        let reward = callback
            .item_reward()
            .as_ref()
            .ok_or("dragon leather reward")?;
        assert_eq!(
            (reward.item.as_str(), reward.count),
            ("oteryn:item.tibia.i5882", 1)
        );
        let loaded = super::super::loader::load_embedded_quest_state("dragon-hunt")
            .map_err(|error| format!("{error:?}"))?;
        let transition = loaded
            .catalogue()
            .transition(&callback.key)
            .ok_or("explorer transition")?;
        assert_eq!(transition.effects.len(), 3);
        assert!(callback.storage.iter().any(|state| {
            state.track.ends_with("/warrior_skeleton")
                && state.minimum == 0
                && state.maximum == 0
                && state.set == 1
        }));
        assert!(
            callback
                .storage
                .iter()
                .any(|state| { state.track.ends_with("/dragon_counter") && state.set == 0 })
        );
        assert!(
            callback
                .storage
                .iter()
                .any(|state| { state.track.ends_with("/quest_line") && state.set == 1 })
        );
        Ok(())
    }
}

#[cfg(test)]
mod ape_city_map_tests {
    use super::*;

    #[test]
    fn ape_city_callbacks_are_admitted_by_the_world_loader() -> Result<(), String> {
        let callbacks = load()?;
        let ape: Vec<_> = callbacks
            .iter()
            .filter(|callback| callback.quest == "oteryn:quest.the_ape_city_quest")
            .collect();
        let decipher = ape
            .iter()
            .find(|callback| callback.selector.action == Some(12124))
            .ok_or("parchment step")?;
        assert_eq!(decipher.trigger, Trigger::StepIn);
        assert_eq!(decipher.storage[0].minimum, 7);
        assert_eq!(decipher.storage[1].set, 1);
        assert_eq!(
            ape.iter()
                .filter(|callback| {
                    callback.selector.action == Some(12129)
                        && callback.lever == Some([2772, 2773])
                        && callback.effects.reset_after_ms == Some(600_000)
                })
                .count(),
            6
        );
        for unique in [1040, 1041, 9257] {
            assert!(
                ape.iter()
                    .any(|callback| callback.selector.unique == Some(unique))
            );
        }
        let casks: Vec<_> = ape
            .iter()
            .filter(|callback| {
                callback
                    .key
                    .starts_with("oteryn:quest-callback/ape-city-cask-")
            })
            .collect();
        assert_eq!(casks.len(), 7);
        for cask in casks {
            let tool = cask.item_on_target.as_ref().ok_or("cask tool")?;
            assert_eq!(tool.item, "oteryn:item.tibia.i3304");
            assert!(tool.reusable && tool.selected_instance);
            assert_eq!(cask.storage.len(), 1);
            assert_eq!(cask.storage[0].maximum, 2);
            assert_eq!(cask.storage[0].add, Some(1));
            assert_eq!(cask.storage[0].set, 3);
            assert_eq!(cask.effects.transform, Some(3134));
            assert_eq!(cask.effects.reset_after_ms, Some(180_000));
        }
        let destroy = ape
            .iter()
            .find(|callback| callback.key.ends_with("/ape-city-destroy-monument"))
            .ok_or("monument callback")?;
        let tool = destroy.item_on_target.as_ref().ok_or("monument tool")?;
        assert_eq!(tool.item, "oteryn:item.tibia.i4835");
        assert!(tool.selected_instance);
        assert!(!tool.reusable);
        assert_eq!(destroy.storage[0].minimum, 17);
        assert_eq!(destroy.storage[1].set, 1);
        assert_eq!(destroy.effects.transform, Some(4851));
        Ok(())
    }

    #[test]
    fn beginning_cellar_and_tool_chests_are_admitted_by_the_world_loader() -> Result<(), String> {
        let callbacks = load()?;
        let cellar = callbacks
            .iter()
            .find(|callback| callback.key.ends_with("/beginning-santiago-cellar"))
            .ok_or("beginning cellar")?;
        assert_eq!(cellar.trigger, Trigger::StepIn);
        assert_eq!(cellar.storage[0].minimum, 5);
        assert!(
            (cellar.storage[0].minimum..=cellar.storage[0].maximum).contains(&6),
            "the active cockroach task must allow returning to the cellar"
        );
        assert_eq!(cellar.storage[0].set, 6);
        assert!(cellar.return_on_failure);
        assert_eq!(cellar.teleport.ok_or("cellar destination")?.floor, -7);

        for (unique, item) in [
            (50080, "oteryn:item.tibia.i2853"),
            (50093, "oteryn:item.tibia.i3457"),
            (50094, "oteryn:item.tibia.i3003"),
        ] {
            let chest = callbacks
                .iter()
                .find(|callback| callback.selector.unique == Some(unique))
                .ok_or("beginning chest")?;
            assert_eq!(chest.quest, "oteryn:quest.the_beginning_quest");
            assert_eq!(chest.trigger, Trigger::Use);
            let reward = chest.item_reward.as_ref().ok_or("beginning chest reward")?;
            assert_eq!(reward.item, item);
            assert_eq!(reward.count, 1);
            if unique == 50080 {
                assert_eq!(reward.contents.len(), 1);
                assert_eq!(reward.contents[0].item, "oteryn:item.tibia.i3562");
            } else {
                assert!(reward.contents.is_empty());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn ape_city_amphoras_and_dread_lord_benefits_are_admitted() -> Result<(), String> {
    use std::collections::BTreeMap;

    let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    let callbacks = load_for(catalogue)?;
    let by_uid = |uid| {
        callbacks
            .iter()
            .find(|callback| {
                callback.selector.unique == Some(uid) && callback.selector.native.is_some()
            })
            .ok_or_else(|| format!("native callback UID {uid}"))
    };

    let gate = by_uid(9258)?;
    assert_eq!(gate.trigger, Trigger::StepIn);
    assert!(gate.return_on_failure);
    assert_eq!(gate.world_requirements.len(), 4);
    for uid in 40092..=40095 {
        let strike = by_uid(uid)?;
        assert_eq!(strike.trigger, Trigger::Use);
        assert!(strike.item_on_target.as_ref().is_some_and(|tool| {
            tool.item == "oteryn:item.tibia.i4835" && tool.selected_instance && tool.reusable
        }));
        assert_eq!(strike.effects.reset_after_ms, Some(300_000));
        assert!(gate.world_requirements.iter().any(|requirement| {
            Some(requirement.position) == strike.selector.position
                && Some(requirement.appearance) == strike.effects.transform
        }));
        let transition = catalogue
            .transition(&strike.key)
            .ok_or("amphora transition")?;
        for (stage, eligible) in [(16, false), (17, true), (18, true)] {
            let tracks = BTreeMap::from([(strike.storage[0].track.clone(), stage)]);
            assert_eq!(catalogue.evaluate(transition, &tracks, 0).is_ok(), eligible);
        }
    }

    // Crystal movement_tower.lua:2-7: Bone Brothers use three cells, Hyaenas three more.
    for (uid, rank) in [
        (3048, 1),
        (3049, 1),
        (3050, 1),
        (3051, 2),
        (3052, 2),
        (3053, 2),
    ] {
        let portal = by_uid(uid)?;
        let transition = catalogue
            .transition(&portal.key)
            .ok_or("tower transition")?;
        for (stage, eligible) in [(rank - 1, false), (rank, true), (4, true)] {
            let tracks = BTreeMap::from([(portal.storage[0].track.clone(), stage)]);
            assert_eq!(
                catalogue.evaluate(transition, &tracks, 0).is_ok(),
                eligible,
                "UID {uid} at rank {stage}"
            );
            let knight = portal.storage[0]
                .track
                .replace("brotherhood_", "nightmare_");
            let tracks = BTreeMap::from([(knight, stage)]);
            assert_eq!(
                catalogue.evaluate(transition, &tracks, 0).is_ok(),
                eligible,
                "UID {uid} at Nightmare rank {stage}"
            );
        }
    }

    for uid in [3045, 3046, 3047, 3054, 3055, 3056] {
        let benefit = by_uid(uid)?;
        let transition = catalogue
            .transition(&benefit.key)
            .ok_or("Dread Lord transition")?;
        let rank = benefit.storage[0].track.clone();
        let nightmare = rank.replace("brotherhood_", "nightmare_");
        for (brotherhood, nightmare_rank, eligible) in [
            (3, 0, false),
            (0, 3, false),
            (4, 0, true),
            (0, 4, uid > 3047),
        ] {
            let tracks = BTreeMap::from([
                (rank.clone(), brotherhood),
                (nightmare.clone(), nightmare_rank),
            ]);
            assert_eq!(
                catalogue.evaluate(transition, &tracks, 0).is_ok(),
                eligible,
                "UID {uid}"
            );
        }
        if uid <= 3047 {
            assert_eq!(benefit.trigger, Trigger::Use);
            assert_eq!(benefit.offerings.len(), 1);
            assert!(benefit.item_reward().is_none());
            let scene = benefit
                .effects
                .scene
                .as_ref()
                .ok_or("Crystal offering output")?;
            let [created] = scene.open.as_slice() else {
                return Err("expected one offering output".into());
            };
            assert_eq!(created.position, benefit.offerings[0].position);
            assert!(scene.portable_output);
            assert_eq!(
                created.create,
                Some(match uid {
                    3045 => 768,
                    3046 => 770,
                    _ => 769,
                })
            );
            assert_eq!(benefit.effects.reset_after_ms, Some(4000));
        } else {
            assert_eq!(benefit.trigger, Trigger::StepIn);
            assert!(benefit.teleport.is_some() && benefit.return_on_failure);
            assert!(benefit.item_on_target.as_ref().is_some_and(|crystal| {
                crystal.on_step && !crystal.reusable && crystal.item == "oteryn:item.tibia.i5021"
            }));
        }
    }
    Ok(())
}

#[cfg(test)]
mod secret_library_tests {
    use super::*;

    #[test]
    fn secret_library_production_callbacks_and_room_deaths_load() -> Result<(), String> {
        let callbacks = load()?;
        let deaths = super::super::source_deaths::rules()?;
        for name in ["ghulosh", "gorzindel", "lokathmor", "mazzinor", "oberon"] {
            let key = format!("oteryn:quest-callback/secret-library/{name}");
            let row = callbacks.iter().find(|row| row.key == key).ok_or(key)?;
            let encounter = row.effects.encounter.as_ref().ok_or("Library room")?;
            assert_eq!(encounter.phase, Some(EncounterPhase::SecretLibrary));
            assert!(
                deaths
                    .iter()
                    .any(|rule| rule.matches_creature(&encounter.monsters[0].creature))
            );
        }
        let finale = callbacks
            .iter()
            .find(|row| row.key == "oteryn:quest-callback/secret-library/finale")
            .ok_or("Library finale")?;
        let finale = finale.effects.encounter.as_ref().ok_or("finale room")?;
        assert_eq!(finale.players.len(), 10);
        assert!(finale.monsters.is_empty());
        let loaded = super::super::loader::load_embedded_quest_state("q115-test")
            .map_err(|e| format!("{e:?}"))?;
        assert!(
            loaded
                .catalogue()
                .transition("oteryn:quest-transition/secret-library/finale")
                .is_some()
        );
        assert!(
            loaded
                .catalogue()
                .transition("oteryn:quest-reward/secret-library/cerebrir-report")
                .is_some()
        );
        let entry = callbacks
            .iter()
            .find(|row| row.key == "oteryn:quest-callback/secret-library/scythe-entry")
            .ok_or("Library entry")?;
        let tool = entry.item_on_target.as_ref().ok_or("entry tool")?;
        assert!(tool.reusable && tool.selected_instance && tool.alternatives.is_empty());
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn troll_sabotage_registers_six_native_steps() -> Result<(), String> {
    let callbacks = load()?;
    let steps = callbacks
        .iter()
        .filter(|callback| callback.quest == "oteryn:quest.troll_sabotage_quest")
        .collect::<Vec<_>>();
    assert_eq!(steps.len(), 6);
    assert!(steps.iter().all(|callback| {
        callback.trigger == Trigger::StepIn && callback.selector.native.is_some()
    }));
    Ok(())
}

#[cfg(test)]
#[test]
fn troll_sabotage_step_requirements_and_jump_clock() -> Result<(), String> {
    let callbacks = load()?;
    let jump = callbacks
        .iter()
        .find(|c| c.key.ends_with("troll-sabotage/jump-north"))
        .ok_or("north jump")?;
    let guard = jump.step_requirements.as_ref().ok_or("step guard")?;
    let source = jump
        .selector
        .native
        .as_ref()
        .ok_or("native selector")?
        .position;
    assert!(guard.matches_previous(guard.previous_positions.first().copied()));
    assert!(!guard.matches_previous(Some(source)));
    assert!(!guard.matches_previous(None));
    let equipped = guard.equipped.as_ref().ok_or("equipped boots")?;
    let boots = equipped.items.first().ok_or("boots definition")?;
    assert!(equipped.matches(StepEquipmentSlot::Feet, boots));
    assert!(!equipped.matches(StepEquipmentSlot::Head, boots));
    assert!(!equipped.matches(StepEquipmentSlot::Feet, "oteryn:item.tibia.i5460"));

    let state = super::loader::load_embedded_quest_state("troll-sabotage-rule")
        .map_err(|error| format!("{error:?}"))?;
    let jump = state
        .catalogue()
        .transition(&jump.key)
        .ok_or("jump transition")?;
    let run_up = state
        .catalogue()
        .transition("oteryn:quest-callback/troll-sabotage/jump-run-up")
        .ok_or("run-up transition")?;
    let [stamp] = run_up.effects.as_slice() else {
        return Err("run-up stamp".into());
    };
    let [check] = jump.effects.as_slice() else {
        return Err("jump clock check".into());
    };
    assert_eq!(stamp.track, check.track);
    assert!(matches!(
        stamp.effect,
        QuestEffectKind::SetNowWithBinding { .. }
    ));
    assert_eq!(check.effect, QuestEffectKind::Add(0));
    assert!(!check.from.holds(0, 100));
    assert!(!check.from.holds(101, 100));
    assert!(check.from.holds(100, 100));
    assert!(check.from.holds(100, 101));
    assert!(!check.from.holds(100, 102));
    Ok(())
}

#[cfg(test)]
#[test]
fn troll_sabotage_step_requirements_reject_malformed_content() -> Result<(), String> {
    let rows = load()?;
    let jump = rows
        .iter()
        .find(|c| c.key.ends_with("troll-sabotage/jump-south"))
        .ok_or("south jump")?;
    let mut row = serde_json::to_value(jump).map_err(|error| error.to_string())?;
    let parse_row = |row| parse(&serde_json::json!({"schema": 1, "callbacks": [row]}).to_string());
    assert!(parse_row(row.clone()).is_ok());
    row["step_requirements"]["equipped"]["items"] = serde_json::json!([]);
    assert!(parse_row(row).is_err());

    let mut use_callback = jump.clone();
    use_callback.trigger = Trigger::Use;
    assert!(
        parse_row(serde_json::to_value(use_callback).map_err(|error| error.to_string())?).is_err()
    );
    Ok(())
}

#[cfg(test)]
#[test]
fn q115_pits_routes_keep_distinct_throne_writes_and_read_only_gates() -> Result<(), String> {
    let loaded = crate::quest::loader::load_embedded_quest_state("q115")
        .map_err(|error| format!("{error:?}"))?;
    let callbacks = load_for(loaded.catalogue())?;
    let by_name = |name: &str| {
        callbacks
            .iter()
            .find(|row| row.key == format!("oteryn:quest-callback/q115/pits-{name}"))
            .ok_or_else(|| name.to_owned())
    };
    for throne in [
        "infernatil",
        "tafariel",
        "verminor",
        "apocalypse",
        "bazir",
        "ashfalor",
        "pumin",
    ] {
        let absorbed = by_name(&format!("throne-{throne}"))?;
        let gate = by_name(&format!("check-{throne}"))?;
        assert!(gate.is_read_only());
        assert_eq!(gate.storage[0].track, absorbed.storage[0].track);
        assert_eq!(gate.storage[0].minimum, absorbed.storage[0].set);
    }
    let trap = by_name("second-trap")?;
    let mut invalid = trap.clone();
    invalid
        .effects
        .timed_obstruction
        .as_mut()
        .ok_or("obstruction")?
        .position = trap.teleport.ok_or("landing")?;
    assert!(!effects::valid(&invalid));
    invalid = trap.clone();
    invalid.trigger = Trigger::Use;
    assert!(!effects::valid(&invalid));
    Ok(())
}

#[cfg(test)]
#[test]
fn roshamuul_journey_registers_physical_participants_and_world_gates() -> Result<(), String> {
    let lowered = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = lowered.catalogue();
    let registry = load_for(catalogue)?;
    for track in [
        "bone",
        "chalk",
        "chalk-cave",
        "complete",
        "deliveries",
        "gravel",
        "plateau-mark",
        "resonance",
        "traverse",
        "wall",
    ] {
        let progress = catalogue
            .track(&format!("oteryn:quest-progress/roshamuul/{track}"))
            .ok_or_else(|| format!("missing Roshamuul track {track}"))?;
        assert_eq!(progress.initial, 0);
    }
    let roshamuul = |name| {
        registry
            .iter()
            .find(|c| c.key == format!("oteryn:quest-callback/roshamuul-{name}"))
            .ok_or_else(|| format!("missing Roshamuul callback {name}"))
    };
    let gravel = roshamuul("gather-gravel-1")?;
    let bucket = gravel.item_on_target.as_ref().ok_or("bucket")?;
    assert!(bucket.selected_instance);
    assert_eq!(bucket.source_fluid_subtype, Some(0));
    let mortar = roshamuul("handover-mortar")?;
    assert_eq!(
        cooperative_contribution(&mortar.key),
        Some(("roshamuul", 0))
    );
    assert_eq!(
        mortar
            .item_on_target
            .as_ref()
            .and_then(|input| input.replacement.as_deref()),
        Some("oteryn:item.tibia.i2873")
    );
    let upper = roshamuul("upper-passage")?;
    assert_eq!(
        world_change_requirement(&upper.key),
        Some(("roshamuul", Some(3)))
    );
    assert!(primary_transition(upper)?.completes);
    Ok(())
}

#[cfg(test)]
mod dream_warden_tests {
    #[test]
    fn q115_world_witnesses_bind_to_the_shared_quest_owner() -> Result<(), String> {
        let rows = super::load()?;
        let ours = rows
            .iter()
            .filter(|row| row.key.starts_with("oteryn:quest-callback/authored-q115-"))
            .collect::<Vec<_>>();
        assert_eq!(ours.len(), 12);
        assert!(
            ours.iter()
                .all(|row| row.quest == "oteryn:quest.roshamuul_quest")
        );
        assert_eq!(
            ours.iter()
                .filter(|row| row.key.contains("/authored-q115-trace-")
                    && row
                        .item_reward()
                        .as_ref()
                        .is_some_and(|reward| reward.item == "oteryn:item.tibia.i20047"))
                .count(),
            3
        );
        assert_eq!(
            ours.iter()
                .filter(|row| row.key.contains("/authored-q115-face-")
                    && row
                        .item_on_target
                        .as_ref()
                        .is_some_and(|rule| !rule.reusable))
                .count(),
            3
        );
        Ok(())
    }
}

#[cfg(test)]
mod inquisition_ward_tests {
    use super::*;

    #[test]
    fn inquisition_ward_content_loads_with_fenced_progress_and_reward() -> Result<(), String> {
        let catalogue = crate::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let prior = crate::quest::published_quest_pins::hash(
            b"072963573a04f538f1746de44e9e5f812079490e7dfbaab32ada96ab9a5717d8",
        );
        assert!(
            crate::quest::npc_rules::legacy_defaults(
                catalogue.catalogue(),
                "oteryn:quest.the_inquisition_quest",
                &prior,
            )
            .is_some()
        );
        let active = load_for(catalogue.catalogue())?;
        let ward = active
            .iter()
            .find(|callback| callback.selector.unique == Some(2168))
            .ok_or("brothers' exit")?;
        let gate = ward.effects.combat_gate.as_ref().ok_or("combat gate")?;
        assert_eq!(
            gate.members
                .iter()
                .map(|member| member.creature.as_str())
                .collect::<Vec<_>>(),
            ["oteryn:creature.latrivan", "oteryn:creature.golgordan"]
        );
        assert_eq!(gate.window_ms, 600_000);
        assert_eq!(combat_gates().len(), 6);
        let transition = catalogue
            .catalogue()
            .transition(&ward.key)
            .ok_or("ward transition")?;
        assert_eq!(transition.effects[0].track, ward.storage[0].track);
        assert!(ward.storage[0].at_least);
        let rewards = active
            .iter()
            .filter(|c| {
                c.key
                    .starts_with("oteryn:quest-callback/inquisition-reward-")
            })
            .collect::<Vec<_>>();
        assert_eq!(rewards.len(), 10);
        assert!(
            rewards
                .iter()
                .all(|c| c.completes && c.storage[0] == rewards[0].storage[0])
        );
        Ok(())
    }
}
