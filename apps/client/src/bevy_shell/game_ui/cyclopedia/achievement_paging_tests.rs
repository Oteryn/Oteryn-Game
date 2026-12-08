use super::*;
use oteryn_client_runtime::{
    account_achievements::{AccountAchievementRow, AccountAchievementsResult},
    cyclopedia_character::achievements::{
        AchievementPage, AchievementRequest, Completion, FilteredRequest,
    },
};
use oteryn_session::{Admission, Session, read_frame, test_support::wire, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

#[path = "legacy_achievement_tests.rs"]
mod legacy;

const CAPS: &[u32] = &[199, 738];
const CHARACTER: &str = "01890a5d-ac96-774b-bcce-b302099a8058";
type WireResult<T> = Result<T, Box<dyn std::error::Error>>;

#[test]
fn cyclopedia_coalesces_in_flight_achievement_controls() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), String> {
            let run = || -> TestResult {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?;
                let mut failures = Vec::new();
                for (first, second, completion, page) in [
                    ("Next", "Next", Completion::All, 1),
                    ("Previous", "Previous", Completion::All, 0),
                    ("All", "All", Completion::All, 0),
                    ("Completed", "Completed", Completion::Completed, 0),
                    ("Not Completed", "Not Completed", Completion::Incomplete, 0),
                    ("Achievements", "Achievements", Completion::All, 0),
                    ("Refresh", "Refresh", Completion::All, 0),
                    ("Refresh", "All", Completion::All, 0),
                ] {
                    let (reply, next_kind) = runtime.block_on(async {
                        tokio::time::timeout(
                            Duration::from_secs(5),
                            exercise_controls(first, second, completion, page),
                        )
                        .await?
                    })
                    .map_err(|error| format!("{first} / {second}: {error}"))?;
                    if reply.as_deref() != Some("First reply") || next_kind != 388 {
                        failures.push((first, second, reply, next_kind));
                    }
                }
                assert!(
                    failures.is_empty(),
                    "controls (first, second, committed reply, following wire command): {failures:?}"
                );
                Ok(())
            };
            run().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "achievement controls thread panicked")??;
    Ok(())
}

async fn start(caps: &'static [u32]) -> WireResult<(App, Peer, tokio::task::JoinHandle<()>)> {
    let (app, commands, outbox) = fixture()?;
    let character =
        oteryn_platform_client::native_login::parse_uuid_v7(CHARACTER).ok_or("Character UUID")?;
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("playing")?
        .link
        .world_channels(CHARACTER, "", &[]);
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let (session, joined) = tokio::join!(
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&character)?,
                admission_material: b"grant",
                client_build_id: "achievement-paging-test",
                supported_capabilities: caps,
                deadline: Duration::from_secs(3),
            }
        ),
        accept(&mut peer, character, caps)
    );
    joined?;
    let worker = tokio::spawn(crate::play::run_session(session?, commands, outbox));
    let mut peer = Peer {
        stream: peer,
        character,
    };
    let (id, kind, _) = peer.command().await?;
    assert_eq!(kind, 388);
    peer.reply(id, wire::CommandStatus::Rejected, &[]).await?;
    Ok((app, peer, worker))
}

async fn exercise_controls(
    first: &str,
    second: &str,
    completion: Completion,
    page: u8,
) -> WireResult<(Option<String>, u32)> {
    let (mut app, mut peer, worker) = start(CAPS).await?;
    activate(&mut app, "Achievements")?;
    peer.publish_page(&mut app, Completion::Completed, 0, "Completed page")
        .await?;
    activate(&mut app, "All")?;
    peer.publish_page(&mut app, Completion::All, 0, "First All page")
        .await?;
    if first == "Previous" {
        activate(&mut app, "Next")?;
        peer.publish_page(&mut app, Completion::All, 1, "Second All page")
            .await?;
    }

    activate(&mut app, first)?;
    let id = peer.achievement(completion, page).await?;
    activate(&mut app, second)?;
    // Queue an unrelated tab read as a wire barrier. A duplicate would precede it.
    click(&mut app, Kind::Tab(Tab::General))?;
    peer.accept_page(id, page, "First reply", false).await?;
    let (next_id, next_kind, payload) = peer.command().await?;
    assert!(next_id > id);
    if next_kind == 6478 {
        assert_eq!(
            payload,
            FilteredRequest {
                completion,
                page,
                target: None
            }
            .encode()
        );
    }
    let reply = app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("playing")?
        .link
        .cyclopedia_character_panel()
        .achievement_profile
        .map(|(_, name)| name);
    drop(peer);
    worker.await?;
    Ok((reply, next_kind))
}

fn activate(app: &mut App, label: &str) -> TestResult {
    match label {
        "Achievements" => click(app, Kind::Tab(Tab::Character(CharacterTab::Achievements)))?,
        "Refresh" => click(app, Kind::Refresh)?,
        _ => {
            let entity = parent_of_caption(app, label).ok_or("achievement control missing")?;
            assert!(
                app.world()
                    .get::<bevy::ui::InteractionDisabled>(entity)
                    .is_none()
            );
            app.world_mut().trigger(Activate { entity });
            app.update();
        }
    }
    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
    let play = owner.play.as_mut().ok_or("playing")?;
    play.view
        .tick(&play.link)
        .map_err(|error| format!("{error:?}"))?;
    Ok(())
}

