use super::*;

#[test]
fn custom_passive_choices_use_confirmed_action_bar_status_interfaces()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::{ObjectTarget, SettingsState};
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    let (link, mut commands, outbox) = play_channel();
    let play = view()?;
    let action = link
        .custom_hotkey_choices()
        .into_iter()
        .find(|(label, _)| label == "Passive: Harmony")
        .map(|(_, action)| action)
        .ok_or("Harmony choice is missing")?;
    let fixture = crate::play::screenshot::TestDir::new()?;
    let path = fixture.join("cgopt-passive-interface.json");
    let mut settings = SettingsState::new(Some(path.clone()));
    let mut preferences = settings.preferences.clone();
    preferences.assign_custom_hotkey("SUPER+F9", action)?;
    preferences.save_hotkey_profile("Passive tracking")?;
    settings.apply(preferences);
    settings = SettingsState::new(Some(path.clone()));
    let event = NormalizedInputEvent::Key {
        code: KeyCode::new(66)?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::one(Modifier::Super),
        repeat: false,
    };
    assert!(settings.input_in_context(&[event], false).0.is_empty());
    let actions = settings.take_custom_actions();
    assert_eq!(actions.len(), 1);
    assert!(link.custom_hotkey_action(&play, &actions[0]));
    assert!(link.custom_hotkey_status().contains("Unknown"));
    outbox.vitals(Some(oteryn_session::ActorVitals {
        health: 100,
        max_health: 100,
        harmony: 3,
        ..Default::default()
    }));
    assert_eq!(link.custom_hotkey_status(), "Harmony 3/5");
    assert!(link.assign_bar_action(
        35,
        crate::play::BarAction::Passive {
            ability: crate::play::PassiveAbility::Harmony
        }
    ));
    assert!(link.spell_slot_labels()[35].contains(&link.custom_hotkey_status()));
    outbox.vitals(Some(oteryn_session::ActorVitals {
        health: 100,
        max_health: 100,
        harmony: 5,
        ..Default::default()
    }));
    assert_eq!(link.custom_hotkey_status(), "Harmony 5/5");
    let gone = CustomAction::Object {
        definition: 900,
        sub_type: 0,
        target: ObjectTarget::Use,
    };
    assert!(!link.custom_hotkey_action(&play, &gone));
    assert!(
        link.custom_hotkey_status().contains("no longer visible"),
        "a refused key press says why although a passive is tracked: {}",
        link.custom_hotkey_status()
    );
    assert!(commands.try_recv().is_err());
    outbox.logged_out();
    assert!(link.custom_hotkey_status().is_empty());
    let _ = link.poll();
    assert!(!link.custom_hotkey_action(&play, &actions[0]));
    let (fresh, _, _) = play_channel();
    assert!(fresh.custom_hotkey_status().is_empty());
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn named_custom_profiles_restore_owner_bar_keys_and_mixed_assignments()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::{BarAction, PassiveAbility, SettingsState};
    let fixture = crate::play::screenshot::TestDir::new()?;
    let path = fixture.join("cgopt-owner-profiles.json");
    let (link, _, _) = play_channel();
    let mut settings = SettingsState::new(Some(path.clone()));
    settings.sync_bar_actions(&link);
    assert!(link.assign_bar_action(
        35,
        BarAction::Text {
            text: "First profile".into(),
            send_automatically: true
        }
    ));
    assert!(link.bind_action_key(35, "SUPER+F9"));
    settings.sync_bar_actions(&link);
    let mut first = settings.preferences.clone();
    first.save_hotkey_profile("First")?;
    settings.apply(first);
    assert!(link.assign_bar_action(
        35,
        BarAction::Passive {
            ability: PassiveAbility::Harmony
        }
    ));
    assert!(link.bind_action_key(35, "SUPER+F10"));
    settings.sync_bar_actions(&link);
    let mut second = settings.preferences.clone();
    second.save_hotkey_profile("Second")?;
    settings.apply(second);
    settings = SettingsState::new(Some(path.clone()));
    let mut first = settings.preferences.clone();
    first.load_hotkey_profile("First")?;
    assert_eq!(
        first.action_keys.0.get(&35).map(String::as_str),
        Some("SUPER+F9")
    );
    assert!(
        matches!(first.bar_actions.0.get(&35), Some(BarAction::Text { text, .. }) if text == "First profile")
    );
    // A pending older live edit cannot overwrite the explicitly loaded snapshot.
    assert!(link.assign_bar_action(
        35,
        BarAction::Text {
            text: "Pending old edit".into(),
            send_automatically: true
        }
    ));
    settings.apply(first);
    settings.sync_bar_actions(&link);
    assert!(link.spell_slot_labels()[35].contains("First profile"));
    assert!(!link.spell_slot_labels()[35].contains("Pending old edit"));
    assert!(link.assign_bar_action(
        35,
        BarAction::Text {
            text: "Queued after selection".into(),
            send_automatically: true
        }
    ));
    settings.load_custom_hotkey_profile("First")?;
    settings.sync_bar_actions(&link);
    assert!(link.spell_slot_labels()[35].contains("First profile"));
    assert!(!link.spell_slot_labels()[35].contains("Queued after selection"));
    let mut second = settings.preferences.clone();
    second.load_hotkey_profile("Second")?;
    assert_eq!(
        second.action_keys.0.get(&35).map(String::as_str),
        Some("SUPER+F10")
    );
    assert!(matches!(
        second.bar_actions.0.get(&35),
        Some(BarAction::Passive {
            ability: PassiveAbility::Harmony
        })
    ));
    settings.apply(second);
    settings.sync_bar_actions(&link);
    assert!(link.spell_slot_labels()[35].contains("Harmony"));
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn custom_object_picker_uses_open_container_handles_and_current_combat_generation()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::{CustomAction, ObjectTarget};
    use oteryn_client_runtime::world_interaction::{Action, Target};
    use oteryn_session::{
        ActorPosition, EntityDetail, EntityKind, EntityRef, StepDirection, WorldSpatialEntity,
    };
    let (link, mut commands, outbox) = play_channel();
    let play = view()?;
    outbox.targeting_initialize(true);
    outbox.container_initialize(Some(oteryn_session::container_tree::ContainerViews {
        views: vec![oteryn_session::container_tree::ContainerView {
            view_id: 0,
            container_handle: 1u64.try_into()?,
            parent_handle: None,
            capacity: 20,
            browse: None,
            entries: vec![oteryn_session::ItemEntry {
                appearance_id: 0,
                handle: 2u64.try_into()?,
                item_definition_ref: 900u32.try_into()?,
                count: 1u32.try_into()?,
                sub_type: 7,
            }],
        }],
    }));
    assert!(
        !link
            .custom_hotkey_choices()
            .iter()
            .any(|(_, action)| matches!(
                action,
                CustomAction::Object {
                    definition: 900,
                    ..
                }
            ))
    );
    outbox.inventory_initialize(
        Some(oteryn_session::CharacterInventory {
            main_backpack: Some(oteryn_session::ItemEntry {
                appearance_id: 0,
                handle: 1u64.try_into()?,
                item_definition_ref: 100u32.try_into()?,
                count: 1u32.try_into()?,
                sub_type: 0,
            }),
            entries: vec![],
            equipment: vec![],
        }),
        false,
    );
    let action = link
        .custom_hotkey_choices()
        .into_iter()
        .find_map(|(_, action)| {
            matches!(
                action,
                CustomAction::Object {
                    definition: 900,
                    sub_type: 7,
                    ..
                }
            )
            .then_some(action)
        })
        .ok_or("open-container item missing")?;
    assert!(link.custom_hotkey_action(&play, &action));
    assert!(
        matches!(commands.try_recv()?, crate::combat_input::PlayCommand::WorldContext(command) if command.target == Target::Item(2u64.try_into()?) && command.action == Action::Use)
    );
    crate::play::mailbox::lock(&link.mailbox)
        .world_context
        .pending = false;
    let target = WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: EntityKind::Creature,
        entity: EntityRef {
            identity: [2; 16],
            generation: 7,
        },
        position: ActorPosition {
            x: 100,
            y: 200,
            floor: 0,
        },
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    };
    let combat = oteryn_session::ActorCombatState {
        target: Some(target.entity),
        modes: oteryn_session::FightModes::DEFAULT,
        in_fight: false,
    };
    outbox.battle_publish(Some(combat), Some(0), &[target]);
    let action = CustomAction::Object {
        definition: 900,
        sub_type: 7,
        target: ObjectTarget::CurrentTarget,
    };
    assert!(link.custom_hotkey_action(&play, &action));
    assert!(
        matches!(commands.try_recv()?, crate::combat_input::PlayCommand::WorldContext(command) if command.target == Target::Creature(target.entity) && command.action == Action::UseOn(2u64.try_into()?))
    );
    crate::play::mailbox::lock(&link.mailbox)
        .world_context
        .pending = false;
    let mut replacement = target;
    replacement.entity.generation = 8;
    outbox.battle_publish(Some(combat), Some(0), &[replacement]);
    assert!(!link.custom_hotkey_action(&play, &action));
    assert!(commands.try_recv().is_err());
    outbox.container_end();
    assert!(!link.custom_hotkey_action(
        &play,
        &CustomAction::Object {
            definition: 900,
            sub_type: 7,
            target: ObjectTarget::Use
        }
    ));
    Ok(())
}

