//! The prey window layout and its confirmation.
use super::*;

#[test]
fn prey_toolbar_centres_three_cards_and_refreshes_once() -> TestResult {
    use crate::bevy_shell::ui::{Control, toolbar::open_toolbar};
    let (mut app, mut commands) = fixture()?;
    let frame = named(&mut app, "prey.frame")?;
    let geometry = app.world().get::<Node>(frame).ok_or("frame")?;
    assert_eq!((geometry.width, geometry.height), (px(698.), px(522.)));
    let overlay = app.world().resource::<State>().root.ok_or("layer")?;
    let node = app.world().get::<Node>(overlay).ok_or("overlay")?;
    assert_eq!(node.justify_content, JustifyContent::Center);
    assert_eq!(node.align_items, AlignItems::Center);
    let mut row = None;
    for id in 1..=3 {
        let card = named(&mut app, &format!("prey.slot.{id}"))?;
        let parent = app
            .world()
            .get::<ChildOf>(card)
            .ok_or("card parent")?
            .parent();
        assert_eq!(*row.get_or_insert(parent), parent);
        assert_eq!(
            app.world().get::<Node>(parent).ok_or("row")?.flex_direction,
            FlexDirection::Row
        );
    }
    click(&mut app, Kind::Close)?;
    app.update();
    assert!(app.world().resource::<State>().root.is_none());
    {
        let mut host = app.world_mut().non_send_mut::<HostOwner>();
        host.phase = crate::bevy_shell::owner::Phase::Playing;
        assert!(open_toolbar(&mut host, Control::Shortcut("prey")));
    }
    app.update();
    assert_ne!(frame, named(&mut app, "prey.frame")?);
    assert!(matches!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::Prey(oteryn_client_ui::prey::prey::Request::Query)
    ));
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn prey_grid_marks_the_localized_choice_without_sending_it() -> TestResult {
    use oteryn_client_ui::localization::{Language, with_language};
    let (mut app, mut commands) = fixture()?;
    for language in [Language::En, Language::Pl] {
        with_language(language, || -> TestResult {
            app.update();
            let candidate = named(&mut app, "prey.candidate.2.1")?;
            let tile = app.world().get::<Node>(candidate).ok_or("tile")?;
            assert_eq!((tile.width, tile.height), (px(68.), px(68.)));
            let card = named(&mut app, "prey.slot.2")?;
            assert_eq!(
                app.world().get::<Node>(card).ok_or("card")?.height,
                px(329.)
            );
            let detail = named(&mut app, "prey.details")?;
            assert_eq!(
                app.world().get::<Node>(detail).ok_or("detail")?.min_height,
                px(106.)
            );
            app.world_mut().trigger(Activate { entity: candidate });
            app.update();
            assert!(
                app.world_mut()
                    .query::<&Text>()
                    .iter(app.world())
                    .any(|t| t.0
                        == if language == Language::Pl {
                            "Wybierz"
                        } else {
                            "Choose"
                        })
            );
            assert!(named(&mut app, "prey.candidate.2.1").is_ok());
            let choose = named(&mut app, "prey.choose.2")?;
            assert!(app.world().get::<InteractionDisabled>(choose).is_none());
            assert!(commands.try_recv().is_err());
            Ok(())
        })?;
    }
    Ok(())
}
