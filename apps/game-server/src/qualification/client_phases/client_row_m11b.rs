//! M11b client replay capture: records the spatial and actor-vitals payloads produced by a
//! successful Magic Rope cast for `oteryn-session`'s `Session::apply_state_delta` reducer
//! (`crates/session/src/domain_dispatch.rs`) and its `world_spatial`/`actor_vitals` accessors
//! (`crates/session/src/session_access.rs`).
use super::*;
use oteryn_dev_client::{ChatDisposition, ChatIntent, ChatSpeechMode, DevClientSession};
use oteryn_protocol_oteryn::{actor_spell, presentation, world_spatial};

const WORDS: &str = "exani tera";
const ROPE_GROUNDS: &[u32] = &[
    386, 421, 7762, 12202, 12936, 14238, 17238, 23363, 21965, 21966, 21967, 21968,
];
const ROPE_TOPS: &[u32] = &[12935];

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(180), verdict::observe(journey(clients)))
            .await;
    let status = match result {
        Ok(Ok(())) => "PASS",
        Ok(Err(error)) => {
            evidence(&format!("M11B_CLIENT_GAP observed={error}"));
            "FAIL"
        }
        Err(_) => {
            evidence("M11B_CLIENT_GAP observed=journey-timeout");
            "FAIL"
        }
    };
    evidence(&format!(
        "SEAM_EVIDENCE e2e_all scenario=M11b.client status={status} seconds={:.3}",
        started.elapsed().as_secs_f64()
    ));
}

fn rope_spots(bytes: &[u8]) -> TestResult<Vec<TilePos>> {
    let mut spots = Vec::new();
    oteryn_world_bundle::bundle::visit(bytes, |manifest, sector| {
        for tile in sector.tiles {
            if tile.items.iter().any(|item| {
                let entry = &manifest.palette[item.palette as usize];
                crate::map::palette_appearance(&entry.key).is_some_and(|id| {
                    let id = u32::from(id);
                    if entry.terrain.is_some_and(|terrain| {
                        terrain.kind == oteryn_world_bundle::bundle::TerrainKind::Ground
                    }) {
                        ROPE_GROUNDS.contains(&id)
                    } else {
                        ROPE_TOPS.contains(&id)
                    }
                })
            }) {
                spots.push(TilePos {
                    x: tile.x,
                    y: tile.y,
                    floor: sector.floor,
                });
            }
        }
        Ok(())
    })?;
    spots.sort();
    spots.dedup();
    Ok(spots)
}

async fn settle(client: &mut DevClientSession) -> TestResult {
    let until = tokio::time::Instant::now() + Duration::from_secs(3);
    while tokio::time::Instant::now() < until {
        client.service_liveness(Duration::from_millis(50)).await?;
    }
    Ok(())
}

fn write_capture(directory: &std::path::Path, name: &str, bytes: &[u8]) -> TestResult {
    use std::io::Write;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(directory.join(name))?
        .write_all(bytes)?;
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let directory = std::env::var_os("E2E_ALL_CAPTURE_DIR")
        .ok_or("M11b.client requires a fresh capture directory")?;
    let directory = std::path::Path::new(&directory);
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes.clone(),
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let spots = rope_spots(&bytes)?;
    let mut client = full_row_m11b::connect_caster(clients, "M11b.client", 0xbb).await?;
    let start = tile(client.world_spatial().actor_position)?;
    if full_row_m11b::isolated_batch() && start != full_row_m11b::APPROACH {
        return Err(format!(
            "M11b fixture entered at {start:?}, expected {:?}",
            full_row_m11b::APPROACH
        )
        .into());
    }
    let path = route(world, start, |at| {
        at == full_row_m11b::ROPE && spots.binary_search(&at).is_ok()
    })
    .ok_or("no reachable rope spot")?;
    full_row_m11b::walk_magic_rope_route(&mut client, world, &path).await?;
    if start == full_row_m11b::ROPE
        || tile(client.world_spatial().actor_position)? != full_row_m11b::ROPE
    {
        return Err("M11b approach did not move onto the fixed rope spot".into());
    }
    let before_position = *client.world_spatial();
    let before_vitals = client
        .actor_vitals()
        .cloned()
        .ok_or("missing pre-cast vitals")?;
    let cast = client
        .chat(&ChatIntent::Say {
            mode: ChatSpeechMode::Say,
            text: WORDS.into(),
        })
        .await?;
    if cast.status != CommandStatus::Accepted || cast.disposition != ChatDisposition::Ok {
        return Err("rope cast refused".into());
    }
    settle(&mut client).await?;
    let after_position = *client.world_spatial();
    let after_vitals = client
        .actor_vitals()
        .cloned()
        .ok_or("missing post-cast vitals")?;
    if tile(after_position.actor_position)? != full_row_m11b::LANDING
        || before_vitals.mana.checked_sub(20) != Some(after_vitals.mana)
    {
        return Err("rope cast did not produce expected client state".into());
    }
    // CONST_ME_TELEPORT (11), Crystal vertical-move presentation.
    let teleport_effects: Vec<_> = client
        .take_events()
        .into_iter()
        .filter_map(|event| match event {
            oteryn_dev_client::SessionEvent::Presentation(delta)
                if delta.server_sequence > cast.result_server_sequence =>
            {
                Some(delta.value)
            }
            _ => None,
        })
        .flatten()
        .filter(|event| {
            matches!(event.kind, presentation::PresentationEventKind::MagicEffect {
                effect_id: 11,
                source: presentation::PresentationSource::Own,
                ..
            })
        })
        .collect();
    match teleport_effects.as_slice() {
        [event] if matches!(event.kind, presentation::PresentationEventKind::MagicEffect {
            position, ..
        } if position == after_position.actor_position) => {}
        _ => return Err(format!("rope cast command={} sequence={} expected one own teleport effect at the landing, got {teleport_effects:?}", cast.command_id, cast.result_server_sequence).into()),
    }
    let teleport_capture = presentation::encode_presentation_batch(&teleport_effects)
        .map_err(|error| format!("rope presentation codec: {error:?}"))?;
    write_capture(directory, "m11b-teleport.bin", &teleport_capture)?;
    let spatial_before = world_spatial::encode_world_spatial(&before_position);
    let spatial_after = world_spatial::encode_world_spatial(&after_position);
    let vitals_before = actor_spell::encode_actor_vitals(&before_vitals)
        .map_err(|e| format!("vitals codec: {e:?}"))?;
    let vitals_after = actor_spell::encode_actor_vitals(&after_vitals)
        .map_err(|e| format!("vitals codec: {e:?}"))?;
    write_capture(directory, "m11b-spatial-before.bin", &spatial_before)?;
    write_capture(directory, "m11b-spatial-delta.bin", &spatial_after)?;
    write_capture(directory, "m11b-vitals-before.bin", &vitals_before)?;
    write_capture(directory, "m11b-vitals-delta.bin", &vitals_after)?;
    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("cleanup logout refused".into());
    }
    Ok(())
}
