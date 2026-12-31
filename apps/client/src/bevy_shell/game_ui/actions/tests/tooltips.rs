//! The tooltip beside the pointer over a slot, over the whole client.
use super::player_assignment::{backpack, show_bar, spells};
use super::*;
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, scenario},
    hints::shown_text,
};
use std::time::{Duration, Instant};

/// Slot 1 uses a carried item, slot 2 casts Haste and slot 3 is empty.
fn client() -> TestResult<Client> {
    Client::new(SIZES[0], |owner, outbox| {
        backpack(owner, outbox)?;
        spells(outbox)?;
        let link = show_bar(owner)?;
        assert!(link.assign_bar_action(
            0,
            crate::play::BarAction::Use {
                definition: 43.try_into()?,
                sub_type: None,
                mode: crate::play::ItemUseMode::SelfActor,
            }
        ));
        assert!(link.assign_spell_slot(1, Some(72)));
        Ok(())
    })
}

/// OTClient `setupButtonTooltip`.
#[test]
fn a_slot_tooltip_beside_the_pointer_names_the_action_and_the_key() -> TestResult {
    scenario(|| {
        let mut client = client()?;
        let item = client.tooltip_of("slot 1", |app| slot(app, 0).ok())?;
        assert!(
            item.starts_with(
                "Action Button 1.01\n\n       Action:  Use Object 43 on Yourself\n    Amount:  1"
            ),
            "{item}"
        );
        assert!(item.ends_with("   Hotkeys:  F1"), "{item}");
        let spell = client.tooltip_of("slot 2", |app| slot(app, 1).ok())?;
        assert!(
            spell.contains("Action:  Cast Haste\n   Formula:  utani hur\n         Mana:  20"),
            "{spell}"
        );
        assert!(spell.ends_with("   Hotkeys:  F2"), "{spell}");
        let empty = client.tooltip_of("slot 3", |app| slot(app, 2).ok())?;
        assert!(
            empty.starts_with("Action Button 1.03\n\nAction:  None\nHotkeys:  "),
            "{empty}"
        );
        Ok(())
    })
}

fn switch(client: &mut Client, change: impl FnOnce(&mut crate::play::ReferencePreferences)) {
    let mut owner = client.app.world_mut().non_send_mut::<HostOwner>();
    change(&mut owner.settings.preferences);
}

#[test]
fn disabled_bar_tooltips_hide_object_hint() -> TestResult {
    scenario(|| {
        for global in [false, true] {
            let mut client = client()?;
            switch(&mut client, |prefs| {
                prefs.tooltip_delay_ms = 0;
                if global {
                    prefs.tooltips_enabled = false;
                } else {
                    prefs.action_bar.tooltips = false;
                }
            });
            client.reach("slot 1", |app| slot(app, 0).ok())?;
            for _ in 0..3 {
                client.app.update();
                assert_eq!(shown_text(&mut client.app), None, "global option {global}");
            }
        }
        Ok(())
    })
}

#[test]
fn action_hint_obeys_the_tooltip_delay() -> TestResult {
    scenario(|| {
        let mut client = client()?;
        switch(&mut client, |prefs| prefs.tooltip_delay_ms = 300);
        client.reach("slot 3", |app| slot(app, 2).ok())?;
        let start = Instant::now();
        client.reach("slot 1", |app| slot(app, 0).ok())?;
        client.wait("the tooltip", |app| {
            shown_text(app).is_some_and(|text| text.contains("1.01"))
        })?;
        assert!(start.elapsed() >= Duration::from_millis(300));
        Ok(())
    })
}
