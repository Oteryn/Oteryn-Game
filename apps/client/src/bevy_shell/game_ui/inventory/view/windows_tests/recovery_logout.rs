use super::*;

fn activate_caption(app: &mut App, caption: &str) -> Result<(), Error> {
    let button = app
        .world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| {
            let world = app.world();
            let button = parent.parent();
            (text.0 == caption
                && std::iter::successors(Some(button), |entity| {
                    world.get::<ChildOf>(*entity).map(ChildOf::parent)
                })
                .any(|entity| {
                    world
                        .get::<crate::bevy_shell::game_ui::GameModal>(entity)
                        .is_some()
                }))
            .then_some(button)
        })
        .ok_or_else(|| format!("missing {caption} control"))?;
    app.world_mut().trigger(Activate { entity: button });
    Ok(())
}

async fn activate_recovery_logout(
    app: &mut App,
    outbox: crate::play::Outbox,
    character: &'static str,
) -> Result<(), Error> {
    use crate::bevy_shell::ui::{Control, toolbar::open_toolbar};

    tokio::task::spawn_blocking(move || outbox.test_proficiency_set_recovery_guidance(character))
        .await??;
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        owner.settings.preferences.miscellaneous.confirm_logout = false;
        assert!(open_toolbar(&mut owner, Control::Shortcut("proficiency")));
    }
    app.update();
    activate_caption(app, "Logout")?;
    tick_play(app)?;
    Ok(())
}

fn tick_play(app: &mut App) -> Result<(), Error> {
    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
    let play = owner.play.as_mut().ok_or("play")?;
    play.view
        .tick(&play.link)
        .map_err(|end| format!("{end:?}"))?;
    Ok(())
}

async fn refuse_logout(
    app: &mut App,
    peer: &mut DuplexStream,
    sequence: u64,
    command: u64,
) -> Result<(), Error> {
    write_frame(
        peer,
        &wire::encode_command_result(1, sequence, command, wire::CommandStatus::Rejected, &[])?,
    )
    .await?;
    // Poll the real session receipt before running the next inventory UI frame.
    loop {
        tick_play(app)?;
        let owner = app.world().non_send::<HostOwner>();
        if owner
            .play
            .as_ref()
            .ok_or("play")?
            .view
            .combat_status()
            .contains("You cannot logout now")
        {
            break;
        }
        tokio::task::yield_now().await;
    }
    Ok(())
}

#[test]
fn recovery_logout_stops_in_flight_container_transfer() -> Result<(), Error> {
    scenario(|| async {
        let character = "recovery-held-container-move";
        let views = two_bags(vec![item(101)?, item(102)?], Vec::new())?;
        let (mut app, mut peer, task, outbox) =
            fixture_for(&[21], &Default::default(), &views, Some(character)).await?;
        app.init_resource::<ButtonInput<KeyCode>>();
        crate::bevy_shell::game_ui::inventory::bulk::install(&mut app);
        move_contents(&mut app)?;
        app.update();
        activate_named(&mut app, "inventory.bulk.destination")?;
        let first = read_frame(&mut peer).await?;
        assert_eq!(
            wire::decode_wire_envelope(&first)?
                .client_command(1)?
                .command_type,
            9
        );
        activate_recovery_logout(&mut app, outbox, character).await?;
        let moved =
            wire::item_view::encode_item_move_result(oteryn_session::ItemMoveOutcome::Moved)
                .map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut peer,
            &wire::encode_command_result(1, 1, 1, wire::CommandStatus::Accepted, &moved)?,
        )
        .await?;
        command(&mut peer, 23, &[]).await?;
        task.abort();
        Ok(())
    })
}

#[test]
fn recovery_logout_refusal_cannot_resume_paginated_container_transfer() -> Result<(), Error> {
    scenario(|| async {
        let character = "recovery-held-container-page";
        let all = (101..114).map(item).collect::<Result<Vec<_>, _>>()?;
        let mut views = two_bags(all.clone(), Vec::new())?;
        let (mut app, mut peer, task, outbox) =
            fixture_for(&[21, 606], &Default::default(), &views, Some(character)).await?;
        app.init_resource::<ButtonInput<KeyCode>>();
        crate::bevy_shell::game_ui::inventory::bulk::install(&mut app);
        activate_named(&mut app, "inventory.container.page.next")?;
        command(&mut peer, 6375, &[4, 12, 0, 12]).await?;
        views.views[0].entries = vec![all[12]];
        send_page(&mut peer, 1, 1, 1, 12, 12, &views).await?;
        until(&mut app, |app| slot(app, all[12]).is_some()).await?;
        move_contents(&mut app)?;
        app.update();
        activate_named(&mut app, "inventory.bulk.destination")?;
        command(&mut peer, 6375, &[4, 0, 0, 20]).await?;

        activate_recovery_logout(&mut app, outbox, character).await?;
        activate_caption(&mut app, "Close")?;
        views.views[0].entries = all;
        send_page(&mut peer, 2, 3, 2, 0, 20, &views).await?;
        command(&mut peer, 23, &[]).await?;
        refuse_logout(&mut app, &mut peer, 5, 3).await?;
        app.update();
        assert!(
            !play_link(&app)?.item_movement().pending,
            "contents replayed after refusal"
        );
        task.abort();
        Ok(())
    })
}