#[test]
fn current_target_object_hotkey_without_target_arms_cursor()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::{CustomAction, ObjectTarget};
    let (link, mut commands, outbox) = play_channel();
    let play = view()?;
    outbox.targeting_initialize(true);
    outbox.inventory_initialize(
        Some(oteryn_session::CharacterInventory {
            main_backpack: None,
            entries: vec![oteryn_session::ItemEntry {
                handle: 77u64.try_into()?,
                item_definition_ref: 900u32.try_into()?,
                appearance_id: 0,
                count: 1u32.try_into()?,
                sub_type: 7,
            }],
            equipment: vec![],
        }),
        false,
    );
    let action = CustomAction::Object {
        definition: 900,
        sub_type: 7,
        target: ObjectTarget::CurrentTarget,
    };
    assert!(link.custom_hotkey_action(&play, &action));
    assert_eq!(
        crate::play::mailbox::lock(&link.mailbox)
            .world_context
            .targeting,
        Some(77u64.try_into()?)
    );
    assert!(commands.try_recv().is_err());
    outbox.inventory_end();
    assert!(!link.custom_hotkey_action(&play, &action));
    let (link, _commands, outbox) = play_channel();
    outbox.inventory_initialize(Some(Default::default()), false);
    outbox.targeting_initialize(true);
    let closed = CustomAction::Object {
        definition: 900,
        sub_type: 0,
        target: ObjectTarget::Cursor,
    };
    assert!(link.custom_hotkey_action(&play, &closed));
    assert_eq!(
        crate::play::mailbox::lock(&link.mailbox)
            .world_context
            .targeting_action(),
        Some(oteryn_client_runtime::world_interaction::Action::UseDefinitionOn(900u32.try_into()?))
    );
    Ok(())
}

