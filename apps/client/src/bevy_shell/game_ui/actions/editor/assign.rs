//! Applying an edited action-bar assignment and the I-III multi-action draft.
use super::*;

pub(super) const REFUSED: &str =
    "Choose a valid live spell, carried item, text or unused keyboard chord.";
pub(super) const SAVED: &str = "Saved action assignment";

/// The draft's slots I-III and how the window uses them.
pub(super) fn multi_message(actions: &[BarAction]) -> String {
    let slots = ["I", "II", "III"]
        .iter()
        .enumerate()
        .map(|(index, numeral)| {
            format!(
                "{numeral}: {}",
                actions
                    .get(index)
                    .map_or_else(|| "Empty".into(), action_label)
            )
        })
        .collect::<Vec<_>>()
        .join("   ");
    format!(
        "Multiaction {slots}\nChoose up to three spells or objects, then press Multiaction to save. \
         The first action off cooldown will execute."
    )
}

fn action_label(action: &BarAction) -> String {
    match action {
        BarAction::ToggleContainer { definition } => format!("Toggle container #{definition}"),
        BarAction::Special { action } => action.label().into(),
        BarAction::Spell { name, .. } => name.clone(),
        BarAction::Use { definition, .. } => {
            lfmt!("Use object {definition}", definition = definition)
        }
        BarAction::Equip { definition, .. } => {
            lfmt!("Equip object {definition}", definition = definition)
        }
        BarAction::Text { text, .. } => text.clone(),
        BarAction::Passive { .. } => tr!("Passive ability").into(),
        BarAction::Multi { actions } => lfmt!("Multiaction ({} actions)", actions.len()),
    }
}

/// Adds one spell or object to the draft, at most three.
pub(super) fn add_to_multi(draft: &mut Vec<BarAction>, action: BarAction) -> String {
    if draft.len() >= 3 {
        return tr!("A multiaction holds at most three actions.").into();
    }
    draft.push(action);
    multi_message(draft)
}

/// Starts a draft from the slot's saved multiaction, or saves the draft into the slot.
pub(super) fn toggle_multi(
    link: &crate::play::PlayLink,
    slot: usize,
    saved: Option<&BarAction>,
    draft: &mut Option<Vec<BarAction>>,
) -> String {
    let Some(actions) = draft.take() else {
        let actions = match saved {
            Some(BarAction::Multi { actions }) => actions.clone(),
            _ => Vec::new(),
        };
        let message = multi_message(&actions);
        *draft = Some(actions);
        return message;
    };
    let tiered = link.hotkey_equip_panel().tiered;
    let supported = actions
        .iter()
        .all(|action| action.equip_tier_supported(tiered));
    if supported
        && !actions.is_empty()
        && link.assign_bar_action(
            slot,
            BarAction::Multi {
                actions: actions.clone(),
            },
        )
    {
        return tr!("Multiaction saved").into();
    }
    let message = if supported {
        lfmt!(
            "Assign at least one live spell or carried object.\n{}",
            multi_message(&actions)
        )
    } else {
        format!(
            "This world does not support exact upgrade tiers.\n{}",
            multi_message(&actions)
        )
    };
    *draft = Some(actions);
    message
}

/// The object action the item fields describe, or `None` when they hold no valid object.
fn object_action(action: Edit, values: &[String]) -> Option<BarAction> {
    let definition = values.get(1)?.trim().parse::<std::num::NonZeroU32>().ok()?;
    if matches!(action, Edit::Equip) {
        return Some(BarAction::Equip {
            definition,
            upgrade_tier: 0,
        });
    }
    let sub_type = match values
        .get(4)
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
    {
        Some(value) => Some(value.parse::<u32>().ok()?),
        None => None,
    };
    Some(BarAction::Use {
        definition,
        sub_type,
        mode: match action {
            Edit::SelfActor => ItemUseMode::SelfActor,
            Edit::Target => ItemUseMode::Target,
            Edit::Cursor => ItemUseMode::Cursor,
            Edit::Use => ItemUseMode::Use,
            _ => ItemUseMode::CursorPosition,
        },
    })
}

/// The spell aim an aim button stands for.
pub(super) fn aim(action: Edit) -> Option<crate::play::SpellAim> {
    use crate::play::SpellAim;
    Some(match action {
        Edit::AimTarget => SpellAim::Target,
        Edit::AimFacing => SpellAim::Facing,
        Edit::AimCursor => SpellAim::Cursor,
        Edit::AimSelfOrigin => SpellAim::SelfOrigin,
        _ => return None,
    })
}

