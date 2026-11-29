use super::{PlayView, Stepper, TileCoord, play_channel, session_initialize, session_stepper};
use crate::combat_input::PlayCommand;
use oteryn_protocol_oteryn::{GameSessionId, chat::ChatDisposition};
use oteryn_session::{
    Admission, CLIENT_SUPPORTED_CAPABILITIES, CharacterId, CommandStatus, Session, read_frame,
};
use sha2::{Digest, Sha256};
use std::{path::PathBuf, time::Duration};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

#[tokio::test]
#[ignore = "requires this invocation's live W20b capture"]
async fn e2e_w20b_light_spell_replay() -> TestResult {
    let root = PathBuf::from(std::env::var("OTERYN_W20B_CAPTURE_DIR")?);
    let run_id = std::env::var("OTERYN_W20B_CAPTURE_ID")?;
    if run_id.len() != 32 || std::fs::read_to_string(root.join("run-id"))? != run_id {
        return Err("W20b capture ID mismatch".into());
    }
    let read = |file: &str, key: &str| -> TestResult<Vec<u8>> {
        let bytes = std::fs::read(root.join(file))?;
        let digest: String = Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if bytes.is_empty() || digest != std::env::var(key)? {
            return Err(format!("W20b capture missing or changed: {file}").into());
        }
        Ok(bytes)
    };
    let identity = read("identity.bin", "OTERYN_W20B_IDENTITY_SHA")?;
    let (character, cast_session) = identity
        .split_at_checked(16)
        .filter(|(_, session)| session.len() == 16)
        .ok_or("W20b invalid captured identity")?;
    let character = CharacterId::decode(character)?;
    let cast_session = GameSessionId::decode(cast_session)?;
    let server = read("server.wire", "OTERYN_W20B_SERVER_SHA")?;
    let commands = read("client.wire", "OTERYN_W20B_CLIENT_SHA")?;
    let mut remaining = server.as_slice();
    let mut outgoing = Vec::new();
    let transport = tokio::io::join(&mut remaining, &mut outgoing);
    let mut session = Session::admit(
        transport,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: character,
            admission_material: b"offline-replay",
            client_build_id: "oteryn-dev-client/world-qualification",
            supported_capabilities: CLIENT_SUPPORTED_CAPABILITIES,
            deadline: Duration::from_secs(3),
        },
    )
    .await?;
    if session.join_snapshot().game_session_id != cast_session {
        return Err("W20b replay admission differs from the captured cast session".into());
    }

    let caster_id = *session
        .world_entities()
        .ok_or("W20b replay entities absent")?
        .own_identity();
    let position = session.world_spatial().actor_position;
    let caster = TileCoord::new(position.x, position.y);
    let mut view = PlayView::new(caster, position.floor, &[])?;
    let (link, mut input, outbox) = play_channel();
    session_initialize::initialize_admission(&session, &outbox)?;
    let mut held = Vec::new();
    session_stepper::publish(&mut session, &outbox, &mut held);
    view.tick(&link)
        .map_err(|end| format!("W20b initial scene: {end:?}"))?;
    let initial_vitals = *view.actor_vitals().ok_or("W20b initial vitals absent")?;
    let expected_vitals = oteryn_session::ActorVitals {
        mana: initial_vitals
            .mana
            .checked_sub(20)
            .ok_or("W20b insufficient mana")?,
        ..initial_vitals
    };
    let has_light = |view: &PlayView| {
        let scene = view.scene();
        let tile_px = scene.view().tile_px() as f32;
        let [x, y] = scene.view().tile_to_screen(caster);
        let center = [x + tile_px / 2.0, y + tile_px / 2.0];
        scene
            .sprites()
            .lighting
            .sources
            .iter()
            .filter(|source| {
                source.position == center
                    && source.radius == 6.0 * tile_px
                    && source.color == [255; 3]
            })
            .count()
    };
    if has_light(&view) != 0 {
        return Err("W20b scene already displays the cast light".into());
    }

    link.chat_composer(false, "utevo lux".into());
    link.chat_request(oteryn_client_ui::chat::Mode::Say, "");
    if !link.chat_panel().pending {
        return Err("W20b native chat submission produced no command".into());
    }
    let PlayCommand::ChatPublic(intent) = input.try_recv()? else {
        return Err("W20b native chat produced a different command".into());
    };
    let reply = session.chat_public(&intent).await?;
    if reply.status != CommandStatus::Accepted
        || reply.disposition != ChatDisposition::Ok
        || reply.wait_seconds != 0
    {
        return Err(format!("W20b replay cast refused: {reply:?}").into());
    }
    outbox.chat_result(&intent, &reply);
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let events = session.take_events();
            for delta in events
                .iter()
                .filter_map(oteryn_session::SessionEvent::actor_vitals)
            {
                if delta.value != expected_vitals {
                    return Err(format!("W20b incorrect mana publication: {delta:?}").into());
                }
            }
            outbox.push(events);
            session_stepper::publish(&mut session, &outbox, &mut held);
            view.tick(&link)
                .map_err(|end| format!("W20b scene refresh: {end:?}"))?;
            let caster = session
                .visible_appearances()
                .into_iter()
                .find(|entry| entry.entity.entity.identity == caster_id)
                .ok_or("W20b replay caster absent")?;
            if caster.entity.position != position {
                return Err("W20b caster moved during the Light command".into());
            }
            if let Some(light) = caster.light
                && (light != (6, 215) || has_light(&view) != 1)
            {
                return Err("W20b first caster light did not render the expected point".into());
            }
            if caster.light == Some((6, 215)) && view.actor_vitals() == Some(&expected_vitals) {
                return Ok::<_, Box<dyn std::error::Error>>(());
            }
            session.service_next_push(Duration::from_secs(3)).await?;
        }
    })
    .await??;

    let logout = session.logout().await?;
    session.drain_through_logout(logout).await?;
    drop(session);
    let mut sent = outgoing.as_slice();
    read_frame(&mut sent).await?; // The capture excludes the admission ticket.
    if !remaining.is_empty() || sent != commands {
        return Err("W20b replay frame chain differs from this journey".into());
    }
    println!(
        "W20B_REPLAY run_id={run_id} status=PASS light=6:215 rendered_mana={}",
        expected_vitals.mana,
    );
    Ok(())
}
