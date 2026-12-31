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
