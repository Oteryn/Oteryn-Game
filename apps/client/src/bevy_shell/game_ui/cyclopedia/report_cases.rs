use super::*;
use oteryn_session::{Admission, Session, read_frame, test_support::wire, write_frame};
use std::time::Duration;
use wire::{
    CommandStatus,
    cyclopedia_character::{MovementSpeed, blessings_dialog, kill_credits},
    death_protection::{
        DeathOccurrence, DeathOccurrenceReply, DeathProtection, DeathProtectionReply, DeathReport,
        DeathReportReply, DeathType, FinalBlowKind,
    },
    world_object, world_spatial,
};

type Exchange = (u32, Vec<u8>, Vec<u8>);

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

async fn admit_peer(stream: &mut tokio::io::DuplexStream, selected: &[u32]) -> TestResult {
    read_frame(stream).await?;
    write_frame(
        stream,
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
    let spatial = world_spatial::encode_world_spatial(&world_spatial::WorldSpatialObservation {
        content_generation: [17; 32],
        actor_position: world_spatial::ActorPosition {
            x: 100,
            y: 100,
            floor: 7,
        },
    });
    let overlay = world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("encode overlay: {error:?}"))?;
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        0,
        &[
            wire::DomainSnapshot {
                domain_id: world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                snapshot_type: world_spatial::SNAPSHOT_TYPE_WORLD_SPATIAL_V1,
                revision: 1,
                payload: &spatial,
            },
            wire::DomainSnapshot {
                domain_id: world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                snapshot_type: world_object::SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
                revision: 1,
                payload: &overlay,
            },
        ],
    )? {
        write_frame(stream, &frame).await?;
    }
    Ok(())
}

async fn read_command(
    stream: &mut tokio::io::DuplexStream,
    kind: u32,
    request: &[u8],
) -> Result<u64, Box<dyn std::error::Error>> {
    let frame = read_frame(stream).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    if (command.command_type, command.payload) != (kind, request) {
        return Err(format!(
            "expected command {kind} {request:?}, got {} {:?}",
            command.command_type, command.payload
        )
        .into());
    }
    Ok(command.command_id)
}

async fn send_result(
    stream: &mut tokio::io::DuplexStream,
    id: u64,
    status: CommandStatus,
    payload: &[u8],
) -> TestResult {
    write_frame(
        stream,
        &wire::encode_command_result(1, id, id, status, payload)?,
    )
    .await?;
    Ok(())
}

async fn peer(
    mut stream: tokio::io::DuplexStream,
    selected: &[u32],
    replies: Vec<Exchange>,
) -> TestResult {
    admit_peer(&mut stream, selected).await?;
    for (kind, request, reply) in replies {
        let id = read_command(&mut stream, kind, &request).await?;
        send_result(&mut stream, id, CommandStatus::Accepted, &reply).await?;
    }
    // Keep the session open while Bevy projects the last reply.
    std::future::pending().await
}

fn play_reports(
    selected: &'static [u32],
    replies: Vec<Exchange>,
    actions: impl AsyncFnOnce(&mut App, &Outbox) -> TestResult + Send + 'static,
) -> TestResult {
    play_reports_with_peer(
        selected,
        install_report_views,
        async move |stream| peer(stream, selected, replies).await,
        actions,
    )
}

