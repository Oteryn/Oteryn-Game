mod world_type;

use super::{activate_kind, click, highscores_app, settle, submit};
use crate::bevy_shell::{game_ui::highscores::*, owner::ActivePlay};
use crate::play::{PlayView, play_channel, run_session};
use oteryn_client_runtime::highscores::wire::{HighscoreRow, HighscoresQuery, HighscoresResult};
use oteryn_protocol_oteryn::{self as wire, highscores_loyalty::*};
use oteryn_session::{Admission, CommandStatus, Session, read_frame, write_frame};
use std::time::Duration;

type Error = Box<dyn std::error::Error + Send + Sync>;
type Result<T = ()> = std::result::Result<T, Error>;
const DEADLINE: Duration = Duration::from_secs(5);
const FIRST_LOYALTY_QUERY: &[u8] = &[0x08, 13, 0x18, 1, 0x30, 1, 0x38, 1];

fn id(tag: u8) -> [u8; 16] {
    [
        tag, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, tag,
    ]
}

fn score(rank: u64, name: &str) -> HighscoreRow {
    HighscoreRow {
        rank,
        name: name.into(),
        vocation: "knight".into(),
        level: 90,
        value: 900,
    }
}

async fn admit_peer(peer: &mut tokio::io::DuplexStream, selected: &[u32]) -> Result {
    let bootstrap = read_frame(peer).await?;
    let envelope = wire::decode_wire_envelope(&bootstrap)?;
    let hello = envelope.client_bootstrap()?;
    assert!(
        selected
            .iter()
            .all(|capability| hello.supported_capabilities.contains(capability))
    );
    write_frame(
        peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(1))?,
            world_id: wire::WorldId::decode(&id(2))?,
            channel_id: wire::ChannelId::decode(&id(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: selected,
        })?,
    )
    .await?;
    let spatial =
        wire::world_spatial::encode_world_spatial(&wire::world_spatial::WorldSpatialObservation {
            content_generation: [17; 32],
            actor_position: wire::world_spatial::ActorPosition {
                x: 100,
                y: 100,
                floor: 7,
            },
        });
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        0,
        &[
            wire::DomainSnapshot {
                domain_id: 1,
                snapshot_type: 1,
                revision: 1,
                payload: &spatial,
            },
            wire::DomainSnapshot {
                domain_id: 2,
                snapshot_type: 1,
                revision: 1,
                payload: &overlay,
            },
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

enum Response {
    Page {
        rows: Vec<HighscoreRow>,
        has_more: bool,
        own_rank: bool,
    },
    Expired,
}

struct Exchange {
    page: u32,
    vocation: u32,
    snapshot: u64,
    response: Response,
    wait_for_ui: Option<tokio::sync::oneshot::Receiver<()>>,
}

fn page(
    page: u32,
    vocation: u32,
    snapshot: u64,
    rows: Vec<HighscoreRow>,
    has_more: bool,
) -> Exchange {
    Exchange {
        page,
        vocation,
        snapshot,
        wait_for_ui: None,
        response: Response::Page {
            rows,
            has_more,
            own_rank: false,
        },
    }
}

async fn dialogue(
    mut peer: tokio::io::DuplexStream,
    offers_v2: bool,
    script: Vec<Exchange>,
    finished: tokio::sync::oneshot::Receiver<()>,
) -> Result<Vec<u32>> {
    let mut selected = vec![9, CAPABILITY_HIGHSCORES_LOYALTY_V1];
    if offers_v2 {
        selected.push(CAPABILITY_HIGHSCORES_LOYALTY_V2);
    }
    admit_peer(&mut peer, &selected).await?;
    for (index, expected) in script.into_iter().enumerate() {
        let frame = read_frame(&mut peer).await?;
        let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(command.command_type, 14);
        if index == 0 {
            assert_eq!(command.payload, FIRST_LOYALTY_QUERY);
        }
        use wire::highscores::{decode_highscores_query, encode_highscores_result};
        let query = decode_highscores_query(command.payload).map_err(|e| format!("{e:?}"))?;
        assert_eq!(
            query,
            HighscoresQuery {
                world: None,
                page_count: true,
                details: true,
                category: LOYALTY_CATEGORY,
                vocation: expected.vocation,
                page: expected.page,
                snapshot_id: expected.snapshot,
            }
        );
        let sequence = (index as u64) + 1;
        let result = match expected.response {
            Response::Expired => wire::encode_command_error_result(
                1,
                sequence,
                command.command_id,
                wire::FoundationProtocolError::SnapshotExpired,
            )?,
            Response::Page {
                rows,
                has_more,
                own_rank,
            } => {
                let payload = encode_highscores_result(&HighscoresResult {
                    world: Some(wire::WorldId::decode(&id(2))?),
                    total_pages: None,
                    own_page: own_rank.then_some(2),
                    own_row: own_rank.then(|| score(51, "Account Hero")),
                    category: LOYALTY_CATEGORY,
                    snapshot_id: if expected.snapshot != 0 {
                        expected.snapshot
                    } else {
                        sequence
                    },
                    computed_at: 60000,
                    page: query.page,
                    has_more,
                    rows,
                })
                .map_err(|e| format!("{e:?}"))?;
                wire::encode_command_result(
                    1,
                    sequence,
                    command.command_id,
                    CommandStatus::Accepted,
                    &payload,
                )?
            }
        };
        if let Some(ready) = expected.wait_for_ui {
            ready.await?;
        }
        write_frame(&mut peer, &result).await?;
    }
    finished.await?;
    Ok(selected)
}

fn scenario(
    offers_v2: bool,
    script: Vec<Exchange>,
    drive: impl FnOnce(&mut App) -> Result + Send + 'static,
) -> Result<Vec<u32>> {
    wire_scenario(
        Request::Filter {
            category: LOYALTY_CATEGORY,
            vocation: 0,
        },
        move |peer, finished| dialogue(peer, offers_v2, script, finished),
        drive,
    )
}

fn wire_scenario<F, T>(
    initial_request: Request,
    dialogue: impl FnOnce(tokio::io::DuplexStream, tokio::sync::oneshot::Receiver<()>) -> F
    + Send
    + 'static,
    drive: impl FnOnce(&mut App) -> Result + Send + 'static,
) -> Result<T>
where
    F: std::future::Future<Output = Result<T>> + Send + 'static,
    T: Send + 'static,
{
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            let (client, peer) = tokio::io::duplex(64 * 1024);
            let (finished, finish_signal) = tokio::sync::oneshot::channel();
            let wire_peer = runtime.spawn(dialogue(peer, finish_signal))?;
            let session = runtime.block_on(Session::admit(
                client,
                Admission {
                    appearance_items: None,
                    schema_revision: 1,
                    character_id: wire::CharacterId::decode(&id(4))?,
                    admission_material: b"highscores-loyalty",
                    client_build_id: "highscores-loyalty",
                    supported_capabilities: oteryn_session::CLIENT_SUPPORTED_CAPABILITIES,
                    deadline: DEADLINE,
                },
            ))??;
            let (link, commands, outbox) = play_channel();
            let task = runtime.spawn(run_session(session, commands, outbox.clone()))?;
            let deadline = std::time::Instant::now() + DEADLINE;
            // The admission fence also reads as open before admission starts, and
            // the panel is selected only behind the closed fence. Read the panel
            // first: the other order can pair the fence from before admission with
            // the panel from inside it, and the fence then refuses the request.
            let admitted = || {
                let panel = link.highscores_panel();
                panel.selected
                    && (!matches!(initial_request, Request::Catalogue) || panel.catalogue_selected)
                    && outbox.fixture_admission_open()
            };
            while !admitted() {
                if std::time::Instant::now() >= deadline {
                    return Err("highscores admission deadline".into());
                }
                std::thread::yield_now();
            }
            assert!(link.highscores_panel().loyalty_selected);
            link.highscores_request(initial_request);
            let mut owner = HostOwner::new(None).map_err(|error| error.to_string())?;
            owner.play = Some(ActivePlay {
                view: PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
                link,
            });
            owner.controls.highscores_generation = Some(owner.generation());
            let mut app = highscores_app(owner);
            settle(&mut app)?;
            drive(&mut app)?;
            finished
                .send(())
                .map_err(|_| "highscores peer ended before the final UI assertion")?;
            let result = runtime
                .block_on(async { tokio::time::timeout(DEADLINE, wire_peer).await })????;
            drop(app);
            task.abort();
            Ok(result)
        })?
        .join()
        .map_err(|_| "loyalty highscores scenario panicked")?
}

