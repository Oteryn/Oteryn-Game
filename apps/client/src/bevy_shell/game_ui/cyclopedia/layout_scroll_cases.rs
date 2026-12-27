//! Footer fit, scroll memory and short history pages.
use super::*;
use crate::bevy_shell::game_ui::install::{RememberScroll, install_scroll_memory};

fn scroll_fixture() -> Result<Fixture, Box<dyn std::error::Error>> {
    fixture_with(install_scroll_memory)
}

fn viewport(app: &mut App, strip: bool) -> Result<Entity, Box<dyn std::error::Error>> {
    app.world_mut()
        .query::<(Entity, &Node, &ScrollPosition, Option<&Name>)>()
        .iter(app.world())
        .find_map(|(entity, node, _, name)| {
            let found = if strip {
                name.is_some_and(|name| name.as_str() == "cyclopedia.tabs")
            } else {
                node.overflow == Overflow::scroll()
            };
            found.then_some(entity)
        })
        .ok_or_else(|| "viewport".into())
}

fn switch(app: &mut App, outbox: &Outbox, tab: Tab) -> TestResult {
    response(outbox, vec![]);
    app.update();
    click(app, Kind::Tab(tab))
}

#[test]
fn footer_buttons_wrap_inside_the_window() -> TestResult {
    let (mut app, _commands, _outbox) = fixture()?;
    let close = app
        .world_mut()
        .query::<(Entity, &Control)>()
        .iter(app.world())
        .find_map(|(entity, control)| (control.kind == Kind::Close).then_some(entity))
        .ok_or("close")?;
    let footer = app.world().get::<ChildOf>(close).ok_or("footer")?.parent();
    let node = app.world().get::<Node>(footer).ok_or("footer node")?;
    assert_eq!(node.flex_wrap, FlexWrap::Wrap);
    Ok(())
}

#[test]
fn character_tabs_fit_three_rows_without_a_wider_active_button() -> TestResult {
    let (mut app, _, outbox) = scroll_fixture()?;
    switch(&mut app, &outbox, Tab::Badges)?;
    let tabs = viewport(&mut app, true)?;
    let world = app.world_mut();
    let node = world.get::<Node>(tabs).ok_or("tabs")?;
    assert_eq!(
        node.grid_template_columns,
        vec![RepeatedGridTrack::flex(5, 1.)]
    );
    assert_eq!(node.height, Val::Auto);
    let mut choices = Vec::new();
    for (parent, control, node) in world.query::<(&ChildOf, &Control, &Node)>().iter(world) {
        if parent.parent() == tabs {
            assert_eq!(node.width, percent(100.));
            if let Kind::Tab(tab) = control.kind {
                choices.push(tab);
            }
        }
    }
    assert!(Tab::ALL.iter().all(|tab| choices.contains(tab)));
    assert!(choices.len() <= 15);
    Ok(())
}

#[test]
fn tab_strip_keeps_its_offset_across_a_rebuild() -> TestResult {
    let (mut app, _commands, outbox) = scroll_fixture()?;
    let strip = viewport(&mut app, true)?;
    app.world_mut()
        .get_mut::<ScrollPosition>(strip)
        .ok_or("strip position")?
        .x = 120.;
    switch(&mut app, &outbox, Tab::Badges)?;
    let strip = viewport(&mut app, true)?;
    assert_eq!(
        app.world()
            .get::<ScrollPosition>(strip)
            .ok_or("strip position")?
            .x,
        120.
    );
    Ok(())
}

