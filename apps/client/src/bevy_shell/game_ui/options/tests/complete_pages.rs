//! The rows that the original's pages have, their order and the two scales of the basic page.
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, one_to_one, options_page::named, scenario},
        owner::HostOwner,
    },
    play::ReferencePreferences,
};
use bevy::{input::ButtonState, prelude::*, ui::UiGlobalTransform};

const SCALE: &str = "interface.scale";

fn opened(size: [u32; 2], path: &[&str]) -> TestResult<Client> {
    let mut client = Client::new(size, |owner, _| {
        one_to_one(owner, size);
        Ok(())
    })?;
    client.open_options(path)?;
    Ok(client)
}

fn preferences(client: &Client) -> &ReferencePreferences {
    let owner = client.app.world().non_send::<HostOwner>();
    &owner.settings.preferences
}

/// The middle of the control, also where the page would have to scroll to it.
fn height(client: &mut Client, name: &str) -> TestResult<f32> {
    let control = named(&mut client.app, name).ok_or_else(|| format!("no {name}"))?;
    let place = client.app.world().get::<UiGlobalTransform>(control);
    Ok(place.ok_or("no place")?.translation.y)
}

#[test]
fn the_longer_pages_keep_the_order_of_the_original_with_our_rows_below() -> TestResult {
    const PAGES: [(&[&str], &[&str]); 5] = [
        (
            &["options.page.Interface", "options.page.GameWindow"],
            &[
                "game_window.values",
                "game_window.messages",
                "game_window.private_messages",
                "game_window.potion_messages",
                "game_window.own_spells",
                "game_window.other_spells",
                "game_window.hotkey_messages",
                "game_window.loot",
                "game_window.loot_highlight",
                "game_window.boosted_messages",
                "game_window.offline_training",
                "game_window.store_messages",
                "game_window.combat_frames",
                "game_window.pvp",
                "game_window.attack_animation",
                "game_window.banner",
                "game_window.target",
                "game_window.fit_viewport",
            ],
        ),
        (
            &["options.page.ActionBars"],
            &[
                "action_bars.show_hotkey",
                "action_bars.amounts",
                "action_bars.show_spell_parameters",
                "action_bars.graphical_cooldown",
                "action_bars.cooldown_numbers",
                "action_bars.tooltips",
                "action_bars.auto_insert",
                "action_bars.bottom_all",
                "action_bars.left_all",
                "action_bars.right_all",
                "action_bars.clear_bottom_1",
                "action_bars.visible",
            ],
        ),
        (
            &["options.page.Sound"],
            &[
                "sound.enabled",
                "sound.master",
                "sound.music",
                "sound.anthem",
                "sound.ambient",
                "sound.item",
                "ui_sound.eating",
                "ui_sound.move_item",
                "sound.event",
            ],
        ),
        (
            &["options.page.BattleSounds"],
            &[
                "battle_sound.own_volume",
                "battle_sound.own_spells",
                "battle_sound.own_weapons",
                "battle_sound.other_volume",
                "battle_sound.other_spells",
                "battle_sound.other_weapons",
                "battle_sound.creature_volume",
                "battle_sound.creature_noises",
                "battle_sound.creature_death",
                "battle_sound.creature_attacks",
                "battle_sound.creature_healing",
            ],
        ),
        (
            &["options.page.UiSounds"],
            &[
                "sound.ui",
                "ui_sound.interaction",
                "ui_sound.party",
                "ui_sound.vip",
                "ui_sound.chat",
                "ui_sound.local_chat",
                "ui_sound.private",
                "ui_sound.private_without_tab",
                "ui_sound.npc",
                "ui_sound.global",
                "ui_sound.party_messages",
                "ui_sound.guild",
                "ui_sound.raid",
                "ui_sound.system",
            ],
        ),
    ];
    scenario(|| {
        let mut client = opened(SIZES[1], &["options.advanced"])?;
        for (path, rows) in PAGES {
            for page in path {
                client.option_click(page)?;
            }
            let first = *rows.first().ok_or("a row")?;
            client.wait(first, |app| named(app, first).is_some())?;
            for _ in 0..3 {
                client.app.update();
            }
            let mut above = f32::MIN;
            for id in rows {
                let place = height(&mut client, id)?;
                assert!(place > above, "{id} at {place}, after {above}");
                above = place;
            }
        }
        Ok(())
    })
}

#[test]
fn each_group_of_battle_sounds_stands_under_its_own_heading() -> TestResult {
    scenario(|| {
        let mut client = opened(
            SIZES[1],
            &[
                "options.advanced",
                "options.page.Sound",
                "options.page.BattleSounds",
            ],
        )?;
        for _ in 0..3 {
            client.app.update();
        }
        for (heading, first) in [
            ("Own Sounds", "battle_sound.own_volume"),
            ("Sounds of Other Players", "battle_sound.other_volume"),
            ("Sounds of Creatures", "battle_sound.creature_volume"),
        ] {
            let world = client.app.world_mut();
            let title = world
                .query::<(&Text, &UiGlobalTransform)>()
                .iter(world)
                .find_map(|(text, place)| (text.0 == heading).then_some(place.translation.y))
                .ok_or(heading)?;
            let below = height(&mut client, first)? - title;
            assert!((10. ..30.).contains(&below), "{first}: {below}");
        }
        Ok(())
    })
}

