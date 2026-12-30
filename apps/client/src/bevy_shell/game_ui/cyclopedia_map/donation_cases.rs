//! The amount a donation takes, the floors of the atlas and answers that are lost.
use super::*;
use bevy::text::TextEdit;

const DONATE: Control = Control::Explore(Intent::Donate);

/// The field of the amount.
fn field(app: &mut App) -> Option<Entity> {
    let amount = named(app, GOLD)?;
    let world = app.world_mut();
    let fields: Vec<Entity> = world
        .query_filtered::<Entity, With<EditableText>>()
        .iter(world)
        .collect();
    fields.into_iter().find(|field| {
        let mut above = Some(*field);
        while let Some(entity) = above {
            if entity == amount {
                return true;
            }
            above = world.get::<ChildOf>(entity).map(ChildOf::parent);
        }
        false
    })
}
fn typed(app: &mut App) -> String {
    field(app)
        .and_then(|field| app.world().get::<EditableText>(field))
        .map(|field| field.value().to_string())
        .unwrap_or_default()
}
/// Types the amount of a donation as the player does.
pub(super) fn gold(client: &mut Client, amount: &str) -> TestResult {
    client.option_type("gold", field, amount)
}
fn edit(client: &mut Client, change: impl FnOnce(&mut EditableText)) -> TestResult {
    let field = field(&mut client.app).ok_or("gold")?;
    let world = client.app.world_mut();
    let mut text = world.get_mut::<EditableText>(field).ok_or("gold text")?;
    change(&mut text);
    Ok(())
}

#[test]
fn cyclopedia_map_donate_waits_for_the_pending_paste_and_sends_the_pasted_gold() -> TestResult {
    use std::sync::{Arc, Mutex};
    scenario(|| {
        let mut client = tab(SIZES[0])?;
        gold(&mut client, "500")?;
        edit(&mut client, |text| {
            text.queue_edit(TextEdit::SelectAll);
            text.pending_paste = Some(bevy::clipboard::ClipboardRead::Pending(Arc::new(
                Mutex::new(None),
            )));
        })?;
        press(&mut client, DONATE)?;
        silent(&mut client, 5)?;
        // The clipboard answers.
        edit(&mut client, |text| {
            text.pending_paste = None;
            text.queue_edit(TextEdit::SelectAll);
            text.queue_edit(TextEdit::Insert("50".into()));
        })?;
        operation(&mut client, 4, 50)?;
        silent(&mut client, 5)
    })
}

#[test]
fn cyclopedia_map_donate_pressed_before_a_map_update_is_sent_after_the_redraw() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = tab(size)?;
            gold(&mut client, "500")?;
            press(&mut client, Control::Explore(Intent::Query))?;
            let query = operation(&mut client, 0, 0)?;
            // The server still answers the question before.
            press(&mut client, DONATE)?;
            silent(&mut client, 5)?;
            explore(&client, &query, &result(2, 0, Vec::new()))?;
            operation(&mut client, 4, 500)?;
            assert!(reads(&mut client.app, STATUS).contains("Points of interest: 2/7"));
            silent(&mut client, 5)?;
        }
        Ok(())
    })
}

/// Part of the character's gold is gone with the press, so only the approved amount may leave.
#[test]
fn a_waiting_donation_keeps_the_amount_that_was_approved() -> TestResult {
    scenario(|| {
        let mut client = tab(SIZES[0])?;
        gold(&mut client, "500")?;
        press(&mut client, Control::Explore(Intent::Query))?;
        let query = operation(&mut client, 0, 0)?;
        press(&mut client, DONATE)?;
        gold(&mut client, "50000")?;
        silent(&mut client, 5)?;
        explore(&client, &query, &result(2, 0, Vec::new()))?;
        operation(&mut client, 4, 500)?;
        silent(&mut client, 5)
    })
}