fn play_reports_with_peer(
    selected: &'static [u32],
    configure: impl FnOnce(&mut App) + Send + 'static,
    serve: impl AsyncFnOnce(tokio::io::DuplexStream) -> TestResult + Send + 'static,
    actions: impl AsyncFnOnce(&mut App, &Outbox) -> TestResult + Send + 'static,
) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let run = || -> TestResult {
                let (mut app, commands, outbox) = fixture_with(configure)?;
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?;
                runtime.block_on(async {
                    let (client, server) = tokio::io::duplex(16 * 1024);
                    let run = async {
                        let session = Session::admit(
                            client,
                            Admission {
                                appearance_items: None,
                                schema_revision: 1,
                                character_id: wire::CharacterId::decode(&id(4))?,
                                admission_material: b"grant",
                                client_build_id: "cyclopedia-report-tests",
                                supported_capabilities: selected,
                                deadline: Duration::from_secs(5),
                            },
                        )
                        .await?;
                        let session_task = tokio::spawn(crate::play::run_session(
                            session,
                            commands,
                            outbox.clone(),
                        ));
                        let result = actions(&mut app, &outbox).await;
                        session_task.abort();
                        result
                    };
                    tokio::time::timeout(Duration::from_secs(8), async {
                        tokio::select! {
                            result = serve(server) => result,
                            result = run => result,
                        }
                    })
                    .await?
                })
            };
            run().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "report test thread panicked")??;
    Ok(())
}

fn legacy_stats() -> Vec<u8> {
    let mut payload = vec![0; 42];
    payload[0] = CharacterTab::GeneralStats as u8;
    payload[9] = 42;
    payload
}

fn general(payload: Vec<u8>) -> Exchange {
    (388, vec![1, 0, 0, 20], payload)
}

async fn pump(app: &mut App, mut ready: impl FnMut(&mut App) -> bool) -> TestResult {
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            app.update();
            if ready(app) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .map_err(|_| format!("projection timed out: {:?}", texts(app)))?;
    Ok(())
}

async fn rendered(app: &mut App, value: &str) -> TestResult {
    pump(app, |app| {
        texts(app).iter().any(|text| text.contains(value))
    })
    .await
}

#[test]
fn cyclopedia_gap_0603_renders_server_movement_speed() -> TestResult {
    let mut payload = legacy_stats();
    payload.push(6); // Capability 487's vocation byte precedes the speed suffix.
    MovementSpeed::encode_suffix(
        Some(MovementSpeed {
            current: 310,
            base: 220,
        }),
        &mut payload,
    );
    play_reports(&[199, 487, 603], vec![general(payload)], async |app, _| {
        rendered(app, "Speed: 310").await?;
        assert!(texts(app).iter().any(|text| text == "Base speed: 220"));
        Ok(())
    })
}

#[test]
fn cyclopedia_gap_0603_preserves_legacy_general_stats_bytes() -> TestResult {
    play_reports(&[199], vec![general(legacy_stats())], async |app, _| {
        rendered(app, "Level: 42").await?;
        assert!(!texts(app).iter().any(|text| text.starts_with("Speed:")));
        Ok(())
    })
}

fn protection() -> DeathProtection {
    DeathProtection {
        occurrence: id(7),
        consumed: vec!["oteryn:blessing.twist_of_fate".into()],
    }
}

fn respawn(outbox: &Outbox, occurrence: Option<[u8; 16]>) {
    for (sequence, health) in [(1, 0), (2, 100)] {
        outbox.push(vec![oteryn_session::SessionEvent::ActorVitals(
            oteryn_session::AppliedDelta {
                server_sequence: sequence,
                base_revision: sequence - 1,
                new_revision: sequence,
                value: oteryn_session::ActorVitals {
                    health,
                    max_health: 100,
                    death_occurrence_id: occurrence.filter(|_| health == 0),
                    ..default()
                },
            },
        )]);
    }
}

fn tick(app: &mut App) -> TestResult {
    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
    let play = owner.play.as_mut().ok_or("play")?;
    play.view
        .tick(&play.link)
        .map_err(|error| format!("{error:?}"))?;
    Ok(())
}