#[test]
fn recovery_logout_stops_spell_fallback_after_cooling_down_reply() -> Result<(), Error> {
    use crate::play::{BarAction, SpellAim};

    scenario(|| async {
        let character = "recovery-held-spell-cast";
        let (mut app, mut peer, task, outbox) = fixture_for(
            &[17, 21],
            &Default::default(),
            &Default::default(),
            Some(character),
        )
        .await?;
        outbox.bevy_logout_spell_fixture()?;
        assert!(
            play_link(&app)?.assign_bar_action(
                0,
                BarAction::Multi {
                    actions: ["First", "Second"]
                        .into_iter()
                        .map(|name| BarAction::Spell {
                            name: name.into(),
                            words: name.to_ascii_lowercase(),
                            aim: SpellAim::Target,
                        })
                        .collect()
                }
            )
        );
        app.update();
        let slot = crate::bevy_shell::game_ui::actions::tests::slot(&mut app, 0)
            .map_err(|error| error.to_string())?;
        app.world_mut().trigger(Activate { entity: slot });
        let first = read_frame(&mut peer).await?;
        assert_eq!(
            wire::decode_wire_envelope(&first)?
                .client_command(1)?
                .command_type,
            3
        );
        activate_recovery_logout(&mut app, outbox, character).await?;
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                1,
                1,
                wire::CommandStatus::Accepted,
                &wire::actor_spell::encode_spell_cast_result(
                    oteryn_session::SpellCastDisposition::CoolingDown,
                ),
            )?,
        )
        .await?;
        command(&mut peer, 23, &[]).await?;
        task.abort();
        Ok(())
    })
}

#[test]
fn recovery_logout_discards_carried_drag_on_refusal() -> Result<(), Error> {
    use crate::bevy_shell::game_ui::inventory::tests::pointer;
    use bevy::picking::{
        backend::HitData,
        events::{PointerDragDrop, PointerDragStart},
        pointer::PointerButton,
    };

    scenario(|| async {
        let character = "recovery-carried-drag";
        let carried = item(101)?;
        let views = two_bags(vec![carried], Vec::new())?;
        let (mut app, mut peer, task, outbox) =
            fixture_for(&[21], &Default::default(), &views, Some(character)).await?;
        activate_recovery_logout(&mut app, outbox, character).await?;
        command(&mut peer, 23, &[]).await?;
        activate_caption(&mut app, "Close")?;
        app.update();

        let source = slot(&mut app, carried).ok_or("source slot")?.0;
        let destination = ItemMoveDestination::Container(views.views[1].container_handle, Some(0));
        let target = app
            .world_mut()
            .query::<(Entity, &Slot)>()
            .iter(app.world())
            .find_map(|(entity, slot)| (slot.destination == Some(destination)).then_some(entity))
            .ok_or("destination slot")?;
        app.world_mut().trigger(PointerDragStart {
            entity: source,
            pointer: pointer(),
            button: PointerButton::Primary,
            hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
        });
        refuse_logout(&mut app, &mut peer, 1, 1).await?;
        app.world_mut().trigger(PointerDragDrop {
            entity: target,
            pointer: pointer(),
            button: PointerButton::Primary,
            dropped: source,
            hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
        });
        assert!(
            !play_link(&app)?.item_movement().pending,
            "drag replayed after refusal"
        );
        task.abort();
        Ok(())
    })
}

#[test]
fn recovery_logout_discards_carried_use_on_refusal() -> Result<(), Error> {
    use crate::bevy_shell::game_ui::inventory::tests::pointer;
    use bevy::picking::{backend::HitData, events::PointerClick, pointer::PointerButton};

    scenario(|| async {
        let character = "recovery-carried-use";
        let carried = item(101)?;
        let views = two_bags(vec![carried], Vec::new())?;
        let (mut app, mut peer, task, outbox) =
            fixture_for(&[15, 21], &Default::default(), &views, Some(character)).await?;
        activate_recovery_logout(&mut app, outbox, character).await?;
        command(&mut peer, 23, &[]).await?;
        activate_caption(&mut app, "Close")?;
        app.update();

        let entity = slot(&mut app, carried).ok_or("carried slot")?.0;
        // The right click of Classic uses the item.
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .settings
            .preferences
            .controls
            .scheme = crate::play::MouseScheme::Classic;
        app.world_mut().trigger(PointerClick {
            entity,
            pointer: pointer(),
            button: PointerButton::Secondary,
            hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
            duration: Duration::ZERO,
            count: 1,
        });
        refuse_logout(&mut app, &mut peer, 1, 1).await?;
        // A fresh logout provides an ordered wire receipt after the refusal.
        play_link(&app)?.request_logout();
        command(&mut peer, 23, &[]).await?;
        task.abort();
        Ok(())
    })
}
