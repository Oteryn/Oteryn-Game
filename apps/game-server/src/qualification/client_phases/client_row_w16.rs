//! W16 client replay capture: the player walks to the Summer 2026 NPC Wayland Smythers
//! (`TARGET_WALK`) and says `hi`, `danger`, `name`, `bye`. The driver asserts each server
//! disposition and catalogue reply, then replays the original server envelopes.
use super::*;
use oteryn_dev_client::{EntityKind, EntityRef, SessionEvent};
use oteryn_protocol_oteryn::npc_service as wire;

const NPC: &str = "oteryn:npc.wayland_smythers";
const NAME: &str = "Wayland Smythers";
// TibiaWiki's Venore placement, independent of the compiled bundle.
const VENORE: ActorPosition = ActorPosition {
    x: 32960,
    y: 32075,
    floor: 6,
};
const APPROACH: ActorPosition = ActorPosition {
    x: 32959,
    y: 32076,
    floor: 6,
};
const LANDING: ActorPosition = ActorPosition {
    x: 32959,
    y: 32075,
    floor: 6,
};

const STEPS: [(&str, &str); 4] = [
    (
        "hi",
        "Ah, a visitor. Allow me to introduce myself. Wayland Smythers, in service of science. I am here in search of esteemed heroes, such as yourself, to avert a grave {danger}.",
    ),
    (
        "danger",
        "I am but a humble messenger, sent by a scientist in desperate need. Please, {hear} me out. I have no intention to deceive you.",
    ),
    ("name", "Wayland Smythers, in service of science."),
    ("bye", "Farewell, and do be careful."),
];

fn validate_reply(
    npc: EntityRef,
    step: (&str, &str),
    conversation: &wire::NpcConversation,
) -> TestResult {
    let (text, line) = step;
    if conversation.lines.as_slice() != [line] {
        return Err(format!(
            "step={text} expected={line:?} observed={:?}",
            conversation.lines
        )
        .into());
    }
    let expected = (text != "bye").then_some((npc, wire::NpcConversationState::Open));
    if conversation.open != expected {
        return Err(format!(
            "step={text} expected={expected:?} observed={:?}",
            conversation.open
        )
        .into());
    }
    Ok(())
}

fn expect_position(step: &str, actual: ActorPosition, expected: ActorPosition) -> TestResult {
    if actual != expected {
        return Err(format!("step={step} expected={expected:?} observed={actual:?}").into());
    }
    Ok(())
}

fn is_wayland(kind: EntityKind, name: Option<&str>, position: ActorPosition) -> bool {
    kind == EntityKind::Npc && name == Some(NAME) && position == VENORE
}

type Session<S> = oteryn_dev_client::native_session::Session<S>;