/// Waits for the received death report, which the HUD shows after the death window.
async fn death_text(app: &mut App, value: &str) -> TestResult {
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            tick(app)?;
            app.update();
            if death_report(app).is_some_and(|text| text.contains(value)) {
                return Ok::<(), Box<dyn std::error::Error>>(());
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .map_err(|_| format!("death projection timed out: {:?}", death_report(app)))?
}

fn death_report(app: &App) -> Option<String> {
    let play = app.world().non_send::<HostOwner>().play.as_ref()?;
    play.view.death_modal_notice()
}

fn install_report_views(app: &mut App) {
    use super::super::{GameRegions, feature_dialogs, hud};

    feature_dialogs::install_notice_input_for_test(app);
    // The blessing projection only mounts into the equipment region.
    let equipment = app.world_mut().spawn(Node::default()).id();
    app.insert_resource(GameRegions {
        vitals: equipment,
        minimap: equipment,
        equipment,
        containers: equipment,
        battle: equipment,
        skills: equipment,
        vip: equipment,
        analyzers: equipment,
        chat: equipment,
        bars: equipment,
        world: equipment,
    });
    hud::install_blessings_for_test(app);
}

fn offence() -> Result<Exchange, Box<dyn std::error::Error>> {
    use wire::cyclopedia_character::combat::{CombatStat, CombatStats};

    let mut stats = CombatStats::new(CharacterTab::Offence, 1, 1, 1).map_err(|_| "combat stats")?;
    stats
        .set(CombatStat::CriticalChance, 1_000)
        .map_err(|_| "critical chance")?;
    let reply = TabView::Combat(stats)
        .encode()
        .map_err(|_| "encode offence")?;
    Ok((388, vec![8, 0, 0, 20], reply))
}

async fn open_blessings(app: &mut App) -> TestResult {
    click(app, Kind::Tab(Tab::Character(CharacterTab::Offence)))?;
    rendered(app, "Critical Chance: 0.1000%").await?;
    click(app, Kind::Blessings)
}

fn activate_label(app: &mut App, label: &str) -> TestResult {
    if label == "Kill credits" {
        // Its category is closed until the player opens it.
        click(app, Kind::Group(cyclopedia::Group::Battle))?;
    }
    let entity = app
        .world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| (text.0 == label).then_some(parent.parent()))
        .ok_or_else(|| format!("control absent: {label}"))?;
    app.world_mut().trigger(Activate { entity });
    app.update();
    Ok(())
}

#[test]
fn cyclopedia_gap_0584_renders_blessing_holdings_and_committed_death_report() -> TestResult {
    let holdings = blessings_dialog::encode_holdings(&[blessings_dialog::Holding {
        key: "oteryn:blessing.twist_of_fate".into(),
        held: true,
        store_copies: 2,
    }])
    .ok_or("encode holdings")?;
    let details = include_bytes!(
        "../../../../../../crates/client-ui/src/features/0503-blessings-dialog/fixtures/server-reply.bin"
    );
    let retained = DeathProtection {
        occurrence: id(6),
        consumed: vec![],
    };
    let retained_receipt = DeathProtectionReply(Some(retained.clone()))
        .encode()
        .ok_or("encode retained receipt")?;
    let retained_report = DeathReportReply(Some(DeathReport {
        protection: retained,
        death_type: DeathType::Pve,
        experience_lost: 42,
    }))
    .encode()
    .ok_or("encode retained report")?;
    let report = DeathReportReply(Some(DeathReport {
        protection: protection(),
        death_type: DeathType::Pvp,
        experience_lost: 1234,
    }))
    .encode()
    .ok_or("encode death report")?;
    play_reports(
        &[
            199,
            382,
            503,
            584,
            wire::actor_spell::CAPABILITY_DEATH_OCCURRENCE_V1,
        ],
        vec![
            (664, vec![], retained_receipt),
            (6331, vec![], retained_report),
            general(legacy_stats()),
            offence()?,
            (6330, vec![], holdings),
            (388, vec![134], details.to_vec()),
            (6331, vec![], report),
        ],
        async |app, outbox| {
            rendered(app, "Level: 42").await?;
            open_blessings(app).await?;
            rendered(app, "Store copies: 2").await?;
            // The count is rendered into the actual HUD details opened by the Ankh action.
            let ankh = app
                .world_mut()
                .query::<(Entity, &Text)>()
                .iter(app.world())
                .find_map(|(entity, text)| (text.0 == "Ankh — blessing details").then_some(entity))
                .ok_or("Ankh details control absent")?;
            app.world_mut().trigger(Activate { entity: ankh });
            app.update();
            assert!(
                app.world_mut()
                    .query::<(&Text, &Node)>()
                    .iter(app.world())
                    .any(|(text, node)| node.display == Display::Flex
                        && text.0.contains("Store copies: 2"))
            );
            respawn(outbox, Some(id(7)));
            death_text(app, "Experience lost: 1234").await?;
            assert!(death_report(app).is_some_and(|text| text.contains("PvP")));
            Ok(())
        },
    )
}