#[test]
fn another_tab_starts_at_the_top_and_returning_restores_the_offset() -> TestResult {
    let (mut app, _commands, outbox) = scroll_fixture()?;
    let rows = viewport(&mut app, false)?;
    assert!(app.world().get::<RememberScroll>(rows).is_some());
    app.world_mut()
        .get_mut::<ScrollPosition>(rows)
        .ok_or("rows position")?
        .y = 90.;
    switch(&mut app, &outbox, Tab::Badges)?;
    let rows = viewport(&mut app, false)?;
    assert_eq!(
        app.world()
            .get::<ScrollPosition>(rows)
            .ok_or("rows position")?
            .y,
        0.
    );
    switch(&mut app, &outbox, Tab::General)?;
    let rows = viewport(&mut app, false)?;
    assert_eq!(
        app.world()
            .get::<ScrollPosition>(rows)
            .ok_or("rows position")?
            .y,
        90.
    );
    Ok(())
}

#[test]
fn short_history_page_offers_no_next_page() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    app.update();
    click(
        &mut app,
        Kind::Tab(Tab::Character(CharacterTab::RecentDeaths)),
    )?;
    command(&outbox, &mut commands)?;
    response(
        &outbox,
        TabView::RecentDeaths(vec![(1234, "only one".into())])
            .encode_extended(&TabExtension {
                vocation_id: None,
                deaths: Some(vec![DeathDetails {
                    level: 80,
                    killer: "Rat".into(),
                    most_damage: "Rat".into(),
                    unjustified: false,
                }]),
            })
            .map_err(|error| format!("{error:?}"))?,
    );
    app.update();
    assert!(texts(&mut app).iter().any(|text| text.contains("only one")));
    click(&mut app, Kind::Next)?;
    assert!(
        command(&outbox, &mut commands).is_err(),
        "asked for a page past the end"
    );
    Ok(())
}

#[test]
fn holdings_search_limits_its_length() -> TestResult {
    let (mut app, _commands, outbox) = fixture()?;
    switch(&mut app, &outbox, Tab::Items)?;
    let editor = app
        .world_mut()
        .query_filtered::<&bevy::text::EditableText, With<cyclopedia::HoldingsSearch>>()
        .single(app.world())?;
    assert_eq!(
        editor.max_characters,
        Some(oteryn_client_runtime::cyclopedia_character::items::filtered::MAX_SEARCH_BYTES)
    );
    Ok(())
}

#[test]
fn refresh_keeps_the_shown_gallery_page() -> TestResult {
    use oteryn_client_runtime::cyclopedia_character::gallery;
    let (mut app, mut commands, outbox) = fixture()?;
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    app.update();
    click(
        &mut app,
        Kind::Tab(Tab::Character(CharacterTab::Appearances)),
    )?;
    for offset in [0, 24] {
        if offset != 0 {
            click(&mut app, Kind::Next)?;
        }
        assert_eq!(
            command(&outbox, &mut commands)?.payload,
            gallery::request(offset)
        );
        let page = gallery::Page {
            offset,
            total: 100,
            entries: (0..gallery::PAGE_SIZE)
                .map(|index| gallery::Entry {
                    kind: gallery::Kind::Outfit,
                    key: format!("shown-{offset}-{index}"),
                    look_type: (128 + index) as u32,
                })
                .collect(),
        };
        response(
            &outbox,
            page.encode().map_err(|error| format!("{error:?}"))?,
        );
        app.update();
    }
    click(&mut app, Kind::Refresh)?;
    assert_eq!(
        command(&outbox, &mut commands)?.payload,
        gallery::request(24)
    );
    Ok(())
}

#[test]
fn a_holdings_search_over_the_byte_limit_explains_itself() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    outbox.bevy_holdings_initialize();
    app.update();
    click(&mut app, Kind::Tab(Tab::Items))?;
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    app.update();
    let world = app.world_mut();
    world
        .query_filtered::<&mut bevy::text::EditableText, With<cyclopedia::HoldingsSearch>>()
        .single_mut(world)?
        .editor_mut()
        .set_text(&"é".repeat(60));
    click(&mut app, Kind::HoldingsFilter)?;
    app.update();
    assert!(
        texts(&mut app)
            .iter()
            .any(|text| text == "Search text is too long")
    );
    Ok(())
}
