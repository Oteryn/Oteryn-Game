//! Every row of the HUD, Console, Game Window and Interface pages: a change moves this row
//! alone, is kept at once and is still there after a restart.
use super::super::metadata::{Editor, Page, Row, Value, rows};
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, options_page::named, scenario},
        owner::HostOwner,
    },
    play::{ReferencePreferences, SettingsState},
};
use bevy::ui::Checked;
use std::path::Path;

type Values = Vec<(&'static str, Value)>;

/// The value of every row of every page.
fn values(preferences: &ReferencePreferences) -> Values {
    Page::CATEGORIES
        .into_iter()
        .flatten()
        .flat_map(|page| rows(*page))
        .map(|row| (row.id, row.value(preferences)))
        .collect()
}

fn draft(client: &Client) -> TestResult<Values> {
    let owner = client.app.world().non_send::<HostOwner>();
    Ok(values(owner.preferences_draft().ok_or("no draft")?))
}

fn kept(client: &Client) -> Values {
    let owner = client.app.world().non_send::<HostOwner>();
    values(&owner.settings.preferences)
}

fn value(all: &[(&'static str, Value)], id: &str) -> TestResult<Value> {
    let found = all.iter().find(|(row, _)| *row == id);
    Ok(found.ok_or_else(|| format!("no row {id}"))?.1)
}

/// The rows that follow this one: the arcs need the circles, a size preset sets the sizes, and
/// the cursor of the operating system excludes the own ones.
fn followers(id: &str) -> &'static [&'static str] {
    match id {
        "hud.health_circle" => &[
            "hud.health_arc",
            "hud.mana_arc",
            "hud.experience_arc",
            "hud.skill_arc",
        ],
        "hud.arc_preset" | "hud.arc_size" => &[
            "hud.arc_preset",
            "hud.arc_size",
            "hud.arc_width",
            "hud.arc_height",
        ],
        "hud.arc_width" | "hud.arc_height" => &["hud.arc_preset"],
        "interface.animated_cursor" | "interface.large_cursor" => &["interface.system_cursor"],
        "interface.system_cursor" => &["interface.animated_cursor", "interface.large_cursor"],
        _ => &[],
    }
}

/// Turns the check box over, picks the next entry of the list or drags the slider to the side
/// with more room, and looks at every row of the draft.
fn change(client: &mut Client, row: Row) -> TestResult {
    let before = draft(client)?;
    let old = value(&before, row.id)?;
    match (row.editor, old) {
        (Editor::Check { .. }, _) => client.option_click(row.id)?,
        (Editor::Choice { values, .. }, Value::Choice(at)) => {
            client.option_click(row.id)?;
            client.option_click(&format!("{}.{}", row.id, (at + 1) % values.len()))?;
        }
        (Editor::Number { min, max, .. }, Value::Number(at)) => {
            let left = at > min.midpoint(max);
            client.option_slide(row.id, if left { 0.25 } else { -0.25 })?;
        }
        _ => return Err(format!("{} holds {old:?}", row.id).into()),
    }
    client.wait(row.id, |app| {
        let owner = app.world().non_send::<HostOwner>();
        owner
            .preferences_draft()
            .is_some_and(|draft| row.value(draft) != old)
    })?;
    for ((id, was), (_, now)) in before.iter().zip(&draft(client)?) {
        if was != now && *id != row.id && !followers(row.id).contains(id) {
            return Err(format!("{} changed {id} from {was:?} to {now:?}", row.id).into());
        }
    }
    Ok(())
}

/// A client started on the settings file, with this page of the options open.
fn started(settings: &Path, page: Page) -> TestResult<Client> {
    let mut client = Client::new(SIZES[1], |owner, _| {
        owner.settings = SettingsState::new(Some(settings.into()));
        Ok(())
    })?;
    client.open_options(&["options.advanced", "options.page.Interface"])?;
    if page != Page::Interface {
        client.option_click(&format!("options.page.{page:?}"))?;
    }
    Ok(client)
}

/// Changes every row of the page except the skipped ones; `last` would close the others.
fn page_survives(page: Page, last: &'static str, skipped: &'static [&'static str]) -> TestResult {
    scenario(move || {
        let folder = tempfile::tempdir()?;
        let settings = folder.path().join("preferences.json");
        let mut client = started(&settings, page)?;
        let old = kept(&client);
        let mut order: Vec<Row> = rows(page)
            .iter()
            .filter(|row| !skipped.contains(&row.id))
            .copied()
            .collect();
        order.sort_by_key(|row| row.id == last);
        for row in &order {
            change(&mut client, *row)?;
        }
        let new = draft(&client)?;
        assert_ne!(new, old, "no row changed");
        assert_eq!(kept(&client), new, "each change is kept at once");
        client.option_click("options.ok")?;
        client.wait("the settings saved", |app| {
            let owner = app.world().non_send::<HostOwner>();
            !owner.modal_active() && !owner.settings.preference_save_pending()
        })?;
        assert_eq!(kept(&client), new, "after OK");
        drop(client);

        let mut client = started(&settings, page)?;
        assert_eq!(kept(&client), new, "after the restart");
        for row in &order {
            let Value::Check(ticked) = value(&new, row.id)? else {
                continue;
            };
            client.wait(row.id, |app| {
                named(app, row.id)
                    .is_some_and(|check| app.world().get::<Checked>(check).is_some() == ticked)
            })?;
        }
        Ok(())
    })
}

#[test]
fn every_hud_row_changes_alone_and_survives_a_restart() -> TestResult {
    page_survives(Page::Hud, "hud.health_circle", &[])
}

#[test]
fn every_console_row_changes_alone_and_survives_a_restart() -> TestResult {
    page_survives(Page::Console, "", &[])
}

#[test]
fn every_game_window_row_changes_alone_and_survives_a_restart() -> TestResult {
    page_survives(Page::GameWindow, "", &[])
}

/// Without the row that hides the Options button and the scale of the window itself.
#[test]
fn every_interface_row_changes_alone_and_survives_a_restart() -> TestResult {
    let skipped = &["interface.top_menu", "interface.scale"];
    page_survives(Page::Interface, "", skipped)
}