async fn drive<S: oteryn_dev_client::native_session::SessionStream>(
    session: &mut Session<S>,
) -> TestResult {
    use oteryn_dev_client::{client_runtime::npc_dialogue, client_ui::npc_dialogue::DialoguePanel};
    expect_position(
        "walk-approach",
        session.world_spatial().actor_position,
        APPROACH,
    )?;
    use oteryn_dev_client::{client_runtime, client_ui::target_move};
    let mut walk = target_move::WalkState {
        selected: true,
        ..Default::default()
    };
    let goal = target_move::request(&mut walk, LANDING).ok_or("W16 walk control unavailable")?;
    let command = session.next_command_id();
    let reply = client_runtime::target_move::send(session, goal).await?;
    target_move::apply(&mut walk, reply);
    if reply.status != CommandStatus::Accepted
        || reply.disposition != Some(target_move::WalkDisposition::Accepted)
    {
        return Err(format!(
            "W16 walk command_id={command} server_sequence={} result={reply:?}",
            session.last_server_sequence()
        )
        .into());
    }
    tokio::time::timeout(Duration::from_secs(30), async {
        while session.world_spatial().actor_position == APPROACH {
            for event in session
                .wait_for_publication(Duration::from_secs(30))
                .await?
            {
                if let SessionEvent::WorldSpatial(delta) = event {
                    let next = delta.value.actor_position;
                    if next != APPROACH && next != LANDING {
                        return Err(format!("W16 unexpected route tile {next:?}").into());
                    }
                    target_move::progress(
                        &mut walk,
                        next,
                        Duration::ZERO,
                        std::time::Instant::now(),
                    );
                }
            }
        }
        Ok::<_, Box<dyn std::error::Error>>(())
    })
    .await??;
    expect_position(
        "target-walk-landing",
        session.world_spatial().actor_position,
        LANDING,
    )?;
    let mut actors = session
        .world_entities()
        .ok_or("W16 entity snapshot absent")?
        .iter()
        .filter(|entry| {
            is_wayland(
                entry.kind,
                entry
                    .display_name
                    .as_ref()
                    .and_then(|name| name.as_str().ok()),
                entry.position,
            )
        });
    let actor = actors.next().ok_or("W16 Wayland absent")?.entity;
    if actors.next().is_some() {
        return Err("W16 ambiguous Wayland identity".into());
    }
    drop(actors);
    let mut panel = DialoguePanel {
        selected: true,
        ..Default::default()
    };
    for step in STEPS {
        tokio::time::sleep(Duration::from_millis(260)).await;
        let command = session.next_command_id();
        let intent = panel
            .request(actor, step.0)
            .ok_or("W16 talk control unavailable")?;
        let disposition = npc_dialogue::send_talk(session, &intent).await?;
        panel.result(disposition);
        let sequence = session.last_server_sequence();
        if disposition != wire::NpcIntentDisposition::Ok {
            return Err(format!(
                "W16 talk command_id={command} server_sequence={sequence} result={disposition:?}"
            )
            .into());
        }
        let conversation = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let mut answer = None;
                for event in session.wait_for_publication(Duration::from_secs(5)).await? {
                    match event {
                        SessionEvent::NpcConversation(delta) => {
                            if sequence.checked_add(1) != Some(delta.server_sequence)
                                || answer.replace(delta.value).is_some()
                            {
                                return Err("W16 late or duplicate dialogue publication".into());
                            }
                        }
                        SessionEvent::Inventory(_)
                        | SessionEvent::ContainerViews(_)
                        | SessionEvent::OpenContainer(_)
                        | SessionEvent::NpcTradeWindow(_) => {
                            return Err("W16 collateral inventory or trade publication".into());
                        }
                        SessionEvent::WorldSpatial(delta)
                            if delta.value.actor_position != LANDING =>
                        {
                            return Err("W16 unexpected movement during dialogue".into());
                        }
                        _ => {}
                    }
                }
                if let Some(answer) = answer {
                    return Ok::<_, Box<dyn std::error::Error>>(answer);
                }
            }
        })
        .await??;
        validate_reply(actor, step, &conversation)?;
        panel.apply(conversation);
        if !panel.visible() || panel.text() != step.1 || panel.open != (step.0 != "bye") {
            return Err(format!("W16 rendered dialogue mismatch: {panel:?}").into());
        }
        expect_position(step.0, session.world_spatial().actor_position, LANDING)?;
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let fixture = character_prep::dedicated_character(clients, "NODE_BOOT_W16_ACCOUNT").await?;
    let fixture_clients = fixture.clients(clients);
    let initial = &fixture_clients;
    let mut setup = connect_character(initial, 0x89, 0).await?;
    harness_support::asserted_logout(&mut setup, initial.url).await?;
    drop(setup);
    let capture = oteryn_dev_client::WireCapture::default();
    let mut client = super::full_row_w16::stage_with_capture(
        initial,
        0x8b,
        NPC,
        APPROACH,
        Some(capture.clone()),
    )
    .await?;
    let session = client.join_snapshot().game_session_id;
    let inventory = client.inventory().cloned();
    drive(client.session_mut()).await?;
    harness_support::asserted_logout(&mut client, initial.url).await?;
    if client.inventory() != inventory.as_ref()
        || client.take_events().iter().any(|event| {
            matches!(
                event,
                SessionEvent::Inventory(_)
                    | SessionEvent::ContainerViews(_)
                    | SessionEvent::OpenContainer(_)
                    | SessionEvent::NpcConversation(_)
            )
        })
    {
        return Err("W16 unexpected inventory, container, or dialogue publication".into());
    }
    drop(client);
    let (server, commands) = capture.into_bytes()?;
    let mut database = sqlx::PgConnection::connect(initial.url).await?;
    let saved: (i32, i32, i16) = sqlx::query_as(
        "SELECT tile_x, tile_y, tile_floor FROM game_character_last_positions
         WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid",
    )
    .bind(initial.characters[0].as_slice())
    .bind(initial.world.as_slice())
    .fetch_one(&mut database)
    .await?;
    if saved != (LANDING.x, LANDING.y, LANDING.floor) {
        return Err(format!("W16 committed landing mismatch: {saved:?}").into());
    }
    let mut fresh = connect_character(initial, 0x8a, 0).await?;
    if fresh.join_snapshot().game_session_id == session {
        return Err("W16 relog reused the original session".into());
    }
    expect_position(
        "relog-walk-landing",
        fresh.world_spatial().actor_position,
        LANDING,
    )?;
    harness_support::asserted_logout(&mut fresh, initial.url).await?;
    if fresh.inventory() != inventory.as_ref() {
        return Err("W16 relog inventory mismatch".into());
    }
    let directory = Path::new(&required("NODE_BOOT_W16_CAPTURE_DIR")?).join("w16");
    std::fs::create_dir(&directory)?;
    for (name, bytes) in [
        ("server", server.as_slice()),
        ("commands", commands.as_slice()),
        ("character", initial.characters[0].as_slice()),
    ] {
        use std::io::Write;
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(directory.join(name))?
            .write_all(bytes)?;
    }
    Ok(format!("live-capture={}", directory.display()))
}