#[test]
fn closed_rune_requires_a_handle_before_arming_or_dispatching()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::{CustomAction, ObjectTarget};
    use oteryn_session::spell_catalog::{SpellCatalogEntry, encode_catalog};
    let (link, mut commands, outbox) = play_channel();
    let play = view()?;
    outbox.targeting_initialize(true);
    outbox.inventory_initialize(Some(Default::default()), false);
    let rune = SpellCatalogEntry {
        cast_index: 71,
        name: "Test rune".into(),
        words: String::new(),
        level: 1,
        mana: 1,
        mana_percent: false,
        soul: 0,
        learned: true,
        available: true,
        cooldown_groups: vec![],
        rune_item: Some(3153),
        needs_direction: None,
        target_or_direction: None,
    };
    let catalog = encode_catalog(&[rune]).map_err(|e| format!("{e:?}"))?;
    outbox.spell_catalog_initialize(true, Some(catalog))?;
    shortcut_targets(&link);
    for target in [
        ObjectTarget::SelfActor,
        ObjectTarget::Cursor,
        ObjectTarget::CurrentTarget,
        ObjectTarget::CursorPosition,
    ] {
        let action = CustomAction::Object {
            definition: 18925,
            sub_type: 0,
            target,
        };
        assert!(!link.custom_hotkey_action(&play, &action));
        assert!(
            crate::play::mailbox::lock(&link.mailbox)
                .world_context
                .targeting_action()
                .is_none()
        );
        assert!(commands.try_recv().is_err());
    }
    use oteryn_client_runtime::world_interaction::{Selection, Target};
    let position = oteryn_session::ActorPosition {
        x: 100,
        y: 201,
        floor: 7,
    };
    crate::play::mailbox::lock(&link.mailbox).bar_actions.cursor = Some((
        Target::Position(position),
        Selection {
            position,
            binding: None,
        },
    ));
    let action = CustomAction::Object {
        definition: 901,
        sub_type: 0,
        target: ObjectTarget::CursorPosition,
    };
    assert!(link.custom_hotkey_action(&play, &action));
    // The item is used at once; the next click is an ordinary one.
    assert!(!play.use_with_click(oteryn_renderer::TileCoord::new(101, 200), &link));
    assert!(
        matches!(commands.try_recv()?, crate::combat_input::PlayCommand::WorldContext(command) if matches!(command.action, oteryn_client_runtime::world_interaction::Action::UseDefinitionOn(reference) if reference.get() == 901))
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}