/// Applies one editor button; a multiaction draft collects objects instead of assigning them.
pub(super) fn apply(
    owner: &mut HostOwner,
    slot: usize,
    action: Edit,
    values: &[String],
    draft: &mut Option<Vec<BarAction>>,
) -> String {
    if slot >= oteryn_client_runtime::spell::ACTION_BAR_SLOTS {
        return REFUSED.into();
    }
    let Some(play) = &owner.play else {
        return REFUSED.into();
    };
    let link = &play.link;
    let assign_passive = |ability| link.assign_bar_action(slot, BarAction::Passive { ability });
    let saved = match action {
        Edit::AimTarget | Edit::AimFacing | Edit::AimCursor | Edit::AimSelfOrigin => {
            let Some(aim) = aim(action) else {
                return REFUSED.into();
            };
            // While a draft is open the aim is the last drafted spell's, not the saved slot's.
            if let Some(actions) = draft {
                let drafted = actions.iter_mut().rev().find_map(|action| match action {
                    BarAction::Spell { aim, .. } => Some(aim),
                    _ => None,
                });
                return match drafted {
                    Some(drafted) => {
                        *drafted = aim;
                        multi_message(actions)
                    }
                    None => REFUSED.into(),
                };
            }
            link.bar_gesture(BarGesture::Aim { slot, aim })
        }
        Edit::Key | Edit::ClearKey => {
            owner.settings.sync_bar_actions(link);
            let mut prefs = owner.settings.preferences.clone();
            let Some(binding) = slot_binding(slot) else {
                return REFUSED.into();
            };
            let chord = if matches!(action, Edit::ClearKey) {
                String::new()
            } else {
                values[3].trim().to_ascii_uppercase()
            };
            if capture::reserved(&chord)
                || prefs.chord_use(binding.id, &chord) == Some(crate::play::ChordUse::Keybind)
            {
                return REFUSED.into();
            }
            let chord = chord.as_str();
            let live_context = link.preference_chat_open();
            if !binding.is_extra_action_bar_slot() {
                if prefs.action_keys.0.get(&slot).is_some_and(|saved| {
                    saved.trim().eq_ignore_ascii_case(chord)
                        || slot_chord(&prefs, &binding, slot, live_context)
                            .trim()
                            .eq_ignore_ascii_case(chord)
                }) {
                    return SAVED.into();
                }
                prefs.action_keys.0.remove(&slot);
            }
            // Without a key the slot loses the one it has.
            let bind = |prefs: &mut crate::play::ReferencePreferences| {
                if chord.is_empty() {
                    prefs.clear_chord(binding.id)
                } else {
                    prefs.take_chord(binding.id, chord)
                }
            };
            let options_context = prefs.hotkey_contexts.chat_on;
            let switch_context = !binding.is_extra_action_bar_slot()
                && !prefs.manual_hotkey_profile
                && !prefs.chat_context_hotkeys
                && options_context != live_context;
            if (switch_context && prefs.select_hotkey_context(live_context).is_err())
                || bind(&mut prefs).is_err()
                || (switch_context && prefs.select_hotkey_context(options_context).is_err())
            {
                return REFUSED.into();
            }
            owner.settings.apply(prefs);
            owner.settings.sync_bar_actions(link);
            true
        }
        Edit::Clear => {
            // The multi-action window stays open and goes on collecting into an empty draft.
            if let Some(actions) = draft {
                actions.clear();
            }
            link.clear_bar_action(slot);
            link.assign_spell_slot(slot, None)
        }
        Edit::Text | Edit::InsertText => link.assign_bar_action(
            slot,
            BarAction::Text {
                text: values[2].clone(),
                send_automatically: matches!(action, Edit::Text),
            },
        ),
        Edit::ToggleContainer => {
            let Some(BarAction::Use { definition, .. }) = object_action(Edit::Use, values) else {
                return REFUSED.into();
            };
            link.assign_bar_action(slot, BarAction::ToggleContainer { definition })
        }
        Edit::Special(action) => link.assign_bar_action(slot, BarAction::Special { action }),
        Edit::Instinct => assign_passive(PassiveAbility::BattleInstinct),
        Edit::Harmony => assign_passive(PassiveAbility::Harmony),
        Edit::Serene => assign_passive(PassiveAbility::Serene),
        Edit::GiftOfLife => assign_passive(PassiveAbility::GiftOfLife),
        Edit::Equip
        | Edit::Use
        | Edit::CursorPosition
        | Edit::SelfActor
        | Edit::Target
        | Edit::Cursor => {
            let Some(mut object) = object_action(action, values) else {
                return REFUSED.into();
            };
            if let BarAction::Equip { upgrade_tier, .. } = &mut object {
                let entered = values[5].trim();
                if link.hotkey_equip_panel().tiered {
                    let Some(exact) = entered.parse::<u8>().ok().filter(|&tier| {
                        tier <= oteryn_client_runtime::cui3::hotkey_equip::MAX_UPGRADE_TIER
                    }) else {
                        return "Enter the exact upgrade tier from 0 to 10.".into();
                    };
                    *upgrade_tier = exact;
                } else if !entered.is_empty() {
                    return "This world does not support exact upgrade tiers. Leave the tier blank.".into();
                }
            }
            if let Some(actions) = draft {
                return add_to_multi(actions, object);
            }
            link.assign_bar_action(slot, object)
        }
        Edit::Ok
        | Edit::Apply
        | Edit::SendAutomatically
        | Edit::SelectObject
        | Edit::RemoveMulti(_)
        | Edit::Close
        | Edit::PreviousSpells
        | Edit::NextSpells
        | Edit::Multi => false,
    };
    String::from(if saved { SAVED } else { REFUSED })
}