fn has_text(app: &mut App, content: &str) -> bool {
    app.world_mut()
        .query::<&Text>()
        .iter(app.world())
        .any(|text| text.0 == content)
}

fn has_action(app: &mut App, kind: Kind) -> bool {
    app.world_mut()
        .query::<&Action>()
        .iter(app.world())
        .any(|action| action.kind == kind)
}

fn full_page(page: u32, name: &str) -> Vec<HighscoreRow> {
    (1..=50)
        .map(|row| score(u64::from((page - 1) * 50 + row), name))
        .collect()
}

#[test]
fn loyalty_v2_selected_when_server_offers_667() -> Result {
    for offers_v2 in [false, true] {
        let selected = scenario(
            offers_v2,
            vec![page(1, 0, 0, vec![score(7, "World Hero")], false)],
            move |app| {
                assert!(has_text(app, "Category:"));
                assert!(has_text(app, "Loyalty points"));
                let message = if offers_v2 {
                    "Your account is not ranked in this list"
                } else {
                    "Your character is not ranked in this list"
                };
                assert!(has_text(app, message));
                assert!(has_text(app, "World Hero"));
                Ok(())
            },
        )?;
        let mut expected = vec![9, CAPABILITY_HIGHSCORES_LOYALTY_V1];
        if offers_v2 {
            expected.push(CAPABILITY_HIGHSCORES_LOYALTY_V2);
        }
        assert_eq!(selected, expected);
    }
    Ok(())
}

