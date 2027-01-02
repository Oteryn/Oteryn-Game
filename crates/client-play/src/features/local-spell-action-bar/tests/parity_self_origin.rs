use super::*;

#[test]
fn self_origin_hotkey_queues_only_supported_available_spells()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::{CombatCommand, PlayCommand};
    use crate::play::{BarAction, SpellAim, mailbox::lock};
    use oteryn_session::spell_catalog::{SpellCatalogEntry, encode_catalog};
    let (link, mut commands, outbox) = play_channel();
    let mut view = view()?;
    let barrage = SpellCatalogEntry {
        cast_index: 71,
        name: "Divine Barrage".into(),
        words: "exori dir san".into(),
        level: 1,
        mana: 1,
        mana_percent: false,
        soul: 0,
        learned: true,
        available: true,
        cooldown_groups: vec![],
        rune_item: None,
        needs_direction: None,
        target_or_direction: None,
    };
    let light = SpellCatalogEntry {
        cast_index: 72,
        name: "Light".into(),
        words: "utevo lux".into(),
        ..barrage.clone()
    };
    outbox.spell_catalog_initialize(
        true,
        Some(
            encode_catalog(&[barrage.clone(), light.clone()])
                .map_err(|error| format!("{error:?}"))?,
        ),
    )?;
    let barrage_index = NonZeroU32::new(barrage.cast_index).ok_or("barrage index")?;
    let light_index = NonZeroU32::new(light.cast_index).ok_or("light index")?;
    let centered = BarAction::Spell {
        name: barrage.name.clone(),
        words: barrage.words.clone(),
        aim: SpellAim::SelfOrigin,
    };
    lock(&link.mailbox).bar_actions.self_origin_selected = true;
    assert!(link.assign_bar_action(0, centered.clone()));
    view.cast(NonZeroU32::MIN);
    view.tick(&link).map_err(|_| "tick")?;
    assert_eq!(
        commands.try_recv()?,
        PlayCommand::Combat(CombatCommand::CastSelfOrigin(barrage_index))
    );
    let stored_multi = BarAction::Multi {
        actions: vec![
            centered,
            BarAction::Spell {
                name: light.name.clone(),
                words: light.words.clone(),
                aim: SpellAim::Target,
            },
        ],
    };
    assert!(link.assign_bar_action(0, stored_multi));
    assert!(link.spell_slot_labels()[0].contains("Next 1/2: Divine Barrage"));
    view.cast(NonZeroU32::MIN);
    view.tick(&link).map_err(|_| "tick")?;
    let PlayCommand::BarCast(CombatCommand::CastSelfOrigin(spell), fallback) =
        commands.try_recv()?
    else {
        return Err("expected a self-origin attempt with a fallback".into());
    };
    assert_eq!(spell, barrage_index);
    assert_eq!(
        outbox.resume_bar_cast(*fallback),
        Some(PlayCommand::Combat(CombatCommand::Cast(light_index)))
    );

    // A stored binding can be loaded in a world without 724. Both preview and activation skip it.
    lock(&link.mailbox).bar_actions.self_origin_selected = false;
    assert!(link.spell_slot_labels()[0].contains("Next 2/2: Light"));
    view.cast(NonZeroU32::MIN);
    view.tick(&link).map_err(|_| "tick")?;
    assert_eq!(
        commands.try_recv()?,
        PlayCommand::Combat(CombatCommand::Cast(light_index))
    );

    // Temporary spell unavailability is also respected.
    lock(&link.mailbox).bar_actions.self_origin_selected = true;
    let barrage = SpellCatalogEntry {
        available: false,
        ..barrage
    };
    outbox.spell_catalog_initialize(
        true,
        Some(encode_catalog(&[barrage, light]).map_err(|error| format!("{error:?}"))?),
    )?;
    view.cast(NonZeroU32::MIN);
    view.tick(&link).map_err(|_| "tick")?;
    assert_eq!(
        commands.try_recv()?,
        PlayCommand::Combat(CombatCommand::Cast(light_index))
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn opted_in_spell_cursor_hotkey_uses_position() -> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::{CombatCommand, PlayCommand};
    use crate::play::{BarGesture, SpellAim, mailbox::lock};
    use oteryn_client_runtime::world_interaction::{Selection, Target};
    use oteryn_session::{ActorPosition, SpellTargetPosition, spell_catalog::*};
    let (link, mut commands, outbox) = play_channel();
    let mut view = view()?;
    let spell = NonZeroU32::new(71).ok_or("spell index")?;
    for (name, words) in [
        ("Divine Barrage", "exori dir san"),
        ("Thousand Fist Blows", "exori mas amp pug"),
    ] {
        let entry = SpellCatalogEntry {
            cast_index: spell.get(),
            name: name.into(),
            words: words.into(),
            level: 1,
            mana: 1,
            mana_percent: false,
            soul: 0,
            learned: true,
            available: true,
            cooldown_groups: vec![],
            rune_item: None,
            needs_direction: None,
            target_or_direction: None,
        };
        outbox.spell_catalog_initialize(
            true,
            Some(encode_catalog(&[entry]).map_err(|error| format!("{error:?}"))?),
        )?;
        assert!(link.assign_spell_slot(0, Some(spell.get())));
        assert!(link.bar_gesture(BarGesture::Aim {
            slot: 0,
            aim: SpellAim::Cursor
        }));
        let position = ActorPosition {
            x: 99,
            y: 102,
            floor: 7,
        };
        lock(&link.mailbox).bar_actions.cursor = Some((
            Target::Position(position),
            Selection {
                position,
                binding: None,
            },
        ));
        view.cast(NonZeroU32::MIN);
        view.tick(&link).map_err(|_| "tick")?;
        assert_eq!(
            commands.try_recv()?,
            PlayCommand::Combat(CombatCommand::CastAt {
                spell,
                position: SpellTargetPosition {
                    x: position.x,
                    y: position.y,
                    floor: position.floor
                },
            })
        );
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}

/// "alana sio" without a name takes the speaker out of the house. The server wants the name, so
/// the typed words, the text key and the spell key name the own character.
#[test]
fn alana_sio_without_a_name_names_the_own_character() -> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::PlayCommand;
    use crate::play::{BarAction, SpellAim, mailbox::lock};
    use oteryn_client_runtime::chat::{ChatIntent, ChatSpeechMode};
    use oteryn_client_ui::chat::Mode;
    use oteryn_session::actor_spell_v2::decode_parameter_spell_cast_intent;
    use oteryn_session::spell_catalog::{SpellCatalogEntry, encode_catalog};
    let (link, mut commands, outbox) = play_channel();
    let mut view = view()?;
    link.party_own_character("Ari Stone");
    outbox.chat_initialize(true);
    let mut said = |link: &crate::play::PlayLink| {
        lock(&link.mailbox).chat.pending = false;
        std::iter::from_fn(|| commands.try_recv().ok()).find_map(|command| match command {
            PlayCommand::ChatPublic(ChatIntent::Say {
                mode: ChatSpeechMode::Say,
                text,
            }) => Some(text),
            _ => None,
        })
    };
    for (typed, sent) in [
        ("Alana Sio ", "alana sio \"Ari Stone\""),
        ("alana sio Bob", "alana sio Bob"),
        ("alana sio \"Bob Hill\"", "alana sio \"Bob Hill\""),
        ("alana", "alana"),
    ] {
        link.chat_text(typed.into());
        link.chat_request(Mode::Say, "");
        assert_eq!(said(&link).as_deref(), Some(sent));
    }
    assert!(link.assign_bar_action(
        0,
        BarAction::Text {
            text: "alana sio".into(),
            send_automatically: true,
        }
    ));
    view.cast(NonZeroU32::MIN);
    view.tick(&link).map_err(|_| "tick")?;
    assert_eq!(said(&link).as_deref(), Some("alana sio \"Ari Stone\""));

    let kick = SpellCatalogEntry {
        cast_index: 73,
        name: "Kick Player from House".into(),
        words: "alana sio".into(),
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
    };
    outbox.spell_catalog_initialize(
        true,
        Some(encode_catalog(std::slice::from_ref(&kick)).map_err(|error| format!("{error:?}"))?),
    )?;
    lock(&link.mailbox).bar_actions.parameters_selected = true;
    assert!(link.assign_bar_action(
        0,
        BarAction::Spell {
            name: kick.name,
            words: kick.words,
            aim: SpellAim::Target,
        }
    ));
    view.cast(NonZeroU32::MIN);
    view.tick(&link).map_err(|_| "tick")?;
    let cast = std::iter::from_fn(|| commands.try_recv().ok())
        .find_map(|command| match command {
            PlayCommand::Feature(command) => {
                decode_parameter_spell_cast_intent(&command.payload).ok()
            }
            _ => None,
        })
        .ok_or("no parameter cast")?;
    assert_eq!(cast.intent.spell.get(), 73);
    assert_eq!(cast.parameter.as_deref(), Some("Ari Stone"));
    Ok(())
}