#[cfg(test)]
pub(super) fn spell_catalogue() -> Result<Vec<u8>, String> {
    use oteryn_session::spell_catalog::{SpellCatalogEntry, encode_catalog};
    encode_catalog(&[SpellCatalogEntry {
        cast_index: 71,
        name: "Mending".into(),
        words: "exura".into(),
        level: 1,
        mana: 0,
        mana_percent: false,
        soul: 0,
        learned: true,
        available: true,
        cooldown_groups: vec![],
        rune_item: None,
        needs_direction: None,
        target_or_direction: None,
    }])
    .map_err(|error| format!("{error:?}"))
}

#[cfg(test)]
mod gift_of_life_replacement_tests {
    use super::super::super::tests::{fixture, secondary_click, slot};
    use super::super::tests::{TestResult, captioned, control};
    use super::*;
    use crate::play::{BarDock, play_channel};

    const GIFT: &str = r#"{"kind":"Passive","ability":"GiftOfLife"}"#;

    #[test]
    fn gift_of_life_routed_spell_chord_reaches_tick() -> TestResult {
        use oteryn_input_actions::{ButtonState, KeyCode, Modifiers, NormalizedInputEvent};
        let (mut app, _) = fixture()?;
        let (link, mut commands, outbox) = play_channel();
        outbox.bevy_wheel_state(oteryn_client_ui::wheel_allocation::WheelPanel {
            selected: true,
            ..Default::default()
        });
        outbox.bevy_journal_catalogue(spell_catalogue()?)?;
        assert!(link.assign_spell_slot(0, Some(71)));
        assert!(link.assign_bar_action(0, serde_json::from_str(GIFT)?));
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        owner.play.as_mut().ok_or("play")?.link = link;
        let code = KeyCode::new(58)?;
        for _ in 0..2 {
            let keys = [ButtonState::Pressed, ButtonState::Released].map(|state| {
                NormalizedInputEvent::Key {
                    code,
                    state,
                    modifiers: Modifiers::NONE,
                    repeat: false,
                }
            });
            owner.route_input(&keys, false);
            let play = owner.play.as_mut().ok_or("play")?;
            play.view
                .tick(&play.link)
                .map_err(|error| format!("{error:?}"))?;
        }
        assert!(
            matches!(commands.try_recv()?, crate::combat_input::PlayCommand::Wheel(read)
            if read.kind == oteryn_session::wheel_presentation::COMMAND_TYPE_WHEEL_GIFT_OF_LIFE_STATUS
            && read.payload.is_empty() && !read.mutation)
        );
        assert!(commands.try_recv().is_err());
        Ok(())
    }