#[test]
fn cyclopedia_gap_0595_renders_occurrence_and_pages_kill_credits() -> TestResult {
    let receipt = DeathProtectionReply(Some(protection()))
        .encode()
        .ok_or("encode receipt")?;
    let occurrence = DeathOccurrenceReply(Some(DeathOccurrence {
        occurrence: id(7),
        final_blow: FinalBlowKind::Player,
    }))
    .encode()
    .ok_or("encode occurrence")?;
    let credits: Vec<_> = (10..30)
        .map(|n| kill_credits::PlayerKillCredit {
            occurrence: id(n),
            victim: id(n + 30),
            at_unix_ms: 1_700_000_000_000 + i64::from(n),
            final_blow: true,
        })
        .collect();
    let next = kill_credits::PlayerKillCredit {
        final_blow: false,
        ..credits[0]
    };
    play_reports(
        &[
            199,
            382,
            595,
            wire::actor_spell::CAPABILITY_DEATH_OCCURRENCE_V1,
        ],
        vec![
            (664, vec![], vec![0]),
            general(legacy_stats()),
            (664, vec![], receipt),
            (6352, vec![], occurrence),
            (
                6354,
                vec![0, 0, 20],
                kill_credits::encode_reply(&credits).ok_or("encode credits")?,
            ),
            (
                6354,
                vec![20, 0, 20],
                kill_credits::encode_reply(&[next]).ok_or("encode next page")?,
            ),
        ],
        async |app, outbox| {
            rendered(app, "Level: 42").await?;
            respawn(outbox, Some(id(7)));
            death_text(app, "Final blow: Player").await?;
            app.world_mut()
                .write_message(bevy::input::keyboard::KeyboardInput {
                    key_code: KeyCode::Enter,
                    logical_key: bevy::input::keyboard::Key::Enter,
                    state: bevy::input::ButtonState::Pressed,
                    text: None,
                    repeat: false,
                    window: Entity::PLACEHOLDER,
                });
            app.update();
            activate_label(app, "Kill credits")?;
            rendered(app, "Victim").await?;
            assert!(texts(app).iter().any(|text| text == "Final blow"));
            click(app, Kind::Next)?;
            rendered(app, "Assist").await?;
            Ok(())
        },
    )
}

#[test]
fn cyclopedia_gap_0584_preserves_legacy_blessings_and_death_bytes() -> TestResult {
    let summary = vec![6, 0, 1, 2, 3]; // Store Summary tag, zero blessings, three resource counts.
    let mut receipt = vec![1];
    receipt.extend_from_slice(&id(7));
    receipt.push(0); // No consumed blessings.
    play_reports(
        &[199, 382],
        vec![
            (664, vec![], receipt),
            general(legacy_stats()),
            offence()?,
            (388, vec![6, 0, 0, 20], summary),
        ],
        async |app, outbox| {
            rendered(app, "Level: 42").await?;
            open_blessings(app).await?;
            rendered(app, "You are not protected by any blessing.").await?;
            respawn(outbox, None);
            death_text(app, "Protection details are unavailable for this death.").await?;
            let report = death_report(app).ok_or("death report")?;
            assert!(!report.contains("No blessings or Twist of Fate"));
            assert!(report.contains("Exact experience, skill and item losses are unavailable."));
            Ok(())
        },
    )
}

#[path = "batch9_death_window_cases.rs"]
mod batch9_death_window_cases;
#[path = "death_hud_cases.rs"]
mod death_hud_cases;
