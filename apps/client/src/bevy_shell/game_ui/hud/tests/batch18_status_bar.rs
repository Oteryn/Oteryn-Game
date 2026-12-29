//! Every style of the status bar, picked in the Options window while the server hurts the player.
use super::super::top_bar::BarFill;
use super::*;
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, options_page::named, scenario},
    game_ui::{GameRegions, live_client_tests::Live},
};
use oteryn_session::test_support::wire::{DomainSnapshot, actor_spell, item_view};

/// The Options window opens again on the page that it was closed on.
const PAGE: [&str; 3] = [
    "options.advanced",
    "options.page.Interface",
    "options.page.Hud",
];

fn vitals(health: u32, mana: u32) -> TestResult<Vec<u8>> {
    actor_spell::encode_actor_vitals(&ActorVitals {
        health,
        max_health: 200,
        mana,
        max_mana: 40,
        ..default()
    })
    .map_err(|error| format!("{error:?}").into())
}

/// The number and the filled part of the health bar and then of the mana bar.
fn bars(app: &mut App) -> Vec<(String, Val)> {
    let Some(line) = named(app, "Status bar vitals") else {
        return Vec::new();
    };
    let world = app.world();
    let children = |entity: Entity| {
        world
            .get::<Children>(entity)
            .into_iter()
            .flat_map(|children| children.iter())
    };
    children(line)
        .filter_map(|track| {
            let text = children(track).find_map(|child| world.get::<Text>(child))?;
            let fill = children(track).find(|child| world.get::<BarFill>(*child).is_some())?;
            Some((text.0.clone(), world.get::<Node>(fill)?.width))
        })
        .collect()
}

fn reads(client: &mut Client, style: &str, [health, mana]: [u8; 2]) -> TestResult {
    let expected = vec![
        (
            format!("{}/200", u32::from(health) * 2),
            percent(f32::from(health)),
        ),
        (
            format!("{}/40", u32::from(mana) * 2 / 5),
            percent(f32::from(mana)),
        ),
    ];
    client
        .wait("the new vitals", |app| bars(app) == expected)
        .map_err(|error| {
            let shown = bars(&mut client.app);
            format!("{style}: {error}; {shown:?}, not {expected:?}").into()
        })
}

/// The places of the status bar and of the map.
fn places(client: &mut Client) -> TestResult<[Rect; 2]> {
    let (_, bar) = client.shown("the status bar", |app| named(app, "Status bar"))?;
    let (_, map) = client.shown("the map", |app| {
        Some(app.world().resource::<GameRegions>().world)
    })?;
    Ok([bar, map])
}

#[test]
fn every_status_bar_style_shows_the_current_vitals_beside_the_map() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let full = vitals(200, 40)?;
            let inventory =
                item_view::encode_character_inventory(&item_view::CharacterInventory::default())
                    .map_err(|error| format!("{error:?}"))?;
            let container = item_view::encode_open_container(&item_view::OpenContainer::default())
                .map_err(|error| format!("{error:?}"))?;
            let domains =
                [(3, &full), (9, &inventory), (11, &container)].map(|(domain_id, payload)| {
                    DomainSnapshot {
                        domain_id,
                        revision: 1,
                        snapshot_type: 1,
                        payload,
                    }
                });
            let mut live = Live::new(size, &[4, 6, 15], &domains)?;
            reads(&mut live.client, "at first", [100, 100])?;
            live.client.open_options(&PAGE)?;
            live.client.close_options()?;
            // Percent of the full health and mana after each change of the style.
            for (revision, (style, percents)) in (1_u64..).zip([
                ("hud.status_bar_style.1", [25_u8, 75_u8]),
                ("hud.status_bar_style.2", [50, 50]),
                ("hud.status_bar_style.3", [75, 25]),
                ("hud.status_bar_style.0", [25, 75]),
            ]) {
                live.client.open_options(&["hud.status_bar_style", style])?;
                live.client.close_options()?;
                let [health, mana] = percents.map(u32::from);
                live.server.push(
                    actor_spell::STATE_DOMAIN_ACTOR_VITALS,
                    revision,
                    actor_spell::DELTA_TYPE_ACTOR_VITALS_V1,
                    &vitals(health * 2, mana * 2 / 5)?,
                )?;
                reads(&mut live.client, style, percents)?;
                let [bar, map] = places(&mut live.client)?;
                assert!(
                    bar.max.y <= map.min.y + 1.,
                    "{size:?}, {style}: the bar {bar:?} covers the map {map:?}"
                );
            }

            live.client.open_options(&["hud.status_bar_bottom"])?;
            live.client.close_options()?;
            let [bar, map] = places(&mut live.client)?;
            assert!(
                bar.min.y >= map.max.y - 1.,
                "{size:?}: the bar {bar:?} is not below the map {map:?}"
            );
        }
        Ok(())
    })
}