async fn accept(peer: &mut DuplexStream, character: [u8; 16], capabilities: &[u32]) -> TestResult {
    read_frame(peer).await?;
    write_frame(
        peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&character)?,
            world_id: wire::WorldId::decode(&character)?,
            channel_id: wire::ChannelId::decode(&character)?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: capabilities,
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
    let domains = [
        wire::DomainSnapshot {
            domain_id: 1,
            revision: 1,
            snapshot_type: 1,
            payload: &spatial,
        },
        wire::DomainSnapshot {
            domain_id: 2,
            revision: 1,
            snapshot_type: 1,
            payload: &overlay,
        },
    ];
    for frame in wire::encode_single_chunk_snapshot(1, 1, 0, &domains)? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

struct Peer {
    stream: DuplexStream,
    character: [u8; 16],
}

impl Peer {
    async fn command(&mut self) -> WireResult<(u64, u32, Vec<u8>)> {
        let frame = read_frame(&mut self.stream).await?;
        let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        Ok((
            command.command_id,
            command.command_type,
            command.payload.to_vec(),
        ))
    }

    async fn achievement(&mut self, completion: Completion, page: u8) -> WireResult<u64> {
        let (id, kind, payload) = self.command().await?;
        assert_eq!(kind, 6478);
        assert_eq!(
            payload,
            FilteredRequest {
                completion,
                page,
                target: None
            }
            .encode()
        );
        Ok(id)
    }

    async fn reply(&mut self, id: u64, status: wire::CommandStatus, payload: &[u8]) -> TestResult {
        write_frame(
            &mut self.stream,
            &wire::encode_command_result(1, id, id, status, payload)?,
        )
        .await?;
        Ok(())
    }

    async fn accept_page(&mut self, id: u64, page: u8, name: &str, has_more: bool) -> TestResult {
        let payload = AchievementPage {
            character: self.character,
            name: name.into(),
            page: AccountAchievementsResult {
                total_points: 192,
                fact_count: 192,
                page: u32::from(page),
                has_more,
                rows: (0..64)
                    .map(|index| AccountAchievementRow {
                        key: format!("oteryn:achievement/test_{page}_{index}"),
                        name: name.into(),
                        description: "Achievement earned".into(),
                        grade: 1,
                        points: 1,
                        earned_at: 1,
                        secret: false,
                    })
                    .collect(),
            },
        }
        .encode()
        .map_err(|_| "encode achievement page")?;
        self.reply(id, wire::CommandStatus::Accepted, &payload)
            .await
    }

    async fn publish_page(
        &mut self,
        app: &mut App,
        completion: Completion,
        page: u8,
        name: &str,
    ) -> TestResult {
        let id = self.achievement(completion, page).await?;
        self.accept_page(id, page, name, true).await?;
        loop {
            app.update();
            if texts(app).iter().any(|text| text.contains(name)) {
                return Ok(());
            }
            tokio::task::yield_now().await;
        }
    }
}

#[test]
fn completed_character_achievements_render_in_german() -> TestResult {
    german_achievements(Completion::Completed)
}

#[test]
fn all_character_achievements_render_in_german() -> TestResult {
    german_achievements(Completion::All)
}

fn german_achievements(completion: Completion) -> TestResult {
    use oteryn_client_ui::localization::{Language, with_language};

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            with_language(Language::De, || {
                let scenario = || -> TestResult {
                    tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()?
                        .block_on(async {
                            tokio::time::timeout(Duration::from_secs(5), async {
                                let (mut app, mut peer, worker) = start(CAPS).await?;
                                activate(&mut app, "Achievements")?;
                                peer.publish_page(&mut app, Completion::Completed, 0, "Entdecker")
                                    .await?;
                                if completion == Completion::All {
                                    activate(&mut app, "Alle")?;
                                    peer.publish_page(&mut app, completion, 0, "Abenteurer")
                                        .await?;
                                }
                                let labels = texts(&mut app);
                                let missing: Vec<_> = [
                                    "Erfolge",
                                    "192 Punkte | 192 erreicht",
                                    "Stufe 1 | 1 Punkte | Erreicht: 1 (Server-Unixzeit in ms)",
                                    "Gegenstandslexikon",
                                    "Aktualisieren",
                                    "Schließen",
                                ]
                                .into_iter()
                                .filter(|expected| {
                                    !labels.iter().any(|label| label.contains(expected))
                                })
                                .collect();
                                assert!(missing.is_empty(), "Missing German text: {missing:?}");
                                drop(peer);
                                worker.await?;
                                Ok(())
                            })
                            .await?
                        })
                };
                scenario().map_err(|error| error.to_string())
            })
        })?
        .join()
        .map_err(|_| "German achievement rendering thread panicked")??;
    Ok(())
}