#[test]
fn cyclopedia_map_keeps_the_typed_donation_across_a_window_redraw() -> TestResult {
    scenario(|| {
        let mut client = tab(SIZES[0])?;
        gold(&mut client, "750")?;
        press(&mut client, Control::Explore(Intent::Query))?;
        operation(&mut client, 0, 0)?;
        assert!(client.link()?.cyclopedia_map_panel().pending);
        assert_eq!(typed(&mut client.app), "750");
        // Another language builds the whole window again.
        client.app.world_mut().resource_mut::<State>().language = Language::Pl;
        let before = named(&mut client.app, GOLD);
        client.wait("the new window", |app| {
            let now = named(app, GOLD);
            now.is_some() && now != before
        })?;
        assert_eq!(typed(&mut client.app), "750");
        Ok(())
    })
}

#[test]
fn cyclopedia_map_floor_controls_reach_every_region_atlas_floor() -> TestResult {
    use oteryn_client_runtime::cyclopedia_map::region_atlas;
    scenario(|| {
        for size in SIZES {
            let mut client = tab(size)?;
            press(&mut client, Control::Areas)?;
            let atlas = operation(&mut client, 5, 0)?;
            let area = |id, parent, name: &str| region_atlas::Area {
                id,
                parent,
                name: name.into(),
            };
            let run = |area, floor| region_atlas::Run {
                area,
                x: 100,
                end: 103,
                y: 100,
                floor,
            };
            let page = region_atlas::encode(&region_atlas::Page {
                next: None,
                areas: vec![
                    area(HARBOUR, 0, "Harbour"),
                    area(QUAYS, HARBOUR, "Quays"),
                    area(WAREHOUSE, HARBOUR, "Warehouse"),
                ],
                runs: vec![run(QUAYS, 7), run(WAREHOUSE, 6)],
            })
            .map_err(|error| format!("{error:?}"))?;
            answer(&client, &atlas, page);
            client.wait("the quays", |app| tints(app).len() == 1)?;
            let quays = tints(&mut client.app);
            for floor in (0..7).rev() {
                press(&mut client, Control::Floor(-1))?;
                assert_eq!(state(&client).floor, floor);
                let shown = tints(&mut client.app);
                assert_eq!(shown.len(), usize::from(floor == 6));
                assert!(shown != quays);
            }
            press(&mut client, Control::Floor(-1))?;
            assert_eq!(state(&client).floor, 0, "the highest floor");
            for floor in 1..=15 {
                press(&mut client, Control::Floor(1))?;
                assert_eq!(state(&client).floor, floor);
                assert_eq!(tints(&mut client.app) == quays, floor == 7);
            }
            press(&mut client, Control::Floor(1))?;
            assert_eq!(state(&client).floor, 15, "the deepest floor");
            silent(&mut client, 3)?;
        }
        Ok(())
    })
}

#[test]
fn cyclopedia_map_donate_preserves_pending_edits_when_the_snapshot_changes() -> TestResult {
    scenario(|| {
        let mut client = tab(SIZES[0])?;
        gold(&mut client, "75")?;
        client.option_reach("Donate", |app| control(app, DONATE))?;
        // The last digit is still on its way when Donate is pressed.
        edit(&mut client, |text| {
            text.queue_edit(TextEdit::TextEnd(false));
            text.queue_edit(TextEdit::Insert("0".into()));
        })?;
        let entity = control(&mut client.app, DONATE).ok_or("Donate")?;
        client.app.world_mut().trigger(Activate { entity });
        client.link()?.cyclopedia_map_edit(0, "1".into());
        operation(&mut client, 4, 750)?;
        assert_eq!(typed(&mut client.app), "750");
        silent(&mut client, 5)
    })
}

