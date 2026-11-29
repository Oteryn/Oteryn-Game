//! Captures the native-client projection inputs for SCENARIO_MATRIX M11a.
use super::*;
use oteryn_dev_client::{ChatIntent, ChatSpeechMode, SessionEvent};
use oteryn_protocol_oteryn::{actor_spell, world_spatial};

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::observe(capture(clients)).await {
        Ok(()) => {
            evidence("e2e_all scenario=M11a.client status=CAPTURED evidence=levitate-up-down")
        }
        Err(error) => evidence(&format!(
            "e2e_all scenario=M11a.client status=FAIL evidence={error}"
        )),
    }
}

async fn capture(clients: &SeamClients<'_>) -> TestResult {
    let directory = std::env::var_os("E2E_ALL_CAPTURE_DIR")
        .ok_or("M11a.client requires a fresh capture directory")?;
    let directory = Path::new(&directory).join("m11a");
    std::fs::create_dir(&directory)?;
    let mut client = full_row_m11a::eligible_client(clients, 0xb3, 0, "M11a.client").await?;
    let mut captures = Vec::new();
    for (name, words) in [("up", "exani hur up"), ("down", "exani hur down")] {
        client.take_events();
        let reply = client
            .chat(&ChatIntent::Say {
                mode: ChatSpeechMode::Say,
                text: words.into(),
            })
            .await?;
        if reply.status != CommandStatus::Accepted
            || reply.disposition != oteryn_dev_client::ChatDisposition::Ok
        {
            evidence(&format!(
                "M11A_REFUSAL command={words} command_id={} server_sequence={} disposition={:?}",
                reply.command_id, reply.result_server_sequence, reply.disposition,
            ));
            return Err(format!("asserted Levitate cast refused: {reply:?}").into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
        let events = client.take_events();
        full_row_m11a::check_collateral(&events)?;
        let spatial = events.iter().find_map(|event| match event {
            SessionEvent::WorldSpatial(delta) => Some(delta.value),
            SessionEvent::WorldSpatialEntities(delta) => {
                Some(world_spatial::WorldSpatialObservation {
                    content_generation: delta.value.content_generation,
                    actor_position: delta.value.actor_position,
                })
            }
            _ => None,
        });
        let vitals = events.iter().find_map(|event| match event {
            SessionEvent::ActorVitals(delta) => Some(delta.value),
            _ => None,
        });
        captures.push((name, reply.status, spatial, vitals));
        let deadline = tokio::time::Instant::now() + Duration::from_millis(2_100);
        while tokio::time::Instant::now() < deadline {
            client.service_liveness(Duration::from_millis(100)).await?;
            full_row_m11a::check_collateral(&client.take_events())?;
        }
    }

    full_row_m11a::logout(&mut client).await?;
    full_row_m11a::check_collateral(&client.take_events())?;
    write_captures(&directory, &captures)
}

fn write_captures(
    directory: &Path,
    captures: &[(
        &str,
        CommandStatus,
        Option<world_spatial::WorldSpatialObservation>,
        Option<actor_spell::ActorVitals>,
    )],
) -> TestResult {
    let mut expected = String::new();
    for (name, status, spatial, vitals) in captures {
        let spatial = spatial.ok_or_else(|| format!("{name} had no spatial delta"))?;
        let vitals = vitals.ok_or_else(|| format!("{name} had no vitals delta"))?;
        std::fs::write(
            directory.join(format!("m11a-{name}-spatial.bin")),
            world_spatial::encode_world_spatial(&spatial),
        )?;
        std::fs::write(
            directory.join(format!("m11a-{name}-vitals.bin")),
            actor_spell::encode_actor_vitals(&vitals)
                .map_err(|error| format!("encode {name} vitals: {error:?}"))?,
        )?;
        expected.push_str(&format!(
            "{name} {status:?} {} {} {} {} {}\n",
            spatial.actor_position.x,
            spatial.actor_position.y,
            spatial.actor_position.floor,
            vitals.mana,
            vitals.soul
        ));
    }
    std::fs::write(directory.join("m11a-expected.txt"), expected)?;
    Ok(())
}
