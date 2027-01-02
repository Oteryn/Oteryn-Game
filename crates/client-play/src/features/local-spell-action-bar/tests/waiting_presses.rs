//! What a press that waits for an item cooldown keeps from the moment it was given.
use super::*;
use crate::combat_input::{CombatCommand, PlayCommand};
use crate::play::feature_local_spell_action_bar::view::CursorPlace;
use crate::play::mailbox::lock;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn slot(slot: u32) -> Result<NonZeroU32, &'static str> {
    NonZeroU32::new(slot).ok_or("slot")
}

#[test]
fn a_waiting_press_keeps_the_tile_when_the_pointer_leaves_the_map() -> TestResult {
    for place in [CursorPlace::OffMap, CursorPlace::Own] {
        let (link, mut commands, outbox, mut view, original) = fixture()?;
        link.cast_spell_slot(slot(1)?);
        assert!(matches!(commands.try_recv()?, PlayCommand::Feature(_)));
        lock(&link.mailbox).bar_actions.cursor_place = place;
        outbox.bar_item_cooldowns_result(outbox.bar_action_scope(), &result(0)?);
        view.tick(&link).map_err(|_| "tick")?;
        assert!(
            matches!(commands.try_recv()?, PlayCommand::WorldContext(command)
                if command.target == Target::Position(original)),
            "{place:?}"
        );
        assert_eq!(lock(&link.mailbox).bar_actions.cursor_place, place);
    }
    Ok(())
}

#[test]
fn a_waiting_spell_is_not_replaced_by_the_one_dragged_onto_its_slot() -> TestResult {
    for dragged in [false, true] {
        let (link, mut commands, outbox, mut view, _) = fixture()?;
        let mut fields = vec![String::new(); 12];
        fields[1] = "72".into();
        fields[2] = "73".into();
        assert!(link.spell_bar_bind(&fields));
        link.cast_spell_slot(slot(1)?);
        link.cast_spell_slot(slot(2)?);
        if dragged {
            fields.swap(1, 2);
            assert!(link.spell_bar_bind(&fields));
        }
        assert!(matches!(commands.try_recv()?, PlayCommand::Feature(_)));
        outbox.bar_item_cooldowns_result(outbox.bar_action_scope(), &result(500)?);
        view.tick(&link).map_err(|_| "tick")?;
        let mut cast = Vec::new();
        while let Ok(command) = commands.try_recv() {
            if let PlayCommand::Combat(CombatCommand::Cast(spell)) = command {
                cast.push(spell.get());
            }
        }
        assert_eq!(cast, if dragged { vec![71] } else { vec![71, 72] });
    }
    Ok(())
}

/// A key read by the frame waits in the same line as the presses after it.
#[test]
fn a_registered_spell_key_keeps_its_place_and_its_spell() -> TestResult {
    for dragged in [false, true] {
        let (link, mut commands, outbox, mut view, _) = fixture()?;
        let mut fields = vec![String::new(); 12];
        fields[1] = "72".into();
        fields[2] = "73".into();
        assert!(link.spell_bar_bind(&fields));
        link.cast_spell_slot(slot(1)?);
        view.cast_now(&link, slot(2)?);
        link.cast_spell_slot(slot(3)?);
        if dragged {
            fields.swap(1, 2);
            assert!(link.spell_bar_bind(&fields));
        }
        assert!(matches!(commands.try_recv()?, PlayCommand::Feature(_)));
        assert!(commands.try_recv().is_err(), "a press overtook the first");
        outbox.bar_item_cooldowns_result(outbox.bar_action_scope(), &result(500)?);
        view.tick(&link).map_err(|_| "tick")?;
        let mut cast = Vec::new();
        while let Ok(command) = commands.try_recv() {
            if let PlayCommand::Combat(CombatCommand::Cast(spell)) = command {
                cast.push(spell.get());
            }
        }
        let expected = if dragged { vec![71] } else { vec![71, 72, 73] };
        assert_eq!(cast, expected);
    }
    Ok(())
}

/// The server takes one equip at a time: the second key waits for the answer to the first.
#[test]
fn two_waiting_equip_keys_both_equip() -> TestResult {
    let (link, mut commands, outbox, mut view, _) = fixture()?;
    {
        let mut mailbox = lock(&link.mailbox);
        mailbox.hotkey_equip.selected = true;
        mailbox.hotkey_equip.items = vec![3031, 3035];
    }
    for (index, definition) in [(1, 3031), (2, 3035)] {
        assert!(link.assign_bar_action(
            index,
            BarAction::Equip {
                definition: NonZeroU32::new(definition).ok_or("definition")?,
                upgrade_tier: 0,
            },
        ));
    }
    for index in 1..=3 {
        link.cast_spell_slot(slot(index)?);
    }
    assert!(matches!(commands.try_recv()?, PlayCommand::Feature(_)));
    outbox.bar_item_cooldowns_result(outbox.bar_action_scope(), &result(500)?);
    let equips = |commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>| {
        std::iter::from_fn(|| commands.try_recv().ok())
            .filter(|command| matches!(command, PlayCommand::ServerMechanic(_)))
            .count()
    };
    view.tick(&link).map_err(|_| "tick")?;
    assert_eq!(equips(&mut commands), 1);
    view.tick(&link).map_err(|_| "tick")?;
    assert_eq!(equips(&mut commands), 0, "the first has no answer yet");
    lock(&link.mailbox).hotkey_equip.pending = false;
    view.tick(&link).map_err(|_| "tick")?;
    assert_eq!(equips(&mut commands), 1, "the second key was lost");
    Ok(())
}