#[test]
fn loyalty_v2_own_row_shows_account_representative() -> Result {
    let script = vec![
        Exchange {
            page: 1,
            vocation: 0,
            snapshot: 0,
            wait_for_ui: None,
            response: Response::Page {
                rows: full_page(1, "World Hero"),
                has_more: true,
                own_rank: true,
            },
        },
        Exchange {
            page: 2,
            vocation: 0,
            snapshot: 1,
            wait_for_ui: None,
            response: Response::Page {
                rows: vec![score(51, "Account Hero")],
                has_more: false,
                own_rank: true,
            },
        },
        page(1, 1, 0, vec![score(7, "World Hero")], false),
    ];
    scenario(true, script, |app| {
        click(app, Kind::Own)?;
        assert!(has_text(app, "Page 2"));
        assert!(
            app.world_mut()
                .query::<(&Text, &TextColor)>()
                .iter(app.world())
                .any(|(text, color)| {
                    text.0 == "Account Hero" && color.0 == Color::srgb_u8(0x60, 0xf8, 0x60)
                })
        );
        submit(app, Kind::PickVocation(1))?;
        assert!(has_text(app, "Your account is not ranked in this list"));
        assert!(!has_action(app, Kind::Own));
        Ok(())
    })?;
    Ok(())
}

#[test]
fn loyalty_v2_pages_stop_at_six() -> Result {
    let mut script: Vec<_> = (1..=6)
        .map(|number| {
            page(
                number,
                0,
                u64::from(number > 1),
                full_page(number, "World Hero"),
                true,
            )
        })
        .collect();
    script.push(page(1, 1, 0, vec![score(7, "World Hero")], false));
    scenario(true, script, |app| {
        for _ in 2..=6 {
            click(app, Kind::Next)?;
        }
        assert!(has_text(app, "Page 6"));
        assert!(!has_action(app, Kind::Next));
        assert!(!has_action(app, Kind::Last));
        submit(app, Kind::PickVocation(1))?;
        assert!(has_text(app, "Page 1"));
        assert!(!has_action(app, Kind::Next));
        Ok(())
    })?;
    Ok(())
}

