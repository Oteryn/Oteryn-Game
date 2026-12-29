use super::super::tests::{fixture, secondary_click, slot};
use super::tests::{TestResult, captioned, control};
use super::*;
use crate::play::{BarDock, play_channel};

const GIFT: &str = r#"{"kind":"Passive","ability":"GiftOfLife"}"#;

/// Chooses the passive's row and returns "Apply", which saves it.
fn choose_passive(app: &mut App, caption: &str) -> Result<Entity, Box<dyn std::error::Error>> {
    let row = captioned(app, caption)?;
    app.world_mut().trigger(Activate { entity: row });
    control(app, |edit| matches!(edit, Edit::Apply))
}

#[test]
fn gift_of_life_native_editor_menu_routes_and_tile() -> TestResult {
    for (choice, occupied, selected) in [
        (MenuChoice::AssignSpell, false, true),
        (MenuChoice::AssignObject, false, false),
        (MenuChoice::SetText, true, true),
        (MenuChoice::EditHotkey, true, false),
    ] {
        let (mut app, _) = fixture()?;
        let (link, mut commands, outbox) = play_channel();
        outbox.bevy_wheel_state(oteryn_client_ui::wheel_allocation::WheelPanel {
            selected,
            ..Default::default()
        });
        assert!(link.bar_gesture(BarGesture::Configure {
            bar: 0,
            dock: BarDock::Bottom,
            enabled: true,
            locked: false,
        }));
        if occupied {
            outbox.bevy_journal_catalogue(assign::spell_catalogue()?)?;
            assert!(link.assign_spell_slot(0, Some(71)));
        }
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .play
            .as_mut()
            .ok_or("play")?
            .link = link;
        app.update();
        let tile = slot(&mut app, 0)?;
        app.world_mut().trigger(secondary_click(tile));
        app.update();
        let entry = app
            .world_mut()
            .query::<(Entity, &MenuEntry)>()
            .iter(app.world())
            .find_map(|(entity, entry)| (entry.choice == choice).then_some(entity))
            .ok_or("assignment menu entry")?;
        app.world_mut().trigger(Activate { entity: entry });
        app.update();
        // The entry opens the window of its own; the passives have another one.
        assert!(app.world().resource::<EditorState>().active());
        let generation = app.world().non_send::<HostOwner>().generation();
        app.world_mut()
            .resource_mut::<EditorState>()
            .open_passive(0, generation);
        app.update();
        let gift = choose_passive(&mut app, "Gift of Life")?;
        app.world_mut().trigger(Activate { entity: gift });
        {
            let mut owner = app.world_mut().non_send_mut::<HostOwner>();
            let owner = &mut *owner;
            let link = &owner.play.as_ref().ok_or("play")?.link;
            owner.settings.sync_bar_actions(link);
            assert_eq!(
                owner
                    .settings
                    .preferences
                    .bar_actions
                    .0
                    .get(&0)
                    .map(serde_json::to_value)
                    .transpose()?,
                Some(serde_json::from_str(GIFT)?)
            );
            assert!(link.spell_slot_tooltips()[0].contains("Gift of Life"));
            assert!(link.slot_spell_cells().iter().all(|(slot, _)| *slot != 0));
        }
        assert!(
            commands.try_recv().is_err(),
            "assigning a passive is a local edit"
        );
        app.update();
        assert!(
            app.world_mut()
                .query::<(&SlotCaption, &Text)>()
                .iter(app.world())
                .any(|(slot, text)| slot.0 == 0 && text.0.lines().next() == Some("Gift"))
        );

        let close = captioned(&mut app, "Close")?;
        app.world_mut().trigger(Activate { entity: close });
        app.update();
        let tile = slot(&mut app, 0)?;
        app.world_mut().trigger(Activate { entity: tile });
        app.world_mut().trigger(Activate { entity: tile });
        if selected {
            assert!(matches!(commands.try_recv()?,
                crate::combat_input::PlayCommand::Wheel(read)
                    if read.kind == oteryn_session::wheel_presentation::COMMAND_TYPE_WHEEL_GIFT_OF_LIFE_STATUS
                    && read.payload.is_empty() && !read.mutation));
        }
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}

#[test]
fn gift_of_life_deferred_editor_uses_assignment_identity() -> TestResult {
    for cancellation in [
        "settle",
        "replace",
        "close",
        "escape",
        "reopen",
        "generation",
        "modal",
        "anchor",
        "field removed",
        "field changed",
        "label setting",
    ] {
        let (mut app, mut commands) = fixture()?;
        let generation = app.world().non_send::<HostOwner>().generation();
        app.world_mut()
            .resource_mut::<EditorState>()
            .open_passive(0, generation);
        app.update();
        let gift = choose_passive(&mut app, "Gift of Life")?;
        let field = app
            .world_mut()
            .query::<(Entity, &Field)>()
            .iter(app.world())
            .find_map(|(entity, field)| (field.0 == 2).then_some(entity))
            .ok_or("text field")?;
        app.world_mut()
            .get_mut::<EditableText>(field)
            .ok_or("editor")?
            .queue_edit(bevy::text::TextEdit::Insert("pending".into()));
        app.world_mut().trigger(Activate { entity: gift });
        assert!(app.world().resource::<EditorState>().pending.is_some());
        let _modal = if cancellation == "modal" {
            Some(
                app.world()
                    .non_send::<HostOwner>()
                    .play
                    .as_ref()
                    .ok_or("play")?
                    .link
                    .bevy_server_modal_fixture(),
            )
        } else {
            None
        };
        match cancellation {
            "replace" => {
                let owner = app.world().non_send::<HostOwner>();
                let link = &owner.play.as_ref().ok_or("play")?.link;
                assert!(link.assign_bar_action(
                    0,
                    BarAction::Passive {
                        ability: PassiveAbility::Harmony
                    }
                ));
            }
            "close" => {
                let close = captioned(&mut app, "Close")?;
                app.world_mut().trigger(Activate { entity: close });
            }
            "escape" => {
                let mut keys = ButtonInput::<KeyCode>::default();
                keys.press(KeyCode::Escape);
                app.insert_resource(keys);
            }
            "reopen" => app
                .world_mut()
                .resource_mut::<EditorState>()
                .open(1, generation),
            "generation" => {
                app.world_mut().resource_mut::<EditorState>().selected =
                    Some((0, generation.wrapping_add(1)))
            }
            "anchor" => {
                app.world_mut().despawn(gift);
            }
            "field removed" => {
                app.world_mut().despawn(field);
            }
            "field changed" => {
                app.world_mut().entity_mut(field).insert(Field(1));
            }
            "label setting" => {
                let mut owner = app.world_mut().non_send_mut::<HostOwner>();
                owner.settings.preferences.action_bar.labels = false;
                owner
                    .settings
                    .sync_local_preferences(&owner.play.as_ref().ok_or("play")?.link);
            }
            _ => {}
        }
        if let Some(mut editable) = app.world_mut().get_mut::<EditableText>(field) {
            editable.pending_edits.clear();
        }
        app.update();
        let link = &app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link;
        assert_eq!(
            link.spell_slot_tooltips()[0].contains("Gift of Life"),
            matches!(cancellation, "settle" | "label setting"),
            "{cancellation}"
        );
        assert!(
            app.world().resource::<EditorState>().pending.is_none(),
            "{cancellation}"
        );
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}
#[test]
fn gift_of_life_deferred_edit_survives_auto_insert_in_another_slot() -> TestResult {
    use bevy::text::{EditableTextSystems, FontCx, LayoutCx, apply_text_edits};

    let (mut app, _) = fixture()?;
    app.init_resource::<FontCx>()
        .init_resource::<LayoutCx>()
        .init_resource::<bevy::clipboard::Clipboard>()
        .add_systems(PostUpdate, apply_text_edits.in_set(EditableTextSystems));
    let (link, mut commands, outbox) = play_channel();
    assert!(link.spell_bar_bind(&[const { String::new() }; 4]));
    assert!(link.assign_bar_action(
        0,
        BarAction::Passive {
            ability: PassiveAbility::Harmony,
        },
    ));
    let generation = {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        owner.settings.preferences.action_bar.auto_insert = true;
        owner.settings.sync_local_preferences(&link);
        owner.play.as_mut().ok_or("play")?.link = link;
        owner.generation()
    };
    app.world_mut()
        .resource_mut::<EditorState>()
        .open_passive(0, generation);
    app.update();

    let gift = choose_passive(&mut app, "Gift of Life")?;
    let field = app
        .world_mut()
        .query::<(Entity, &Field)>()
        .iter(app.world())
        .find_map(|(entity, field)| (field.0 == 2).then_some(entity))
        .ok_or("text field")?;
    app.world_mut()
        .get_mut::<EditableText>(field)
        .ok_or("editor")?
        .queue_edit(bevy::text::TextEdit::Insert("pending".into()));
    app.world_mut().trigger(Activate { entity: gift });
    assert!(app.world().resource::<EditorState>().pending.is_some());

    outbox.bevy_journal_catalogue(assign::spell_catalogue()?)?;
    let labels = app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .spell_slot_labels();
    assert!(labels[0].contains("Harmony"));
    assert!(labels[1].contains("Mending"));

    app.update();
    assert_eq!(
        app.world()
            .get::<EditableText>(field)
            .ok_or("editor")?
            .value(),
        "pending"
    );
    assert_eq!(
        app.world().resource::<EditorState>().message,
        "Saved action assignment"
    );
    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
    let owner = &mut *owner;
    let link = &owner.play.as_ref().ok_or("play")?.link;
    owner.settings.sync_bar_actions(link);
    assert_eq!(
        owner.settings.preferences.bar_actions.0.get(&0),
        Some(&BarAction::Passive {
            ability: PassiveAbility::GiftOfLife
        }),
    );
    assert!(link.spell_slot_labels()[1].contains("Mending"));
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn gift_of_life_deferred_selection_survives_wheel_reply() -> TestResult {
    use oteryn_client_runtime::wheel_allocation::{CommandStatus, WheelResponse};
    let (mut app, _) = fixture()?;
    let (link, mut commands, outbox) = play_channel();
    outbox.bevy_wheel_state(oteryn_client_ui::wheel_allocation::WheelPanel {
        selected: true,
        ..Default::default()
    });
    assert!(link.assign_bar_action(0, serde_json::from_str(GIFT)?));
    let generation = {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        owner.play.as_mut().ok_or("play")?.link = link;
        owner.generation()
    };
    app.world_mut()
        .resource_mut::<EditorState>()
        .open_passive(0, generation);
    app.update();
    let gift = choose_passive(&mut app, "Gift of Life")?;
    let field = app
        .world_mut()
        .query::<(Entity, &Field)>()
        .iter(app.world())
        .find_map(|(entity, field)| (field.0 == 2).then_some(entity))
        .ok_or("text field")?;
    app.world_mut()
        .get_mut::<EditableText>(field)
        .ok_or("editor")?
        .queue_edit(bevy::text::TextEdit::Insert("pending".into()));
    app.world_mut().trigger(Activate { entity: gift });
    assert!(app.world().resource::<EditorState>().pending.is_some());
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    link.cast_spell_slot(std::num::NonZeroU32::MIN);
    let crate::combat_input::PlayCommand::Wheel(read) = commands.try_recv()? else {
        return Err("expected Wheel status query".into());
    };
    outbox.bevy_wheel_result(&WheelResponse {
        kind: read.kind,
        status: CommandStatus::Accepted,
        payload: [&[2][..], &0_u64.to_le_bytes()].concat(),
        wheel: None,
        atelier: None,
        resources: None,
        gift_activation: None,
    });
    assert!(link.spell_slot_tooltips()[0].contains("Stage 2"));
    app.world_mut()
        .get_mut::<EditableText>(field)
        .ok_or("editor")?
        .pending_edits
        .clear();
    app.update();
    assert_eq!(
        app.world().resource::<EditorState>().message,
        "Saved action assignment"
    );
    assert!(app.world().resource::<EditorState>().pending.is_none());
    assert!(commands.try_recv().is_err());
    Ok(())
}
#[test]
fn gift_of_life_editor_deferral_uses_identity_even_for_existing_passives() -> TestResult {
    let (mut app, _) = fixture()?;
    let (link, mut commands, outbox) = play_channel();
    assert!(link.assign_bar_action(
        0,
        BarAction::Passive {
            ability: PassiveAbility::Harmony
        }
    ));
    let update = |harmony| {
        outbox.bevy_hud_fixture(
            &[],
            Some(oteryn_session::ActorVitals {
                harmony,
                health: 100,
                max_health: 100,
                ..Default::default()
            }),
        )
    };
    update(1);
    let generation = {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        owner.play.as_mut().ok_or("play")?.link = link;
        owner.generation()
    };
    app.world_mut()
        .resource_mut::<EditorState>()
        .open_passive(0, generation);
    app.update();
    let field = app
        .world_mut()
        .query::<(Entity, &Field)>()
        .iter(app.world())
        .find_map(|(entity, field)| (field.0 == 2).then_some(entity))
        .ok_or("text field")?;
    app.world_mut()
        .get_mut::<EditableText>(field)
        .ok_or("editor")?
        .queue_edit(bevy::text::TextEdit::Insert("pending".into()));
    let serene = choose_passive(&mut app, "Serene")?;
    app.world_mut().trigger(Activate { entity: serene });
    assert!(app.world().resource::<EditorState>().pending.is_some());
    update(2);
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    assert!(link.spell_slot_labels()[0].contains("Harmony 2/5"));
    app.world_mut()
        .get_mut::<EditableText>(field)
        .ok_or("editor")?
        .pending_edits
        .clear();
    app.update();
    assert_eq!(
        app.world().resource::<EditorState>().message,
        "Saved action assignment"
    );
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    assert!(link.spell_slot_tooltips()[0].contains("Serene"));
    assert!(commands.try_recv().is_err());
    Ok(())
}