#[test]
fn an_unanswered_cooldown_read_keeps_the_presses_behind_it() -> TestResult {
    use crate::play::mailbox::logout::unsent::Fate;
    let (link, mut commands, _, mut view, _) = fixture()?;
    let mut fields = vec![String::new(); 12];
    fields[1] = "72".into();
    assert!(link.spell_bar_bind(&fields));
    link.cast_spell_slot(slot(1)?);
    link.cast_spell_slot(slot(2)?);
    let read = commands.try_recv()?;
    lock(&link.mailbox).settle_unsent(read, Fate::Unknown);
    assert!(!lock(&link.mailbox).spell_bar.feedback.is_empty());
    view.tick(&link).map_err(|_| "tick")?;
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::Combat(CombatCommand::Cast(spell)) if spell.get() == 72
    ));
    assert!(commands.try_recv().is_err(), "the read repeats itself");
    Ok(())
}

#[test]
fn a_spell_key_goes_out_before_the_hotkey_pressed_after_it() -> TestResult {
    let (link, mut commands, _, mut view, _) = fixture()?;
    let mut fields = vec![String::new(); 12];
    fields[1] = "72".into();
    assert!(link.spell_bar_bind(&fields));
    view.cast_now(&link, slot(2)?);
    link.request_combat(CombatCommand::Stop);
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::Combat(CombatCommand::Cast(spell)) if spell.get() == 72
    ));
    assert_eq!(
        commands.try_recv()?,
        PlayCommand::Combat(CombatCommand::Stop)
    );
    Ok(())
}

fn say(text: &str) -> BarAction {
    BarAction::Text {
        text: text.into(),
        send_automatically: true,
    }
}

/// A text that waited goes to the conversation open at the press, not to the one open now.
#[test]
fn a_waiting_text_reaches_the_conversation_of_its_press() -> TestResult {
    use oteryn_client_runtime::chat::ChatIntent;
    use oteryn_client_ui::chat::ChannelTab;
    let (link, mut commands, outbox, mut view, _) = fixture()?;
    outbox.chat_initialize(true);
    assert!(link.assign_bar_action(1, say("a secret")));
    let ada = Some(ChannelTab::Conversation("Ada".into()));
    lock(&link.mailbox).chat.console.current = ada;
    link.cast_spell_slot(slot(1)?);
    link.cast_spell_slot(slot(2)?);
    lock(&link.mailbox).chat.console.current = None;
    outbox.bar_item_cooldowns_result(outbox.bar_action_scope(), &result(500)?);
    view.tick(&link).map_err(|_| "tick")?;
    let said: Vec<_> = std::iter::from_fn(|| commands.try_recv().ok())
        .filter_map(|command| match command {
            PlayCommand::ChatPublic(intent) => Some(intent),
            _ => None,
        })
        .collect();
    assert!(
        matches!(&said[..], [ChatIntent::Private { recipient_name, text }]
            if recipient_name == "Ada" && text == "a secret"),
        "{said:?}"
    );
    assert_eq!(lock(&link.mailbox).chat.console.current, None);
    Ok(())
}

/// A press without an aim stays one while it waits, wherever the pointer goes meanwhile.
#[test]
fn a_waiting_multiaction_is_judged_by_the_pointer_of_its_press() -> TestResult {
    let (link, mut commands, outbox, mut view, _) = fixture()?;
    {
        let mut mailbox = lock(&link.mailbox);
        mailbox.hotkey_equip.selected = true;
        mailbox.hotkey_equip.pending = true;
        mailbox.hotkey_equip.items = vec![3031];
    }
    let spell = BarAction::Spell {
        name: "Fallback".into(),
        words: "fallback".into(),
        aim: SpellAim::Cursor,
    };
    let equip = BarAction::Equip {
        definition: NonZeroU32::new(3031).ok_or("definition")?,
        upgrade_tier: 0,
    };
    assert!(link.assign_bar_action(
        1,
        BarAction::Multi {
            actions: vec![spell, equip],
        },
    ));
    link.cast_spell_slot(slot(1)?);
    let over_map = lock(&link.mailbox).bar_actions.cursor.take();
    assert!(over_map.is_some());
    link.cast_spell_slot(slot(2)?);
    lock(&link.mailbox).bar_actions.cursor = over_map;
    outbox.bar_item_cooldowns_result(outbox.bar_action_scope(), &result(500)?);
    view.tick(&link).map_err(|_| "tick")?;
    while commands.try_recv().is_ok() {}
    lock(&link.mailbox).hotkey_equip.pending = false;
    view.tick(&link).map_err(|_| "tick")?;
    assert!(
        matches!(commands.try_recv()?, PlayCommand::ServerMechanic(_)),
        "the press was lost"
    );
    Ok(())
}

/// A text that follows a refused action is still said while the player writes a message.
#[test]
fn a_text_after_a_refused_action_goes_out_while_the_player_writes() -> TestResult {
    let (link, mut commands, outbox, _, _) = fixture()?;
    outbox.chat_initialize(true);
    outbox.player_typing_initialize(true);
    let spell = BarAction::Spell {
        name: "Fallback".into(),
        words: "fallback".into(),
        aim: SpellAim::Target,
    };
    assert!(link.assign_bar_action(
        1,
        BarAction::Multi {
            actions: vec![spell, say("Hello travellers")],
        },
    ));
    link.chat_text("my own".into());
    while commands.try_recv().is_ok() {}
    link.cast_spell_slot(slot(2)?);
    let PlayCommand::BarCast(_, fallback) = commands.try_recv()? else {
        return Err("the spell comes first".into());
    };
    assert!(matches!(
        outbox.resume_bar_cast(*fallback),
        Some(PlayCommand::ChatPublic(oteryn_client_runtime::chat::ChatIntent::Say { text, .. }))
            if text == "Hello travellers"
    ));
    assert_eq!(link.chat_panel().text, "my own");
    Ok(())
}
