use super::*;
use wire::highscores_catalogue::{self as catalogue, Entry, WorldType};

const V2_ONLY: &[u32] = &[9, catalogue::CAPABILITY, CAPABILITY_HIGHSCORES_LOYALTY_V2];

async fn typed_peer(
    mut peer: tokio::io::DuplexStream,
    finished: tokio::sync::oneshot::Receiver<()>,
    filter: WorldType,
) -> Result {
    admit_peer(&mut peer, V2_ONLY).await?;
    let home = wire::WorldId::decode(&id(2))?;
    let foreign = wire::WorldId::decode(&id(5))?;
    let frame = read_frame(&mut peer).await?;
    let catalogue_request = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(catalogue_request.command_type, catalogue::COMMAND_CATALOGUE);
    assert_eq!(catalogue_request.command_id, 1);
    assert!(catalogue_request.payload.is_empty());
    let catalogue = catalogue::encode_catalogue(&[
        Entry {
            world: home,
            world_type: WorldType::Optional,
        },
        Entry {
            world: foreign,
            world_type: WorldType::Open,
        },
    ])
    .map_err(|error| format!("{error:?}"))?;
    write_frame(
        &mut peer,
        &wire::encode_command_result(1, 1, 1, CommandStatus::Accepted, &catalogue)?,
    )
    .await?;

    let foreign_filter = filter == WorldType::Open;
    for (sequence, category, kind, world) in [
        (2, 1, None, None),
        (3, LOYALTY_CATEGORY, None, None),
        (
            4,
            LOYALTY_CATEGORY,
            Some(filter),
            foreign_filter.then_some(foreign),
        ),
    ] {
        let frame = read_frame(&mut peer).await?;
        let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!((command.command_id, command.command_type), (sequence, 6245));
        let (query, world_type) =
            catalogue::decode_query(command.payload).map_err(|error| format!("{error:?}"))?;
        assert_eq!(world_type, kind);
        assert_eq!(
            query,
            HighscoresQuery {
                category,
                world,
                page_count: true,
                details: true,
                vocation: 0,
                page: 1,
                snapshot_id: 0,
            }
        );
        if sequence == 4 && filter == WorldType::Optional {
            assert_eq!(command.payload, &[1, 0x08, 13, 0x18, 1, 0x30, 1, 0x38, 1]);
        }

        let rows = match (category, world) {
            (LOYALTY_CATEGORY, Some(_)) => vec![score(7, "Foreign Hero")],
            (LOYALTY_CATEGORY, None) => vec![score(7, "Account Hero"), score(8, "World Hero")],
            _ => vec![score(1, "Experience Hero")],
        };
        let own_row = (category == LOYALTY_CATEGORY && world.is_none()).then(|| rows[0].clone());
        let reply = wire::highscores::encode_highscores_result(&HighscoresResult {
            world: Some(world.unwrap_or(home)),
            total_pages: None,
            own_page: own_row.as_ref().map(|_| 1),
            own_row,
            category,
            snapshot_id: (1 << 63) | sequence,
            computed_at: 60000,
            page: 1,
            has_more: false,
            rows,
        })
        .map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                sequence,
                command.command_id,
                CommandStatus::Accepted,
                &reply,
            )?,
        )
        .await?;
    }
    finished.await?;
    Ok(())
}

fn typed_scenario(
    filter: WorldType,
    check: impl FnOnce(&mut App) -> Result + Send + 'static,
) -> Result {
    wire_scenario(
        Request::Catalogue,
        move |peer, finished| typed_peer(peer, finished, filter),
        move |app| {
            let owner = app.world().non_send::<HostOwner>();
            let link = &owner.play.as_ref().ok_or("play")?.link;
            let panel = link.highscores_panel();
            assert!(panel.loyalty_v2_selected && panel.catalogue_selected);
            link.highscores_request(Request::Filter {
                category: LOYALTY_CATEGORY,
                vocation: 0,
            });
            settle(app)?;
            assert!(highlighted(app, "Account Hero"));
            assert!(has_action(app, Kind::Own));
            click(app, Kind::WorldType(Some(filter)))?;
            click(app, Kind::Submit)?;
            check(app)
        },
    )
}

fn reply(app: &App) -> Result<HighscoresResult> {
    let owner = app.world().non_send::<HostOwner>();
    owner
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .highscores_panel()
        .reply
        .ok_or("highscores reply".into())
}

fn highlighted(app: &mut App, name: &str) -> bool {
    app.world_mut()
        .query::<(&Text, &TextColor)>()
        .iter(app.world())
        .any(|(text, color)| text.0 == name && color.0 == Color::srgb_u8(0x60, 0xf8, 0x60))
}

#[test]
fn loyalty_v2_only_exchanges_typed_highscores_wire() -> Result {
    typed_scenario(WorldType::Optional, |app| {
        let reply = reply(app)?;
        assert_eq!(reply.snapshot_id, (1 << 63) | 4);
        assert_eq!(
            reply.rows,
            [score(7, "Account Hero"), score(8, "World Hero")]
        );
        assert_eq!(reply.own_row.as_ref(), reply.rows.first());
        assert!(has_text(app, "World Hero"));
        Ok(())
    })
}

#[test]
fn loyalty_v2_foreign_world_suppresses_own_row_and_highlight() -> Result {
    typed_scenario(WorldType::Open, |app| {
        let reply = reply(app)?;
        assert_eq!(reply.world, Some(wire::WorldId::decode(&id(5))?));
        assert_eq!(reply.rows, [score(7, "Foreign Hero")]);
        assert_eq!((reply.own_page, reply.own_row), (None, None));
        assert!(has_text(app, "Foreign Hero"));
        assert!(!has_text(app, "Account Hero"));
        assert!(!highlighted(app, "Foreign Hero"));
        assert!(!has_action(app, Kind::Own));
        assert!(!has_text(app, "Your account is not ranked in this list"));
        Ok(())
    })
}