#[test]
fn the_target_list_sets_the_frame_and_the_highlight() -> TestResult {
    scenario(|| {
        let mut client = opened(
            SIZES[1],
            &[
                "options.advanced",
                "options.page.Interface",
                "options.page.GameWindow",
            ],
        )?;
        for (entry, frame, highlight) in [
            (0, true, true),
            (2, false, true),
            (3, false, false),
            (1, true, false),
        ] {
            client.option_click("game_window.target")?;
            client.option_click(&format!("game_window.target.{entry}"))?;
            client.wait("the marks of the target", |app| {
                let owner = app.world().non_send::<HostOwner>();
                owner.play.as_ref().is_some_and(|play| {
                    let marks = play.view.preferences().game_window;
                    (marks.target_frame, marks.target_highlight) == (frame, highlight)
                })
            })?;
        }
        Ok(())
    })
}

#[test]
fn the_question_before_a_managed_move_has_its_box() -> TestResult {
    scenario(|| {
        let mut client = opened(SIZES[1], &["options.advanced", "options.page.Misc"])?;
        assert!(preferences(&client).gameplay.confirm_managed_move);
        client.option_click("gameplay.confirm_managed_move")?;
        client.wait("the box cleared", |app| {
            let owner = app.world().non_send::<HostOwner>();
            !owner.settings.preferences.gameplay.confirm_managed_move
        })
    })
}

/// The window would grow away from under the pointer, so the scale waits for the release. The
/// largest scale in the smallest window leaves all of the options window on the screen.
#[test]
fn the_interface_scale_of_the_basic_page_waits_for_the_release_and_keeps_the_window_in_reach()
-> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        client.open_options(&[])?;
        client.option_reach(SCALE, |app| named(app, SCALE))?;
        let (_, place) = client.shown(SCALE, |app| named(app, SCALE))?;
        let from = client.reach(SCALE, |app| named(app, SCALE))?;
        let before = client.app.world().resource::<UiScale>().0;
        client.button(ButtonState::Pressed)?;
        for step in 1..=4_u8 {
            let right = place.width() * 0.3 * f32::from(step);
            client.move_to((from + Vec2::new(right, 0.)).round())?;
        }
        for _ in 0..3 {
            client.app.update();
        }
        let draft = |client: &Client| {
            let owner = client.app.world().non_send::<HostOwner>();
            owner.preferences_draft().map(|draft| draft.interface_scale)
        };
        assert_eq!(draft(&client), Some(200));
        assert_eq!(preferences(&client).interface_scale, 100);
        assert_eq!(client.app.world().resource::<UiScale>().0, before);

        client.button(ButtonState::Released)?;
        client.wait("the larger interface", |app| {
            app.world().resource::<UiScale>().0 == before * 2.
        })?;
        assert_eq!(preferences(&client).interface_scale, 200);
        for name in ["options.ok", "options.apply", "options.cancel"] {
            client.shown(name, |app| named(app, name))?;
        }
        // The way back needs the same slider; then the window closes at the full scale.
        client.option_click("interface.scale.less")?;
        client.wait("one step smaller", |app| {
            let owner = app.world().non_send::<HostOwner>();
            owner.settings.preferences.interface_scale == 195
        })?;
        client.option_click("interface.scale.more")?;
        client.close_options()?;
        assert_eq!(preferences(&client).interface_scale, 200);
        Ok(())
    })
}

#[test]
fn the_map_scale_of_the_basic_page_moves_by_five() -> TestResult {
    const ZOOM: &str = "graphics.world_zoom";
    scenario(|| {
        let mut client = opened(SIZES[1], &[])?;
        assert_eq!(client.option_number(ZOOM)?, 100);
        for (step, percent) in [
            ("graphics.world_zoom.more", 105),
            ("graphics.world_zoom.less", 100),
            ("graphics.world_zoom.less", 95),
        ] {
            client.option_click(step)?;
            for _ in 0..3 {
                client.app.update();
            }
            assert_eq!(client.option_number(ZOOM)?, percent, "{step}");
        }
        client.option_slide(ZOOM, -0.33)?;
        let chosen = client.option_number(ZOOM)?;
        assert!(chosen > 95 && chosen % 5 == 0, "{chosen}");
        Ok(())
    })
}

#[test]
fn the_page_of_the_control_buttons_has_the_name_of_the_original() {
    use super::super::metadata::Page;
    assert_eq!(Page::Shortcuts.label(true), "Button Bar");
    assert_eq!(Page::Shortcuts.label(false), "Button Bar");
}