fn shortcut_targets(link: &crate::play::PlayLink) {
    use oteryn_client_runtime::world_interaction::{Selection, Target};
    use oteryn_session::{ActorPosition, EntityDetail, EntityKind, EntityRef, WorldSpatialEntity};
    let own = WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: EntityKind::Player,
        entity: EntityRef {
            identity: [1; 16],
            generation: 1,
        },
        position: ActorPosition {
            x: 100,
            y: 200,
            floor: 0,
        },
        detail: EntityDetail::Actor {
            direction: oteryn_session::StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    };
    let enemy = WorldSpatialEntity {
        kind: EntityKind::Creature,
        entity: EntityRef {
            identity: [2; 16],
            generation: 1,
        },
        position: ActorPosition {
            x: 101,
            ..own.position
        },
        ..own
    };
    let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
    mailbox.bar_actions.own_actor = Some(own);
    mailbox.battle.rows.push(enemy);
    mailbox.battle.combat = Some(oteryn_session::ActorCombatState {
        target: Some(enemy.entity),
        modes: oteryn_session::FightModes::DEFAULT,
        in_fight: true,
    });
    mailbox.bar_actions.cursor = Some((
        Target::Position(enemy.position),
        Selection {
            position: enemy.position,
            binding: None,
        },
    ));
}

#[test]
fn a_map_click_after_a_targeted_shortcut_is_an_ordinary_click()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::{BarAction, CustomAction, ItemUseMode, ObjectTarget};
    use oteryn_client_runtime::world_interaction::Action;
    let definition: std::num::NonZeroU32 = 900u32.try_into()?;
    for (mode, target) in [
        (ItemUseMode::SelfActor, ObjectTarget::SelfActor),
        (ItemUseMode::Target, ObjectTarget::CurrentTarget),
        (ItemUseMode::CursorPosition, ObjectTarget::CursorPosition),
    ] {
        for custom in [false, true] {
            let (link, mut commands, outbox) = play_channel();
            let mut play = view()?;
            outbox.targeting_initialize(true);
            outbox.inventory_initialize(Some(Default::default()), false);
            shortcut_targets(&link);
            if custom {
                assert!(link.custom_hotkey_action(
                    &play,
                    &CustomAction::Object {
                        definition: definition.get(),
                        sub_type: 0,
                        target,
                    },
                ));
            } else {
                assert!(link.assign_bar_action(
                    0,
                    BarAction::Use {
                        definition,
                        sub_type: None,
                        mode,
                    },
                ));
                link.cast_spell_slot(std::num::NonZeroU32::MIN);
            }
            assert!(!link.use_with_armed());
            play.primary_click(oteryn_renderer::TileCoord::new(98, 200), &link)?;
            assert_eq!(
                play.inputs,
                [crate::play::Input::TargetWalk(
                    oteryn_session::ActorPosition {
                        x: 98,
                        y: 200,
                        floor: play.floor,
                    }
                )],
                "{mode:?}, custom={custom}"
            );
            assert!(matches!(commands.try_recv()?,
                crate::combat_input::PlayCommand::WorldContext(command)
                if command.action == Action::UseDefinitionOn(definition)));
            assert!(commands.try_recv().is_err());
        }
    }
    Ok(())
}