#[test]
fn loyalty_v2_vocation_filter_keeps_world_rank() -> Result {
    scenario(
        true,
        vec![
            page(1, 0, 0, vec![score(1, "World Hero")], false),
            page(
                1,
                1,
                0,
                vec![score(51, "First Knight"), score(104, "Second Knight")],
                false,
            ),
        ],
        |app| {
            submit(app, Kind::PickVocation(1))?;
            for rank in ["51.", "104."] {
                assert!(has_text(app, rank));
            }
            assert!(!has_text(app, "1."));
            Ok(())
        },
    )?;
    Ok(())
}

#[test]
fn loyalty_snapshot_expired_refreshes() -> Result {
    let (ready, wait_for_ui) = tokio::sync::oneshot::channel();
    let mut fresh = page(1, 0, 0, full_page(1, "Fresh Hero"), true);
    fresh.wait_for_ui = Some(wait_for_ui);
    let script = vec![
        page(1, 0, 0, full_page(1, "World Hero"), true),
        Exchange {
            page: 2,
            vocation: 0,
            snapshot: 1,
            wait_for_ui: None,
            response: Response::Expired,
        },
        fresh,
    ];
    scenario(true, script, move |app| {
        activate_kind(app, Kind::Last)?;
        let deadline = std::time::Instant::now() + DEADLINE;
        loop {
            app.update();
            if has_text(app, "Loading…") && !has_text(app, "World Hero") {
                break;
            }
            if std::time::Instant::now() >= deadline {
                return Err("stale rows remained visible after the snapshot expired".into());
            }
            std::thread::yield_now();
        }
        assert!(has_text(
            app,
            "The highscores snapshot expired. The list restarts at page 1."
        ));
        ready
            .send(())
            .map_err(|_| "peer stopped before the refresh")?;
        settle(app)?;
        assert!(has_text(app, "Page 1"));
        assert!(has_text(app, "Fresh Hero"));
        assert!(!has_text(app, "World Hero"));
        Ok(())
    })?;
    Ok(())
}

#[test]
fn loyalty_v1_snapshot_expiry_keeps_manual_refresh() -> Result {
    let script = vec![
        page(1, 0, 0, full_page(1, "World Hero"), true),
        Exchange {
            page: 2,
            vocation: 0,
            snapshot: 1,
            wait_for_ui: None,
            response: Response::Expired,
        },
        page(1, 0, 0, vec![score(1, "Fresh Hero")], false),
    ];
    scenario(false, script, |app| {
        click(app, Kind::Next)?;
        assert!(has_text(app, "World Hero"));
        assert!(has_text(
            app,
            "The highscores snapshot expired. Refresh to start again."
        ));
        click(app, Kind::Submit)?;
        assert!(has_text(app, "Fresh Hero"));
        Ok(())
    })?;
    Ok(())
}

#[test]
fn legacy_highscores_shows_wire_refusals() -> Result {
    highscores_wire_refusals(false)
}

#[test]
fn filtered_highscores_shows_wire_refusals() -> Result {
    highscores_wire_refusals(true)
}

