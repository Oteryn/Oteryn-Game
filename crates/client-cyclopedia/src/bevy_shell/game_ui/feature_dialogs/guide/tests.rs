use super::*;
use crate::play::{PlayView, play_channel};
type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

fn guide_app() -> Result<App> {
    let (link, _, _) = play_channel();
    guide_of(link)
}

fn guide_of(link: crate::play::PlayLink) -> Result<App> {
    link.notices_set_open(true);
    let mut host = HostOwner::new(None)?;
    host.play = Some(crate::bevy_shell::owner::ActivePlay {
        view: PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    let mut app = App::new();
    app.insert_non_send(host)
        .insert_resource(Skins {
            buttons: source::ButtonImages {
                up: Handle::default(),
                down: Handle::default(),
            },
            checked: Handle::default(),
            unchecked: Handle::default(),
            frame: Handle::default(),
            inset: Handle::default(),
            font: Handle::default(),
        })
        .init_resource::<State>()
        .edit_schedule(Startup, |schedule| {
            schedule.set_executor(bevy::ecs::schedule::SingleThreadedExecutor::new());
        })
        .add_systems(Startup, super::super::notices::setup)
        .add_systems(Update, (project, project_tree).chain());
    app.update();
    for mut node in app
        .world_mut()
        .query_filtered::<&mut Node, With<super::super::notices::NoticeOverlay>>()
        .iter_mut(app.world_mut())
    {
        node.display = Display::Flex;
    }
    Ok(app)
}

/// The button with this caption.
fn button(app: &mut App, caption: &str) -> Result<Entity> {
    let world = app.world_mut();
    let buttons: Vec<_> = world
        .query_filtered::<(Entity, &Children), With<Browse>>()
        .iter(world)
        .filter(|(_, children)| {
            children.iter().any(|child| {
                world
                    .get::<Text>(child)
                    .is_some_and(|text| text.0 == caption)
            })
        })
        .map(|(entity, _)| entity)
        .collect();
    match buttons[..] {
        [button] => Ok(button),
        _ => Err(format!("{} buttons are called {caption}", buttons.len()).into()),
    }
}

fn press(app: &mut App, caption: &str) -> Result {
    let entity = button(app, caption)?;
    app.world_mut().trigger(Activate { entity });
    app.update();
    Ok(())
}

fn collect(world: &World, entity: Entity, lines: &mut Vec<String>) {
    if let Some(text) = world.get::<Text>(entity) {
        lines.push(text.0.clone());
    }
    for child in world.get::<Children>(entity).into_iter().flatten() {
        collect(world, *child, lines);
    }
}

fn read(app: &mut App) -> Result<Vec<String>> {
    let world = app.world_mut();
    let page = world
        .query_filtered::<Entity, With<ArticlePage>>()
        .single(world)?;
    let mut lines = Vec::new();
    collect(world, page, &mut lines);
    Ok(lines)
}

#[test]
fn the_articles_are_shown_in_the_players_language() -> Result {
    use oteryn_client_ui::localization::with_language;

    with_language(Language::Pl, || {
        let mut app = guide_app()?;
        for (category, title, begins) in [
            (
                "Przewodnik gracza",
                "Poruszanie się",
                "Użyj klawiszy strzałek",
            ),
            ("Funkcje klienta", "Edytor stroju", "Wybierz Strój"),
        ] {
            press(&mut app, category)?;
            let lines = read(&mut app)?;
            assert_eq!(lines[0], title);
            assert!(lines[1].starts_with(begins), "{lines:?}");
        }
        Ok(())
    })
}

#[test]
fn categories_open_their_first_article_and_the_support_destination() -> Result {
    let mut app = guide_app()?;
    assert_eq!(read(&mut app)?[0], "Daily rewards");
    for (category, article) in [
        ("Player Guide", "Movement"),
        ("Client Features", "Outfit editor"),
        ("Useful Info", "Event calendar"),
        ("Major Updates", "Daily rewards"),
        ("Support", "Support tickets"),
    ] {
        press(&mut app, category)?;
        assert_eq!(read(&mut app)?[0], article);
        let chosen = button(&mut app, article)?;
        assert!(app.world().get::<Checked>(chosen).is_some(), "{article}");
        let chosen = button(&mut app, category)?;
        assert!(app.world().get::<Checked>(chosen).is_some(), "{category}");
    }
    press(&mut app, "Open support tickets")?;
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .login
            .form
            .message()
            .contains("connection settings")
    );
    let folder = tempfile::tempdir()?;
    let origin = "https://support.example.test";
    let mut config = crate::reentry::Reentry::device_test_config(folder.path().into(), origin)?;
    let (sent, received) = std::sync::mpsc::channel();
    config.open_browser = std::sync::Arc::new(move |uri| sent.send(uri.to_owned()).is_ok());
    assert!(
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .configure_test_web_link(config)
    );
    // In play the page is that of the Platform the player signed in to.
    app.world_mut().non_send_mut::<HostOwner>().phase = crate::bevy_shell::owner::Phase::Playing;
    press(&mut app, "Open support tickets")?;
    let destination = received.recv_timeout(std::time::Duration::from_secs(3))?;
    assert!(
        destination.starts_with(origin) && destination.ends_with("/support/tickets"),
        "{destination}"
    );
    Ok(())
}

#[test]
fn a_group_heading_opens_and_closes_its_articles() -> Result {
    let mut app = guide_app()?;
    press(&mut app, "Player Guide")?;
    let shown = |app: &mut App, caption: &str| -> Result<bool> {
        let row = button(app, caption)?;
        let node = app.world().get::<Node>(row).ok_or("node")?;
        Ok(node.display != Display::None)
    };
    assert!(shown(&mut app, "Movement")?);
    assert!(!shown(&mut app, "Combat")?);
    press(&mut app, "Fighting")?;
    assert!(shown(&mut app, "Combat")? && shown(&mut app, "Movement")?);
    assert!(read(&mut app)?[1].contains("balanced or defensive"));
    press(&mut app, "Fighting")?;
    assert!(!shown(&mut app, "Combat")?);
    // Closing a heading leaves the text that is being read.
    assert_eq!(read(&mut app)?[0], "Combat");
    Ok(())
}

#[test]
fn another_article_starts_at_its_top_and_another_session_at_the_first_article() -> Result {
    let mut app = guide_app()?;
    press(&mut app, "Useful Info")?;
    let world = app.world_mut();
    let page = world
        .query_filtered::<Entity, With<ArticlePage>>()
        .single(world)?;
    world.get_mut::<ScrollPosition>(page).ok_or("scroll")?.0.y = 90.;
    app.update();
    let scrolled = |app: &App| app.world().get::<ScrollPosition>(page).map(|at| at.0.y);
    assert_eq!(scrolled(&app), Some(90.));
    press(&mut app, "The Store")?;
    assert_eq!(scrolled(&app), Some(0.));

    let mut state = app.world_mut().resource_mut::<State>();
    let generation = state.generation;
    state.session(generation);
    assert_eq!(state.category, 3);
    state.session(generation + 1);
    assert_eq!(state.category, 0);
    assert_eq!(state.article, Some(0));
    Ok(())
}

#[test]
fn an_unread_article_is_marked_new_until_the_server_kept_it_as_read() -> Result {
    use crate::combat_input::PlayCommand;
    let (link, mut commands, outbox) = play_channel();
    // The server opened the article about movement and the one about fighting.
    outbox.bevy_guide_progress(0b11, 0);
    let mut app = guide_of(link)?;
    // The window asked when it opened; this is the answer.
    outbox.bevy_guide_progress(0b11, 0);
    while commands.try_recv().is_ok() {}
    let mut asked = || match commands.try_recv() {
        Ok(PlayCommand::Feature(command)) => Ok(command.payload),
        _ => Err("no reading request"),
    };
    // A category opens on its first article.
    press(&mut app, "Player Guide")?;
    button(&mut app, "New · Movement")?;
    button(&mut app, "Vocations")?;
    assert_eq!(asked()?, [137, 0, 0b01]);
    outbox.bevy_guide_progress(0b11, 0b01);
    app.update();
    button(&mut app, "Movement")?;
    button(&mut app, "New · Combat")?;
    press(&mut app, "Fighting")?;
    assert_eq!(asked()?, [137, 0, 0b10]);
    Ok(())
}