/// The field takes no letters, and an empty one donates nothing.
#[test]
fn rejected_gold_draft_does_not_donate() -> TestResult {
    scenario(|| {
        let mut client = tab(SIZES[0])?;
        gold(&mut client, "100")?;
        client.type_text(&[(KeyCode::KeyX, "é"), (KeyCode::KeyX, "x")])?;
        for _ in 0..3 {
            client.app.update();
        }
        assert_eq!(typed(&mut client.app), "100");
        for _ in 0..3 {
            client.key(KeyCode::Backspace, Key::Backspace, ButtonState::Pressed)?;
            client.key(KeyCode::Backspace, Key::Backspace, ButtonState::Released)?;
        }
        client.wait("the empty field", |app| typed(app).is_empty())?;
        let entity = control(&mut client.app, DONATE).ok_or("Donate")?;
        client.app.world_mut().trigger(Activate { entity });
        silent(&mut client, 5)?;
        client.wait("the reason", |app| {
            reads(app, NOTICE).contains("Enter donation gold (1-10000000)")
        })
    })
}

#[test]
fn next_floor_requests_selected_footprint() -> TestResult {
    scenario(|| {
        let mut client = tab(SIZES[0])?;
        harbour(&mut client, 7, [100, 100, 101, 100], &[QUAYS; 2])?;
        client.wait("the tint", |app| !tints(app).is_empty())?;
        press(&mut client, Control::Floor(-1))?;
        let above = atlas(&mut client, HARBOUR, 6, 0)?;
        // The area has nothing there.
        answer(&client, &above, tiles(HARBOUR, 6, [0; 4], &[])?);
        client.wait("the message", |app| {
            reads(app, NOTICE).contains("No mapped footprint on this floor")
                && tints(app).is_empty()
        })
    })
}

#[test]
fn map_donation_can_acquire_focus() -> TestResult {
    scenario(|| {
        let mut client = tab(SIZES[0])?;
        let field = field(&mut client.app).ok_or("gold")?;
        crate::bevy_shell::ui::assert_editor_acquires_focus(client.app.world_mut(), field);
        Ok(())
    })
}

#[test]
fn atlas_reconnect_partial_page_and_lost_donation_receipt_reconcile_once() -> TestResult {
    // audit row L12-224
    fn open() -> TestResult<(Client, FeatureCommand)> {
        let mut client = Client::new(SIZES[0], |_, outbox| {
            outbox.bevy_cyclopedia_map_selected();
            Ok(())
        })?;
        client.link()?.cyclopedia_atlas_open();
        let regions = atlas(&mut client, 0, 127, 0)?;
        Ok((client, regions))
    }
    scenario(|| {
        let (mut client, regions) = open()?;
        let partial = areas(0, 0, Some(1), &[(8, "Old geometry")])?;
        answer(&client, &regions, partial.clone());
        // The next page is asked for by itself, and the last one lets the donation go.
        let next = atlas(&mut client, 0, 127, 1)?;
        answer(
            &client,
            &next,
            areas(0, 1, None, &[(10, "Older geometry")])?,
        );
        let query = operation(&mut client, 0, 0)?;
        explore(&client, &query, &result(0, 0, Vec::new()))?;
        gold(&mut client, "50")?;
        press(&mut client, DONATE)?;
        operation(&mut client, 4, 50)?;

        let (mut again, reconnect) = open()?;
        assert_eq!(reconnect, regions);
        answer(
            &again,
            &reconnect,
            areas(0, 0, None, &[(9, "Reconnect geometry")])?,
        );
        // The answer of the lost session comes late.
        answer(&again, &regions, partial);
        let query = operation(&mut again, 0, 0)?;
        let progress = result(0, 0, Vec::new());
        explore(&again, &query, &progress)?;
        silent(&mut again, 5)?;
        let panel = again.link()?.cyclopedia_map_panel();
        assert_eq!(panel.geometry.next_areas, None);
        assert_eq!(panel.geometry.areas.len(), 1);
        assert_eq!(panel.geometry.areas[0].id, 9);
        assert_eq!(panel.map, Some(progress));
        assert!(!panel.pending && !panel.speed_pending);
        let options = named(&mut again.app, REGION)
            .and_then(|region| again.app.world().get::<Combo>(region))
            .map(|region| region.options.clone())
            .ok_or("regions")?;
        assert_eq!(options, ["All regions", "Reconnect geometry"]);
        silent(&mut client, 5)
    })
}