fn highscores_wire_refusals(filtered: bool) -> Result {
    use wire::{FoundationProtocolError as ErrorCode, highscores_catalogue as catalogue};
    let refusals = [
        (
            Some(ErrorCode::SnapshotExpired),
            "The highscores snapshot expired. Refresh to start again.",
        ),
        (
            Some(ErrorCode::NotSupported),
            "The server does not offer Loyalty highscores.",
        ),
        (
            Some(ErrorCode::PayloadLimitExceeded),
            "The highscores reply is too large. Narrow your filters and retry.",
        ),
        (None, "The server refused the highscores query."),
    ];
    wire_scenario(
        if filtered {
            Request::Catalogue
        } else {
            Request::Filter {
                category: LOYALTY_CATEGORY,
                vocation: 0,
            }
        },
        move |mut peer, finished| async move {
            let mut selected = vec![9, CAPABILITY_HIGHSCORES_LOYALTY_V1];
            if filtered {
                selected.push(catalogue::CAPABILITY);
            }
            admit_peer(&mut peer, &selected).await?;
            let mut id = 1;
            for (index, error) in std::iter::once(None)
                .chain(refusals.map(|(code, _)| Some(code)))
                .enumerate()
            {
                // The World list is read once; Submit sends only its query.
                if filtered && index == 0 {
                    let bytes = read_frame(&mut peer).await?;
                    let command = wire::decode_wire_envelope(&bytes)?.client_command(1)?;
                    assert_eq!(
                        (command.command_id, command.command_type),
                        (id, catalogue::COMMAND_CATALOGUE)
                    );
                    let entries = catalogue::encode_catalogue(&[catalogue::Entry {
                        world: wire::WorldId::decode(&self::id(2))?,
                        world_type: catalogue::WorldType::Optional,
                    }])
                    .map_err(|error| format!("{error:?}"))?;
                    write_frame(
                        &mut peer,
                        &wire::encode_command_result(1, id, id, CommandStatus::Accepted, &entries)?,
                    )
                    .await?;
                    id += 1;
                }
                let bytes = read_frame(&mut peer).await?;
                let command = wire::decode_wire_envelope(&bytes)?.client_command(1)?;
                assert_eq!(
                    (command.command_id, command.command_type),
                    (id, if filtered { 6245 } else { 14 })
                );
                let query = if filtered {
                    catalogue::decode_query(command.payload)
                        .map_err(|error| format!("{error:?}"))?
                        .0
                } else {
                    wire::highscores::decode_highscores_query(command.payload)
                        .map_err(|error| format!("{error:?}"))?
                };
                let reply = match error {
                    Some(Some(code)) => {
                        if code == ErrorCode::SnapshotExpired {
                            assert_eq!((query.page, query.snapshot_id), (2, id - 1));
                        } else {
                            assert_eq!(query.category, LOYALTY_CATEGORY);
                        }
                        wire::encode_command_error_result(1, id, id, code)?
                    }
                    Some(None) => {
                        wire::encode_command_result(1, id, id, CommandStatus::Rejected, &[])?
                    }
                    None => {
                        let payload =
                            wire::highscores::encode_highscores_result(&HighscoresResult {
                                world: Some(wire::WorldId::decode(&self::id(2))?),
                                total_pages: None,
                                own_page: None,
                                own_row: None,
                                category: query.category,
                                snapshot_id: id,
                                computed_at: 60000,
                                page: query.page,
                                has_more: true,
                                rows: full_page(1, "World Hero"),
                            })
                            .map_err(|error| format!("{error:?}"))?;
                        wire::encode_command_result(1, id, id, CommandStatus::Accepted, &payload)?
                    }
                };
                write_frame(&mut peer, &reply).await?;
                id += 1;
            }
            finished.await?;
            Ok(())
        },
        move |app| {
            for (index, (_, expected)) in refusals.into_iter().enumerate() {
                if filtered && index == 1 {
                    let owner = app.world().non_send::<HostOwner>();
                    owner
                        .play
                        .as_ref()
                        .ok_or("play")?
                        .link
                        .highscores_request(Request::Filter {
                            category: LOYALTY_CATEGORY,
                            vocation: 0,
                        });
                } else {
                    let kind = match index {
                        0 => Kind::Next,
                        _ => Kind::Submit,
                    };
                    activate_kind(app, kind)?;
                }
                let deadline = std::time::Instant::now() + DEADLINE;
                loop {
                    app.update();
                    let owner = app.world().non_send::<HostOwner>();
                    let panel = owner.play.as_ref().ok_or("play")?.link.highscores_panel();
                    if !panel.pending
                        && panel.feedback.is_some()
                        && app.world().resource::<State>().seen.as_ref() == Some(&panel)
                    {
                        break;
                    }
                    if std::time::Instant::now() >= deadline {
                        return Err("highscores refusal did not reach the window".into());
                    }
                    std::thread::yield_now();
                }
                assert!(
                    has_text(app, expected),
                    "missing highscores feedback {expected}"
                );
            }
            Ok(())
        },
    )
}