    #[test]
    fn gift_of_life_can_be_replaced_by_catalogue_and_cleared_from_editor_and_menu() -> TestResult {
        let (mut app, _) = fixture()?;
        let (link, mut commands, outbox) = play_channel();
        outbox.bevy_journal_catalogue(spell_catalogue()?)?;
        assert!(link.bar_gesture(BarGesture::Configure {
            bar: 0,
            dock: BarDock::Bottom,
            enabled: true,
            locked: false,
        }));
        assert!(link.assign_spell_slot(0, Some(71)));
        let gift: BarAction = serde_json::from_str(GIFT)?;
        assert!(link.assign_bar_action(0, gift.clone()));
        let generation = {
            let mut owner = app.world_mut().non_send_mut::<HostOwner>();
            owner.play.as_mut().ok_or("play")?.link = link;
            owner.generation()
        };
        app.world_mut()
            .resource_mut::<EditorState>()
            .open(0, generation);
        app.update();
        let spell = captioned(&mut app, "Mending")?;
        app.world_mut().trigger(Activate { entity: spell });
        let link = &app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link;
        assert!(link.spell_slot_tooltips()[0].contains("Mending"));
        assert!(link.assign_bar_action(0, gift.clone()));
        let clear = control(&mut app, |edit| matches!(edit, Edit::Clear))?;
        app.world_mut().trigger(Activate { entity: clear });
        let link = &app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link;
        assert!(!link.spell_slot_tooltips()[0].contains("Gift of Life"));
        assert!(!link.spell_slot_tooltips()[0].contains("Mending"));
        assert!(link.assign_spell_slot(0, Some(71)));
        assert!(link.assign_bar_action(0, gift));
        let close = control(&mut app, |edit| matches!(edit, Edit::Close))?;
        app.world_mut().trigger(Activate { entity: close });
        app.update();
        let tile = slot(&mut app, 0)?;
        app.world_mut().trigger(secondary_click(tile));
        app.update();
        let clear = app
            .world_mut()
            .query::<(Entity, &MenuEntry)>()
            .iter(app.world())
            .find_map(|(entity, entry)| (entry.choice == MenuChoice::Clear).then_some(entity))
            .ok_or("Clear menu entry")?;
        app.world_mut().trigger(Activate { entity: clear });
        let link = &app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link;
        assert!(!link.spell_slot_tooltips()[0].contains("Gift of Life"));
        assert!(!link.spell_slot_tooltips()[0].contains("Mending"));
        assert!(commands.try_recv().is_err());
        Ok(())
    }

    #[test]
    fn gift_of_life_journal_assign_replaces_passive() -> TestResult {
        use crate::bevy_shell::game_ui::{lifecycle_app, lifecycle_open_journal};
        let (link, mut commands, outbox) = play_channel();
        outbox.bevy_journal_catalogue(spell_catalogue()?)?;
        assert!(link.spell_catalog_select(71));
        assert!(link.assign_bar_action(0, serde_json::from_str(GIFT)?));
        let mut app = lifecycle_app(link, true).map_err(|error| error.to_string())?;
        lifecycle_open_journal(&mut app);
        // The archive assigns the spell that the player chose in its list.
        let list = app
            .world_mut()
            .query_filtered::<Entity, With<crate::bevy_shell::game_ui::parts::List>>()
            .single(app.world())
            .map_err(|error| format!("{error:?}"))?;
        app.world_mut().trigger(bevy::ui_widgets::ValueChange {
            source: list,
            value: 0_usize,
            is_final: true,
        });
        let assign = captioned(&mut app, "Slot 1")?;
        app.world_mut().trigger(Activate { entity: assign });
        let link = &app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link;
        assert!(link.spell_slot_tooltips()[0].contains("Mending"));
        assert!(commands.try_recv().is_err());
        Ok(())
    }

