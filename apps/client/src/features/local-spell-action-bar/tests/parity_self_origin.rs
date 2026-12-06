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