#[test]
#[ignore = "requires this invocation's live W16 capture"]
fn w16_native_dialogue_replay() -> TestResult {
    let directory = Path::new(&required("NODE_BOOT_W16_CAPTURE_DIR")?).join("w16");
    let server = std::fs::read(directory.join("server"))?;
    let commands = std::fs::read(directory.join("commands"))?;
    let character_id =
        crate::foundation::CharacterId::decode(&std::fs::read(directory.join("character"))?)?;
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(harness_support::replay_production_path(
            &server,
            &commands,
            oteryn_dev_client::native_session::Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id,
                admission_material: b"offline-replay",
                client_build_id: "oteryn-dev-client/world-qualification",
                supported_capabilities: oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES,
                deadline: Duration::from_secs(5),
            },
            async |session| {
                drive(session).await?;
                harness_support::asserted_replay_logout(session).await
            },
        ))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(120), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_all scenario=W16.client status=CAPTURED evidence={observed}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=W16.client status=FAIL evidence={}",
            error.to_string().replace(' ', "_")
        )),
        Err(_) => evidence("e2e_all scenario=W16.client status=FAIL evidence=timeout"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixture_differs_from_asserted_walk_landing() -> TestResult {
        assert!(expect_position("target-walk-landing", APPROACH, LANDING).is_err());
        expect_position("target-walk-landing", LANDING, LANDING)
    }

    #[test]
    fn wayland_requires_global_tile_npc_kind_and_exact_name() {
        assert!(is_wayland(EntityKind::Npc, Some(NAME), VENORE));
        assert!(!is_wayland(EntityKind::Npc, Some("Another NPC"), VENORE));
        assert!(!is_wayland(EntityKind::Creature, Some(NAME), VENORE));
        assert!(!is_wayland(
            EntityKind::Npc,
            Some(NAME),
            ActorPosition {
                x: 32961,
                y: 32076,
                ..VENORE
            }
        ));
    }

    #[test]
    fn dialogue_rejects_greeting_as_name_extra_lines_and_confirmation() {
        let npc = EntityRef {
            identity: [1; 16],
            generation: 1,
        };
        let mut dialogue = wire::NpcConversation {
            open: Some((npc, wire::NpcConversationState::Open)),
            lines: vec![STEPS[2].1.into()],
        };
        assert!(validate_reply(npc, STEPS[2], &dialogue).is_ok());
        dialogue.lines.push("extra".into());
        assert!(validate_reply(npc, STEPS[2], &dialogue).is_err());
        dialogue.lines = vec![STEPS[0].1.into()];
        assert!(validate_reply(npc, STEPS[2], &dialogue).is_err());
        dialogue.open = Some((npc, wire::NpcConversationState::Confirming));
        assert!(validate_reply(npc, STEPS[0], &dialogue).is_err());
        dialogue.lines = vec![STEPS[3].1.into()];
        assert!(validate_reply(npc, STEPS[3], &dialogue).is_err());
        dialogue.open = None;
        assert!(validate_reply(npc, STEPS[3], &dialogue).is_ok());
    }

    #[test]
    fn a_displaced_position_cannot_become_the_relog_baseline() {
        assert!(expect_position("after-name", LANDING, LANDING).is_ok());
        assert!(expect_position("after-name", APPROACH, LANDING).is_err());
        assert!(expect_position("relog", APPROACH, LANDING).is_err());
    }
}
