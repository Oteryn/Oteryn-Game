//! Captures the native-client projection inputs for SCENARIO_MATRIX M11a.
use super::*;
use oteryn_dev_client::{ChatIntent, ChatSpeechMode, SessionEvent};
use oteryn_protocol_oteryn::{actor_spell, world_spatial};

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::observe(capture(clients)).await {
        Ok(()) => evidence("e2e_all scenario=M11a.client status=CAPTURED evidence=levitate-up-and-down"),
        Err(error) => evidence(&format!(
            "e2e_all scenario=M11a.client status=FAIL evidence={error}"
        )),
    }
}

async fn capture(clients: &SeamClients<'_>) -> TestResult {
    let (accounts, characters) =
        character_prep::dedicated_slots(clients, &[(1, "NODE_BOOT_M11A_CLIENT_ACCOUNT")]).await?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let client = connect_world(clients, 0xb3).await?;
    let mut client = provisioning::provision_profile(client, clients, 1, 12, "levitate").await?;
    let mut captures = Vec::new();
    for (name, words) in [("up", "exani hur up"), ("down", "exani hur down")] {
        client.take_events();
        let reply = client
            .chat(&ChatIntent::Say {
                mode: ChatSpeechMode::Say,
                text: words.into(),
            })
            .await?;
        let (mut spatial, mut vitals) = (None, None);
        // A missing delta is reported by `write_captures`.
        let _ = super::character_prep::await_state(
            &mut client,
            "M11a spatial and vitals deltas",
            |_, events| {
                for event in events {
                    match event {
                        SessionEvent::WorldSpatial(delta) => {
                            spatial.get_or_insert(delta.value);
                        }
                        SessionEvent::WorldSpatialEntities(delta) => {
                            spatial.get_or_insert(world_spatial::WorldSpatialObservation {
                                content_generation: delta.value.content_generation,
                                actor_position: delta.value.actor_position,
                            });
                        }
                        SessionEvent::ActorVitals(delta) => {
                            vitals.get_or_insert(delta.value);
                        }
                        _ => {}
                    }
                }
                (spatial.is_some() && vitals.is_some()).then_some(())
            },
        )
        .await;
        captures.push((name, reply.status, spatial, vitals));
        let deadline = tokio::time::Instant::now() + Duration::from_millis(2_100);
        while tokio::time::Instant::now() < deadline {
            client.service_liveness(Duration::from_millis(100)).await?;
            client.take_events();
        }
    }

    let directory =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("E2E_ALL_CAPTURE_DIR is not set")?;
    write_captures(Path::new(&directory), &captures)?;
    super::full_row_p05::logout_after_combat(&mut client).await
}

fn write_captures(
    directory: &Path,
    captures: &[(&str, CommandStatus, Option<world_spatial::WorldSpatialObservation>, Option<actor_spell::ActorVitals>)],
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