#[test]
fn item_shortcuts_resolve_production_rune_definitions() -> Result<(), Box<dyn std::error::Error>> {
    use crate::play::{BarAction, CustomAction, ItemUseMode, ObjectTarget};
    use oteryn_client_runtime::world_interaction::{Action, Target};
    use oteryn_session::spell_catalog::{SpellCatalogEntry, encode_catalog};
    let play = view()?;
    let catalog = encode_catalog(&[(3153, "Antidote Rune"), (3155, "Sudden Death Rune")].map(
        |(item, name)| SpellCatalogEntry {
            cast_index: item,
            name: name.into(),
            words: String::new(),
            level: 1,
            mana: 0,
            mana_percent: false,
            soul: 0,
            learned: true,
            available: true,
            cooldown_groups: vec![],
            rune_item: Some(item),
            needs_direction: None,
            target_or_direction: None,
        },
    ))
    .map_err(|e| format!("{e:?}"))?;
    for (reference, rune) in [(18925u32, true), (3153, false), (18939, true)] {
        let definition = reference.try_into()?;
        for visible in [false, true] {
            for custom in [false, true] {
                let (link, mut commands, outbox) = play_channel();
                outbox.targeting_initialize(true);
                outbox.inventory_initialize(
                    Some(oteryn_session::CharacterInventory {
                        entries: if visible {
                            vec![oteryn_session::ItemEntry {
                                appearance_id: 0,
                                handle: 77u64.try_into()?,
                                item_definition_ref: definition,
                                count: 1u32.try_into()?,
                                sub_type: 0,
                            }]
                        } else {
                            vec![]
                        },
                        ..Default::default()
                    }),
                    false,
                );
                outbox.spell_catalog_initialize(true, Some(catalog.clone()))?;
                crate::play::mailbox::lock(&link.mailbox).rune_use_selected = true;
                let activate = |cursor| {
                    if custom {
                        assert!(link.custom_hotkey_action(
                            &play,
                            &CustomAction::Object {
                                definition: reference,
                                sub_type: 0,
                                target: if cursor {
                                    ObjectTarget::Cursor
                                } else {
                                    ObjectTarget::CurrentTarget
                                },
                            }
                        ));
                    } else {
                        assert!(link.assign_bar_action(
                            0,
                            BarAction::Use {
                                definition,
                                sub_type: None,
                                mode: if cursor {
                                    ItemUseMode::Cursor
                                } else {
                                    ItemUseMode::Target
                                },
                            }
                        ));
                        link.cast_spell_slot(std::num::NonZeroU32::MIN);
                    }
                };
                let action = if visible {
                    Action::UseOn(77u64.try_into()?)
                } else {
                    Action::UseDefinitionOn(definition)
                };
                activate(true);
                {
                    let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
                    assert_eq!(mailbox.world_context.rune_targeting, rune);
                    assert_eq!(mailbox.world_context.targeting_action(), Some(action));
                    mailbox.world_context.clear_targeting();
                }
                assert!(commands.try_recv().is_err());
                let target = oteryn_session::WorldSpatialEntity {
                    motion: None,
                    display_name: None,
                    kind: oteryn_session::EntityKind::Creature,
                    entity: oteryn_session::EntityRef {
                        identity: [7; 16],
                        generation: 4,
                    },
                    position: oteryn_session::ActorPosition {
                        x: 10,
                        y: 20,
                        floor: 7,
                    },
                    detail: oteryn_session::EntityDetail::Actor {
                        direction: oteryn_session::StepDirection::South,
                        appearance_ref: 1,
                        health_percent: 100,
                    },
                };
                outbox.battle_publish(
                    Some(oteryn_session::ActorCombatState {
                        target: Some(target.entity),
                        modes: oteryn_session::FightModes::DEFAULT,
                        in_fight: false,
                    }),
                    Some(7),
                    &[target],
                );
                activate(false);
                let crate::combat_input::PlayCommand::WorldContext(command) =
                    commands.try_recv()?
                else {
                    return Err("expected a targeted item use".into());
                };
                assert_eq!(command.action, action);
                assert_eq!(command.target, Target::Creature(target.entity));
                assert!(commands.try_recv().is_err());
            }
        }
    }
    Ok(())
}

