//! Reading articles of the Compendium with the pointer, in the whole client.
use super::super::guide::{ArticlePage, page_text};
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, player_keys::button_captioned, scenario},
    ui::toolbar::grid::ControlButton,
};
use bevy::prelude::*;

fn body(app: &mut App) -> Option<(Entity, String)> {
    let world = app.world_mut();
    let page = world
        .query_filtered::<Entity, With<ArticlePage>>()
        .iter(world)
        .next()?;
    Some((page, page_text(app)))
}

/// What the player reads under the title of the open article.
fn article(client: &mut Client, title: &str) -> TestResult<String> {
    client.click_scrolled(title, |app| button_captioned(app, title))?;
    let heading = format!("{title}\n\n");
    client.wait(title, |app| {
        body(app).is_some_and(|(_, text)| text.starts_with(&heading))
    })?;
    let (_, place) = client.shown("the article", |app| body(app).map(|(entity, _)| entity))?;
    let (_, text) = body(&mut client.app).ok_or("the article vanished")?;
    let (_, read) = text.split_once(&heading).ok_or("no title")?;
    assert!(
        read.split_whitespace().count() > 5,
        "the article {title} is empty: {text:?}"
    );
    // Three lines of text at the least: the title and what is under it.
    assert!(
        place.height() > 3. * 11.,
        "{title} is laid out at {place:?}"
    );
    Ok(read.to_owned())
}

#[test]
fn a_clicked_compendium_article_shows_its_own_text() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |owner, _| {
                owner.settings.preferences.toolbar_order = Some(vec!["shell.notices".into()]);
                Ok(())
            })?;
            client.click("the Compendium button", |app| {
                let world = app.world_mut();
                world
                    .query::<(Entity, &ControlButton)>()
                    .iter(world)
                    .find_map(|(entity, button)| match button {
                        ControlButton::Grid(control) if control.id() == "shell.notices" => {
                            Some(entity)
                        }
                        _ => None,
                    })
            })?;
            let mut read = Vec::new();
            for (category, titles, elsewhere) in [
                (
                    "Major Updates",
                    [
                        ("", "Daily rewards"),
                        ("Summer Update", "Weapon Proficiency"),
                    ],
                    "Bug Reporting",
                ),
                (
                    "Support",
                    [("", "Support tickets"), ("", "Bug Reporting")],
                    "Weapon Proficiency",
                ),
            ] {
                client.click_scrolled(category, |app| button_captioned(app, category))?;
                client.wait("the articles of the category", |app| {
                    body(app).is_some_and(|(_, text)| text.starts_with(titles[0].1))
                })?;
                assert!(
                    button_captioned(&mut client.app, elsewhere).is_none(),
                    "an article of another category is listed under {category}"
                );
                for (heading, title) in titles {
                    if !heading.is_empty() {
                        client.click_scrolled(heading, |app| button_captioned(app, heading))?;
                    }
                    read.push(article(&mut client, title)?);
                }
            }
            read.sort();
            read.dedup();
            assert_eq!(read.len(), 4, "two articles share a text: {read:?}");

            client.click("Close", |app| button_captioned(app, "Close"))?;
            client.wait("the closed Compendium", |app| {
                button_captioned(app, "Support tickets").is_none()
            })?;
        }
        Ok(())
    })
}
