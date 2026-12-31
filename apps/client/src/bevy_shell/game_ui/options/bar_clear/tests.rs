use super::*;
use crate::bevy_shell::owner::ActivePlay;
use crate::play::{BarAction, PlayView, play_channel};
type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn clear_buttons_empty_only_the_chosen_bar_of_each_side() -> TestResult {
    for (side, rows) in [
        ("bottom", [0, 3, 4]),
        ("left", [1, 5, 6]),
        ("right", [2, 7, 8]),
    ] {
        for (number, target) in rows.into_iter().enumerate() {
            let mut app = super::super::tests::app(Page::ActionBars, None)?;
            let (link, _, outbox) = play_channel();
            use oteryn_session::spell_catalog::{SpellCatalogEntry, encode_catalog};
            let catalogue = encode_catalog(&[SpellCatalogEntry {
                cast_index: 71,
                name: "Archived healing".into(),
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
            .map_err(|error| format!("{error:?}"))?;
            crate::play::feature_0287_actor_spell_catalog::protocol::bevy_catalog_fixture(
                &outbox, catalogue,
            )?;
            let text = |slot: usize| BarAction::Text {
                text: format!("{side} {slot}"),
                send_automatically: false,
            };
            let filled: Vec<usize> = (0..9).map(|row| row * ROW_SLOTS + 1).collect();
            for &slot in &filled {
                assert!(link.assign_bar_action(slot, text(slot)));
            }
            {
                let mut owner = app.world_mut().non_send_mut::<HostOwner>();
                let view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
                owner.cancel();
                owner.settings.sync_bar_actions(&link);
                for row in 0..9 {
                    assert!(link.assign_spell_slot(row * ROW_SLOTS, Some(71)));
                }
                owner.settings.sync_archive_bindings(&link);
                for row in 0..9 {
                    assert!(link.spell_slot_labels()[row * ROW_SLOTS].contains("Archived healing"));
                }
                owner.open_graphics();
                owner.play = Some(ActivePlay { view, link });
            }
            app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
                .init_asset::<Image>()
                .init_asset::<Font>()
                .add_systems(
                    Startup,
                    (
                        crate::bevy_shell::ui::setup,
                        |mut commands: Commands, skins: Res<Skins>| {
                            let root = commands.spawn(Node::default()).id();
                            build(&mut commands, root, &skins);
                        },
                    )
                        .chain(),
                );
            app.update();
            let name = format!("action_bars.clear_{side}_{}", number + 1);
            let button = app
                .world_mut()
                .query::<(Entity, &Name)>()
                .iter(app.world())
                .find_map(|(entity, label)| (label.as_str() == name).then_some(entity))
                .ok_or("Clear Bar button")?;
            app.world_mut().trigger(Activate { entity: button });
            app.world_mut().non_send_mut::<HostOwner>().poll([800, 600]);
            // The page's own system takes the edit to the live bars.
            let untouched = app
                .world()
                .non_send::<HostOwner>()
                .play
                .as_ref()
                .ok_or("play")?
                .link
                .spell_slot_labels();
            assert!(untouched[target * ROW_SLOTS].contains("Archived healing"));
            assert!(untouched[target * ROW_SLOTS + 1].contains(side));
            let ok = app.world_mut().spawn(Control::Ok).observe(activate).id();
            app.world_mut().trigger(Activate { entity: ok });
            app.world_mut().non_send_mut::<HostOwner>().poll([800, 600]);
            let labels = app
                .world()
                .non_send::<HostOwner>()
                .play
                .as_ref()
                .ok_or("play")?
                .link
                .spell_slot_labels();
            let left: Vec<usize> = filled
                .iter()
                .copied()
                .filter(|&slot| labels[slot].contains(&format!("{side} {slot}")))
                .collect();
            let expected: Vec<usize> = filled
                .iter()
                .copied()
                .filter(|slot| slot / ROW_SLOTS != target)
                .collect();
            assert_eq!(left, expected, "{side} clears only row {target}");
            for row in 0..9 {
                assert_eq!(
                    labels[row * ROW_SLOTS].contains("Archived healing"),
                    row != target,
                    "{side} archived spell in row {row}"
                );
            }
        }
    }
    Ok(())
}

/// `resetActionBars` of OTClient's `game_actionbar.lua`.
#[test]
fn one_button_empties_every_bar() -> TestResult {
    let mut app = super::super::tests::app(Page::ActionBars, None)?;
    let (link, _commands, _outbox) = play_channel();
    for row in 0..9 {
        assert!(link.assign_bar_action(
            row * ROW_SLOTS + 1,
            BarAction::Text {
                text: format!("bar {row}"),
                send_automatically: false,
            },
        ));
    }
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
        owner.cancel();
        owner.settings.sync_bar_actions(&link);
        owner.open_graphics();
        owner.play = Some(ActivePlay { view, link });
    }
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .add_systems(
            Startup,
            (
                crate::bevy_shell::ui::setup,
                |mut commands: Commands, skins: Res<Skins>| {
                    let root = commands.spawn(Node::default()).id();
                    build(&mut commands, root, &skins);
                },
            )
                .chain(),
        );
    app.update();
    let button = app
        .world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(entity, label)| (label.as_str() == "action_bars.clear_all").then_some(entity))
        .ok_or("Clear All button")?;
    let actions = |app: &App| {
        app.world()
            .non_send::<HostOwner>()
            .preferences_draft()
            .map(|draft| draft.bar_actions.0.len())
    };
    assert_eq!(actions(&app), Some(9));
    app.world_mut().trigger(Activate { entity: button });
    assert_eq!(actions(&app), Some(0));
    Ok(())
}