#[test]
fn closed_field_rune_cursor_position_uses_tile_without_spell_catalog()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::{BarAction, CustomAction, ItemUseMode, ObjectTarget};
    use oteryn_client_runtime::world_interaction::{Action, Selection, Target};
    let play = view()?;
    let definition: std::num::NonZeroU32 = 19154u32.try_into()?; // Fire field rune, source item 3188.
    for custom in [false, true] {
        let (link, mut commands, outbox) = play_channel();
        outbox.targeting_initialize(true);
        outbox.inventory_initialize(Some(Default::default()), false);
        let position = oteryn_session::ActorPosition {
            x: 101,
            y: 200,
            floor: 7,
        };
        let selection = Selection {
            position,
            binding: Some(([1; 32], [2; 32], 3)),
        };
        {
            let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
            mailbox.rune_use_selected = true;
            mailbox.bar_actions.cursor = Some((Target::Item(77u64.try_into()?), selection.clone()));
        }
        if custom {
            assert!(link.custom_hotkey_action(
                &play,
                &CustomAction::Object {
                    definition: definition.get(),
                    sub_type: 0,
                    target: ObjectTarget::CursorPosition,
                }
            ));
        } else {
            assert!(link.assign_bar_action(
                0,
                BarAction::Use {
                    definition,
                    sub_type: None,
                    mode: ItemUseMode::CursorPosition,
                }
            ));
            link.cast_spell_slot(std::num::NonZeroU32::MIN);
        }
        assert!(
            matches!(commands.try_recv()?, crate::combat_input::PlayCommand::WorldContext(command)
            if command.action == Action::UseDefinitionOn(definition)
                && command.target == Target::Position(position)
                && command.selection == Some(selection))
        );
    }
    Ok(())
}

/// The mark moves with the click, so the rune does too, while the server still knows the last
/// target.
#[test]
fn a_targeted_shortcut_uses_the_creature_that_was_just_attacked()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::{BarAction, CustomAction, ItemUseMode, ObjectTarget};
    use oteryn_client_runtime::world_interaction::Target;
    let definition: std::num::NonZeroU32 = 900u32.try_into()?;
    for custom in [false, true] {
        let (link, mut commands, outbox) = play_channel();
        let play = view()?;
        outbox.targeting_initialize(true);
        outbox.inventory_initialize(Some(Default::default()), false);
        shortcut_targets(&link);
        let clicked = {
            let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
            let mut other = *mailbox.battle.rows.first().ok_or("no creature")?;
            other.entity.identity = [3; 16];
            mailbox.battle.rows.push(other);
            mailbox
                .battle
                .sending(crate::combat_input::CombatCommand::Attack(other.entity));
            other.entity
        };
        if custom {
            assert!(link.custom_hotkey_action(
                &play,
                &CustomAction::Object {
                    definition: definition.get(),
                    sub_type: 0,
                    target: ObjectTarget::CurrentTarget,
                },
            ));
        } else {
            assert!(link.assign_bar_action(
                0,
                BarAction::Use {
                    definition,
                    sub_type: None,
                    mode: ItemUseMode::Target,
                },
            ));
            link.cast_spell_slot(std::num::NonZeroU32::MIN);
        }
        let crate::combat_input::PlayCommand::WorldContext(command) = commands.try_recv()? else {
            return Err("the shortcut used nothing".into());
        };
        assert_eq!(command.target, Target::Creature(clicked), "custom={custom}");
    }
    Ok(())
}
