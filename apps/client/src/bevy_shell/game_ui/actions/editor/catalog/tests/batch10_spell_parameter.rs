//! The player types the parameter of a spell while assigning it, over the whole client.
use super::super::super::super::{SlotCaption, tests::slot};
use super::*;
use crate::{
    bevy_shell::click_harness::{
        Client, SIZES, TestResult, player_keys::button_captioned, scenario,
    },
    combat_input::PlayCommand,
    play::{BarDock, BarGesture},
};
use oteryn_session::{
    SessionEvent, actor_spell_v2 as wire,
    spell_catalog::{SpellCatalogEntry, encode_catalog},
};

const HEAL_FRIEND: u32 = 74;

fn parameter_field(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Field)>()
        .iter(world)
        .find_map(|(entity, field)| (field.0 == PARAMETER_FIELD).then_some(entity))
}

#[test]
fn typed_parameter_is_shown_on_the_slot_and_sent_with_the_cast() -> TestResult {
    scenario(|| {
        // The editor with the parameter field fills most of the smaller window's height.
        let mut client = Client::new(SIZES[1], |owner, outbox| {
            let link = &owner.play.as_ref().ok_or("play")?.link;
            assert!(link.bar_gesture(BarGesture::Configure {
                bar: 0,
                dock: BarDock::Bottom,
                enabled: true,
                locked: false,
            }));
            let entries = [
                (71, "Light Healing", "exura"),
                (HEAL_FRIEND, "Heal Friend", "exura sio"),
            ]
            .map(|(cast_index, name, words)| SpellCatalogEntry {
                cast_index,
                name: name.into(),
                words: words.into(),
                level: 8,
                mana: 20,
                mana_percent: false,
                soul: 0,
                learned: true,
                available: true,
                cooldown_groups: vec![2],
                rune_item: None,
                needs_direction: None,
                target_or_direction: None,
            });
            let payload = encode_catalog(&entries).map_err(|error| format!("{error:?}"))?;
            outbox.bevy_journal_catalogue(payload)?;
            // The server negotiated casts with parameters.
            outbox.push(vec![SessionEvent::SpellParametersSelected]);
            Ok(())
        })?;
        client.player_right_click("slot 2", |app| slot(app, 1).ok())?;
        client.click("Assign Spell", |app| button_captioned(app, "Assign Spell"))?;
        client.click("the parameter field", parameter_field)?;
        client.wait("the focused parameter field", |app| {
            let field = parameter_field(app);
            field.is_some()
                && app
                    .world()
                    .resource::<bevy::input_focus::InputFocus>()
                    .get()
                    == field
        })?;
        client.type_text(&[
            (KeyCode::KeyB, "B"),
            (KeyCode::KeyO, "o"),
            (KeyCode::KeyB, "b"),
        ])?;
        client.wait("the typed name", |app| {
            parameter_field(app)
                .and_then(|field| app.world().get::<EditableText>(field))
                .is_some_and(|text| text.value() == "Bob")
        })?;
        client.drain();
        client.click("the Heal Friend row", |app| {
            button_captioned(app, "Heal Friend")
        })?;
        assert_eq!(
            client.app.world().resource::<EditorState>().message,
            "Assigned Heal Friend"
        );
        client.click("Close", |app| button_captioned(app, "Close"))?;
        client.wait("the editor closed", |app| {
            !app.world().resource::<EditorState>().active()
        })?;
        let mut captions = Vec::new();
        let shown = client.wait("the parameter on the slot", |app| {
            let world = app.world_mut();
            captions = world
                .query::<(&SlotCaption, &Text)>()
                .iter(world)
                .filter(|(caption, _)| caption.0 == 1)
                .map(|(_, text)| text.0.clone())
                .collect();
            captions
                .iter()
                .any(|text| text.lines().any(|line| line.contains("Bob")))
        });
        if let Err(error) = shown {
            return Err(format!("{error}: the slot shows {captions:?}").into());
        }
        while let Ok(command) = client.commands.try_recv() {
            assert!(
                !matches!(command, PlayCommand::Combat(_) | PlayCommand::Feature(_)),
                "the assignment cast {command:?}"
            );
        }

        client.click("slot 2", |app| slot(app, 1).ok())?;
        let cast = client.command("parameter cast", |command| match command {
            PlayCommand::Feature(command)
                if (command.capability, command.kind)
                    == (
                        wire::CAPABILITY_ACTOR_SPELL_PARAMETERS_V2,
                        wire::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_PARAMETERS_V2,
                    ) =>
            {
                wire::decode_parameter_spell_cast_intent(&command.payload).ok()
            }
            _ => None,
        })?;
        assert_eq!(cast.intent.spell.get(), HEAL_FRIEND);
        assert_eq!(cast.parameter.as_deref(), Some("Bob"));
        Ok(())
    })
}