    #[test]
    fn gift_of_life_item_drop_replaces_passive_on_an_unlocked_row() -> TestResult {
        use bevy::picking::{
            backend::HitData,
            events::{Pointer, PointerDragDrop},
            pointer::{Location, PointerId},
        };
        let (mut app, _) = fixture()?;
        let (link, mut commands, outbox) = play_channel();
        let item = oteryn_session::ItemEntry {
            appearance_id: 0,
            handle: 7.try_into()?,
            item_definition_ref: 42.try_into()?,
            count: 3.try_into()?,
            sub_type: 7,
        };
        crate::play::PlayLink::bevy_items_fixture(
            &outbox,
            Some(oteryn_session::CharacterInventory {
                main_backpack: None,
                entries: vec![item],
                equipment: Vec::new(),
            }),
            Some(Default::default()),
            true,
            true,
        );
        assert!(link.bar_gesture(BarGesture::Configure {
            bar: 0,
            dock: BarDock::Bottom,
            enabled: true,
            locked: false,
        }));
        assert!(link.assign_bar_action(0, serde_json::from_str(GIFT)?));
        let generation = {
            let mut owner = app.world_mut().non_send_mut::<HostOwner>();
            owner.play.as_mut().ok_or("play")?.link = link;
            owner.generation()
        };
        app.update();
        let tile = slot(&mut app, 0)?;
        let source = app
            .world_mut()
            .spawn(crate::bevy_shell::game_ui::ItemDragSource { generation, item })
            .id();
        let window = app.world_mut().spawn(Window::default()).id();
        app.world_mut().trigger(PointerDragDrop {
            entity: tile,
            dropped: source,
            button: PointerButton::Primary,
            pointer: Pointer::new(
                PointerId::Mouse,
                Location {
                    target: bevy::camera::NormalizedRenderTarget::Window(
                        bevy::window::WindowRef::Entity(window)
                            .normalize(None)
                            .ok_or("window")?,
                    ),
                    position: Vec2::ZERO,
                },
            ),
            hit: HitData::new(window, 0., None, None),
        });
        // The drop opens the object window; nothing changes before the player confirms it.
        app.update();
        let row = captioned(&mut app, "With crosshair")?;
        app.world_mut().trigger(Activate { entity: row });
        assert!(
            app.world()
                .non_send::<HostOwner>()
                .play
                .as_ref()
                .ok_or("play")?
                .link
                .spell_slot_tooltips()[0]
                .contains("Gift of Life")
        );
        let ok = control(&mut app, |edit| matches!(edit, Edit::Ok))?;
        app.world_mut().trigger(Activate { entity: ok });
        let link = &app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link;
        assert!(link.spell_slot_tooltips()[0].contains("Use 42"));
        assert!(commands.try_recv().is_err());
        Ok(())
    }

    #[test]
    fn gift_of_life_options_row_clear_preserves_other_rows() -> TestResult {
        use crate::bevy_shell::{
            game_ui::options,
            owner::{ActivePlay, Phase},
        };
        let (link, mut commands, _) = play_channel();
        let gift: BarAction = serde_json::from_str(GIFT)?;
        assert!(link.assign_bar_action(0, gift.clone()));
        assert!(link.assign_bar_action(50, gift));
        let mut owner = HostOwner::new(None)?;
        owner.settings.sync_bar_actions(&link);
        owner.play = Some(ActivePlay {
            view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
            link,
        });
        owner.phase = Phase::Playing;
        owner.show_hotkey_options();
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            bevy::asset::AssetPlugin::default(),
            source::GlobalUiPlugin,
        ))
        .init_asset::<Font>()
        .init_asset::<Image>()
        .init_resource::<InputFocus>()
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .insert_non_send(owner)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
        options::install(&mut app);
        app.update();
        let named = |app: &mut App, name: &str| {
            app.world_mut()
                .query::<(Entity, &Name)>()
                .iter(app.world())
                .find_map(|(entity, label)| (label.as_str() == name).then_some(entity))
                .ok_or_else(|| format!("missing {name}"))
        };
        // Mount the advanced navigation before dispatching its page action.
        app.update();
        let interface = named(&mut app, "options.page.Interface")?;
        app.world_mut().trigger(Activate { entity: interface });
        app.update();
        let action_bars = named(&mut app, "options.page.ActionBars")?;
        app.world_mut().trigger(Activate {
            entity: action_bars,
        });
        app.update();
        let clear = named(&mut app, "action_bars.clear_bottom_1")?;
        app.world_mut().trigger(Activate { entity: clear });
        // Clear Bar edits the draft; OK accepts it and the next frame projects it on the bars.
        let ok = named(&mut app, "options.ok")?;
        app.world_mut().trigger(Activate { entity: ok });
        {
            let mut owner = app.world_mut().non_send_mut::<HostOwner>();
            let owner = &mut *owner;
            let play = owner.play.as_ref().ok_or("play")?;
            owner.settings.sync_bar_actions(&play.link);
        }
        let link = &app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link;
        let labels = link.spell_slot_tooltips();
        assert!(!labels[0].contains("Gift of Life"));
        assert!(labels[50].contains("Gift of Life"));
        assert!(commands.try_recv().is_err());
        Ok(())
    }
}
