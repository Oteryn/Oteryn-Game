//! The one lookup of a published NPC on the wire. NPCs wander, so an actor is matched
//! by its display name within its authored wander radius, never by its placement tile.
use super::*;
use oteryn_dev_client::{DevClientSession, EntityKind, EntityRef};
use oteryn_protocol_oteryn::npc_service::TALK_RANGE_TILES;
use oteryn_world_bundle::npc::{Npc, Placement};

/// The widest authored NPC wander radius (`content/behaviors`); almost all use two tiles.
const WANDER_RADIUS: u32 = 4;
/// How far the approach to a wandered NPC may lead around counters and corners.
const APPROACH_WINDOW: u16 = 12;

fn letters(text: &str) -> impl Iterator<Item = char> + '_ {
    text.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|letter| letter.to_ascii_lowercase())
}

/// The server shows the authored display name, or else the key's words in title case.
/// Authored names differ from the key only in punctuation or in a dropped site suffix
/// (`captain_max_calassa` is shown as "Captain Max").
fn shows_name_of(key: &str, shown: &str) -> bool {
    let shown: String = letters(shown).collect();
    let mut prefix = String::new();
    !shown.is_empty()
        && key
            .rsplit('.')
            .next()
            .unwrap_or(key)
            .split('_')
            .any(|word| {
                prefix.extend(letters(word));
                prefix == shown
            })
}

fn within(a: TilePos, b: TilePos, range: u32) -> bool {
    a.floor == b.floor && u32::from(a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))) <= range
}

fn in_wander_area(at: TilePos, placements: &[Placement]) -> bool {
    placements.iter().any(|placement| {
        let home = TilePos {
            x: placement.x,
            y: placement.y,
            floor: placement.floor,
        };
        within(at, home, WANDER_RADIUS)
    })
}

/// Returns the live actor of `npc` once it is within talk range. The caller has walked to
/// the placement; the last steps follow the NPC to where it wandered.
pub(super) async fn live_npc(
    client: &mut DevClientSession,
    world: &BundleWorld,
    npc: &Npc,
) -> TestResult<EntityRef> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    verdict::Harness::global().bounded_wait(deadline, "NPC in talk range");
    let mut refused_step = None;
    loop {
        let here = tile(client.world_spatial().actor_position)?;
        let seen = client.world_entities().and_then(|entities| {
            entities
                .iter()
                .filter(|entry| {
                    entry.kind == EntityKind::Npc
                        && entry.display_name.is_some_and(|name| {
                            name.as_str()
                                .is_ok_and(|name| shows_name_of(&npc.key, name))
                        })
                })
                .filter_map(|entry| Some((entry.entity, tile(entry.position).ok()?)))
                .filter(|(_, at)| at.floor == here.floor && in_wander_area(*at, &npc.placements))
                .min_by_key(|(_, at)| at.x.abs_diff(here.x).max(at.y.abs_diff(here.y)))
        });
        if let Some((actor, at)) = seen {
            if within(here, at, TALK_RANGE_TILES) {
                return Ok(actor);
            }
            let blocked = visible_blocking_tiles(client);
            let step = route_with_landings(
                here,
                |cell| within(cell, at, TALK_RANGE_TILES),
                |cell| !blocked.contains(&cell) && within(cell, here, u32::from(APPROACH_WINDOW)),
                |cell, direction| destination(world, cell, direction),
            )
            .and_then(|path| path.first().copied());
            if let Some(direction) = step
                && tokio::time::Instant::now() < deadline
            {
                // Someone may step onto the tile first: look again until the deadline.
                match walk(client, world, &[direction]).await {
                    Ok(()) => continue,
                    Err(error) => refused_step = Some(error.to_string()),
                }
            }
        }
        if tokio::time::Instant::now() >= deadline {
            let visible: Vec<_> = client
                .world_entities()
                .into_iter()
                .flat_map(|entities| entities.iter())
                .filter(|entry| entry.kind == EntityKind::Npc)
                .map(|entry| (entry.display_name, entry.position))
                .collect();
            return Err(format!(
                "npc={} observed=not-in-talk-range from={here:?} visible={visible:?} refused_step={refused_step:?}",
                npc.key
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

/// Says goodbye after a purchase and waits for the closed conversation. A greeting inside an open
/// conversation publishes no conversation update, so a second purchase from the same seller would
/// otherwise wait for one that never comes.
pub(super) async fn say_goodbye(
    client: &mut oteryn_dev_client::DevClientSession,
    npc_actor: oteryn_dev_client::EntityRef,
) -> TestResult<Vec<String>> {
    use oteryn_protocol_oteryn::npc_service as npc;
    let intent = npc::NpcTalkIntent {
        npc_actor,
        text: "bye".into(),
    };
    let payload = npc::encode_npc_talk_intent(&intent)
        .map_err(|error| format!("goodbye intent: {error:?}"))?;
    let reply = character_prep::command_unless_busy(
        client,
        npc::CAPABILITY_NPC_SERVICE_V1,
        npc::COMMAND_TYPE_NPC_TALK_INTENT,
        &payload,
    )
    .await?;
    let said = npc::decode_npc_intent_result(&reply.payload);
    if said != Ok(npc::NpcIntentDisposition::Ok) {
        return Err(format!("goodbye refused: {said:?}").into());
    }
    let delta = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let delta = client
                .session_mut()
                .read_gated_delta(npc::STATE_DOMAIN_NPC_CONVERSATION, 1)
                .await?;
            if delta.server_sequence > reply.server_sequence {
                break Ok::<_, Box<dyn std::error::Error>>(delta);
            }
        }
    })
    .await
    .map_err(|_| "goodbye has no conversation update")??;
    let conversation = npc::decode_npc_conversation(&delta.payload)
        .map_err(|error| format!("goodbye conversation: {error:?}"))?;
    if let Some(open) = conversation.open {
        return Err(format!("goodbye left the conversation open: {open:?}").into());
    }
    Ok(conversation.lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_matches_its_key_with_or_without_a_site_suffix() {
        for (key, shown) in [
            ("oteryn:npc.sam", "Sam"),
            ("oteryn:npc.king_tibianus", "King Tibianus"),
            ("oteryn:npc.baa_leal", "Baa'Leal"),
            ("oteryn:npc.eustacios_spy_rat", "Eustacio's Spy Rat"),
            ("oteryn:npc.captain_max_calassa", "Captain Max"),
        ] {
            assert!(shows_name_of(key, shown), "{key} {shown}");
        }
        for (key, shown) in [
            ("oteryn:npc.sam", "Samuel"),
            ("oteryn:npc.samuel", "Sam"),
            ("oteryn:npc.king_tibianus", "Tibianus"),
            ("oteryn:npc.sam", "..."),
        ] {
            assert!(!shows_name_of(key, shown), "{key} {shown}");
        }
    }

    #[test]
    fn a_wandered_npc_stays_within_its_radius_on_its_floor() {
        let placement = Placement {
            x: 100,
            y: 100,
            floor: -7,
            direction: oteryn_world_bundle::npc::Direction::South,
        };
        let at = |x, y, floor| TilePos { x, y, floor };
        assert!(in_wander_area(at(102, 98, -7), &[placement]));
        assert!(!in_wander_area(at(105, 100, -7), &[placement]));
        assert!(!in_wander_area(at(100, 100, -6), &[placement]));
    }
}
