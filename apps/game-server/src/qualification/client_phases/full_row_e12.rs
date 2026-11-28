//! E12 full-row player scenario, derived from the E12 audit/matrix and the native owners.
//!
//! 1. List the character's hirelings and admit the character into their settled private house.
//! 2. Summon on a non-door house tile and obtain the live hireling NPC reference.
//! 3. Change the hireling's outfit colors and verify the active entry. Use ordinary NPC dialogue
//!    to order a carrot pie and require the cook to confirm delivery.
//! 4. Exit to the Channel. Retrieve the pie from the Inbox at a depot and use it from the backpack.
//!    Require the native consumption receipt for that same delivered item and its condition.
//! 5. Log out and freshly admit. Re-query the owned house and the exact hireling outfit and
//!    placement, then verify that the committed food condition survives the session boundary.
//!
//! List is the first command so that a missing hireling purchase is observed as an empty
//! server reply. The scenario consumes only real house ownership, hirelings and deliveries.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::hireling::{self, management};

#[path = "hireling_food_readback.rs"]
mod hireling_food_readback;

const DEADLINE: Duration = Duration::from_secs(180);

#[derive(Debug)]
struct StepFailure {
    step: u8,
    observed: String,
    need: &'static str,
    source: Option<Box<dyn std::error::Error>>,
}

impl std::fmt::Display for StepFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "step={};observed={};need={}",
            self.step,
            token(&self.observed),
            self.need
        )
    }
}

fn token(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || "-_.:,".contains(character) {
                character
            } else {
                '_'
            }
        })
        .collect()
}

async fn management_command(
    client: &mut DevClientSession,
    request: management::Request,
) -> Result<(CommandStatus, Option<management::Reply>), StepFailure> {
    let response = client
        .session_mut()
        .gated_command(
            management::CAPABILITY_HIRELING_MANAGEMENT_V1,
            management::COMMAND_TYPE_HIRELING_MANAGEMENT,
            &request.encode(),
        )
        .await
        .map_err(|error| {
            verdict::record_error(verdict::IndexedError::as_error(&error));
            StepFailure {
                step: 1,
                observed: format!("transport-{error}"),
                need: "responsive-hireling-management-route",
                source: Some(error.into()),
            }
        })?;
    let reply = management::Reply::decode_wire(&response.payload);
    Ok((response.status, reply))
}

async fn talk(
    client: &mut DevClientSession,
    npc: oteryn_dev_client::EntityRef,
    text: &str,
) -> Result<oteryn_protocol_oteryn::npc_service::NpcConversation, StepFailure> {
    use oteryn_dev_client::client_runtime::npc_shop;
    use oteryn_protocol_oteryn::npc_service as wire;
    let disposition = npc_shop::talk(
        client.session_mut(),
        &wire::NpcTalkIntent {
            npc_actor: npc,
            text: text.into(),
        },
    )
    .await
    .map_err(|error| {
        verdict::record_error(verdict::IndexedError::as_error(&error));
        StepFailure {
            step: 3,
            observed: format!("talk-{text}-transport-{error}"),
            need: "responsive-projected-hireling-dialogue",
            source: Some(error.into()),
        }
    })?;
    if disposition != wire::NpcIntentDisposition::Ok {
        return Err(StepFailure {
            step: 3,
            observed: format!("talk-{text}-disposition-{disposition:?}"),
            need: "admitted-owner-hireling-service",
            source: None,
        });
    }
    let delta = client
        .session_mut()
        .read_gated_delta(wire::STATE_DOMAIN_NPC_CONVERSATION, 1)
        .await
        .map_err(|error| {
            verdict::record_error(verdict::IndexedError::as_error(&error));
            StepFailure {
                step: 3,
                observed: format!("talk-{text}-delta-{error}"),
                need: "hireling-conversation-delta",
                source: Some(error.into()),
            }
        })?;
    wire::decode_npc_conversation(&delta.payload).map_err(|error| StepFailure {
        step: 3,
        observed: format!("talk-{text}-invalid-delta-{error:?}"),
        need: "decodable-hireling-conversation-delta",
        source: None,
    })
}

async fn journey(clients: &SeamClients<'_>) -> Result<(), StepFailure> {
    let mut client = connect_world(clients, 0xe1).await.map_err(|error| {
        verdict::record_error(verdict::IndexedError::as_error(&error));
        StepFailure {
            step: 1,
            observed: format!("admission-{error}"),
            need: "fresh-player-admission",
            source: Some(error),
        }
    })?;
    if !client
        .selected_capabilities()
        .contains(&management::CAPABILITY_HIRELING_MANAGEMENT_V1)
    {
        return Err(StepFailure {
            step: 1,
            observed: "capability-250-not-selected".into(),
            need: "activated-hireling-capability",
            source: None,
        });
    }

    let (status, reply) = management_command(&mut client, management::Request::List).await?;
    let entries = match (status, reply) {
        (CommandStatus::Accepted, Some(management::Reply::State(entries)))
            if !entries.is_empty() =>
        {
            entries
        }
        (status, reply) => {
            return Err(StepFailure {
                step: 1,
                observed: format!("status-{status:?}-reply-{reply:?}"),
                need: "player-obtainable-owned-house-and-hireling-lamp",
                source: None,
            });
        }
    };
    let owned = &entries[0];
    let world = (|| {
        let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
        let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
        load_world(
            bytes,
            &pin,
            WorldId::decode(&clients.world)?,
            ChannelId::decode(&clients.channel)?,
        )
    })()
    .map_err(|error| step_failure(2, "qualified-world-bundle", error))?;
    let house = hireling_food_readback::owned_house(clients, world, &mut client)
        .await
        .map_err(|error| step_failure(2, "settled-house-entry", error))?;
    let position = client.world_spatial().actor_position;
    let summon = hireling::Request::Summon {
        x: u16::try_from(position.x).map_err(|_| StepFailure {
            step: 2,
            observed: format!("invalid-x-{}", position.x),
            need: "house-position-in-wire-range",
            source: None,
        })?,
        y: u16::try_from(position.y).map_err(|_| StepFailure {
            step: 2,
            observed: format!("invalid-y-{}", position.y),
            need: "house-position-in-wire-range",
            source: None,
        })?,
        floor: i8::try_from(position.floor).map_err(|_| StepFailure {
            step: 2,
            observed: format!("invalid-floor-{}", position.floor),
            need: "house-position-in-wire-range",
            source: None,
        })?,
    };
    let response = client
        .session_mut()
        .gated_command(
            hireling::CAPABILITY_HIRELING_V1,
            hireling::COMMAND_TYPE_HIRELING,
            &summon.encode(),
        )
        .await
        .map_err(|error| {
            verdict::record_error(verdict::IndexedError::as_error(&error));
            StepFailure {
                step: 2,
                observed: format!("transport-{error}"),
                need: "responsive-hireling-summon-route",
                source: Some(error.into()),
            }
        })?;
    if response.status != CommandStatus::Accepted
        || hireling::decode_reply(&response.payload) != Some(true)
    {
        return Err(StepFailure {
            step: 2,
            observed: format!(
                "status-{:?}-payload-{:?}",
                response.status, response.payload
            ),
            need: "walkable-owned-house-non-door-tile",
            source: None,
        });
    }

    // The remaining lifecycle is reachable only after the real summon. Refuse to claim the
    // projected identity until the server publishes the exact durable hireling binding.
    let (status, projection) =
        management_command(&mut client, management::Request::Projection).await?;
    let npc = match projection {
        Some(management::Reply::Projection(bindings))
            if status == CommandStatus::Accepted
                && bindings
                    .iter()
                    .any(|binding| binding.hireling == owned.hireling) =>
        {
            bindings
                .into_iter()
                .find(|binding| binding.hireling == owned.hireling)
                .map(|binding| binding.entity)
                .ok_or_else(|| StepFailure {
                    step: 2,
                    observed: "projection-lost-matching-binding".into(),
                    need: "summoned-hireling-entity-projection",
                    source: None,
                })?
        }
        reply => {
            return Err(StepFailure {
                step: 2,
                observed: format!("projection-status-{status:?}-reply-{reply:?}"),
                need: "summoned-hireling-entity-projection",
                source: None,
            });
        }
    };

    let mut colors = owned.colors;
    colors[0] = u8::from(colors[0] == 0);
    let (status, outfit) = management_command(
        &mut client,
        management::Request::Outfit {
            hireling: owned.hireling,
            look_type: owned.look_type,
            colors,
        },
    )
    .await?;
    if status != CommandStatus::Accepted || outfit != Some(management::Reply::Committed) {
        return Err(StepFailure {
            step: 3,
            observed: format!("outfit-status-{status:?}-reply-{outfit:?}"),
            need: "owned-hireling-outfit-update",
            source: None,
        });
    }
    let (status, state) = management_command(&mut client, management::Request::List).await?;
    let active = match (status, state.as_ref()) {
        (CommandStatus::Accepted, Some(management::Reply::State(entries))) => {
            entries.iter().find(|entry| {
                entry.hireling == owned.hireling
                    && entry.look_type == owned.look_type
                    && entry.colors == colors
                    && entry.position.is_some()
            })
        }
        _ => None,
    }
    .cloned()
    .ok_or_else(|| StepFailure {
        step: 3,
        observed: format!("outfit-readback-{status:?}-{state:?}"),
        need: "exact-active-hireling-outfit-and-placement",
        source: None,
    })?;

    for word in ["hi", "food", "specific", hireling_food_readback::MEAL] {
        let conversation = talk(&mut client, npc, word).await?;
        if conversation.open.map(|(actor, _)| actor) != Some(npc) || conversation.lines.is_empty() {
            return Err(StepFailure {
                step: 3,
                observed: format!("talk-{word}-conversation-{conversation:?}"),
                need: "cook-service-dialogue-and-delivery",
                source: None,
            });
        }
        if word == "food"
            && conversation
                .lines
                .iter()
                .any(|line| line.contains("do not have mastery"))
        {
            return Err(StepFailure {
                step: 3,
                observed: format!("talk-food-reply-{:?}", conversation.lines),
                need: "player-obtainable-cook-hireling-skill",
                source: None,
            });
        }
        if word == hireling_food_readback::MEAL
            && !conversation
                .lines
                .iter()
                .any(|line| line.contains("delivered to your Inbox"))
        {
            return Err(StepFailure {
                step: 3,
                observed: format!("talk-carrot-pie-reply-{:?}", conversation.lines),
                need: "earned-90000-gold-and-inbox-capacity",
                source: None,
            });
        }
    }

    hireling_food_readback::finish(clients, world, client, house, active)
        .await
        .map_err(|error| step_failure(4, "retrieve-use-and-fresh-admission-readback", error))
}

fn step_failure(step: u8, need: &'static str, error: Box<dyn std::error::Error>) -> StepFailure {
    verdict::record_error(verdict::IndexedError::as_error(&error));
    StepFailure {
        step,
        observed: error.to_string(),
        need,
        source: Some(error),
    }
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(DEADLINE, verdict::observe(journey(clients))).await;
    match result {
        Ok(Ok(())) => evidence(&format!(
            "e2e_all scenario=E12.full status=PASS seconds={:.3}",
            started.elapsed().as_secs_f64()
        )),
        Ok(Err(error)) => {
            evidence(&format!("E12_GAP {error}"));
            evidence(&format!(
                "e2e_all scenario=E12.full status=FAIL seconds={:.3} evidence={error}",
                started.elapsed().as_secs_f64()
            ));
        }
        Err(_) => {
            evidence("E12_GAP step=runtime;observed=timeout;need=responsive-hireling-owner");
            evidence(&format!(
                "e2e_all scenario=E12.full status=FAIL seconds={:.3} evidence=step=runtime;observed=timeout;need=responsive-hireling-owner",
                started.elapsed().as_secs_f64()
            ));
        }
    }
}

impl std::error::Error for StepFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.source.as_deref()
    }
}

impl verdict::IndexedError for StepFailure {
    fn as_error(&self) -> &(dyn std::error::Error + 'static) {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::token;

    #[test]
    fn evidence_token_has_no_report_delimiters() {
        let encoded = token("State([]) no house");
        assert!(encoded.starts_with("State"));
        assert!(encoded.ends_with("no_house"));
        assert!(!encoded.contains(char::is_whitespace));
    }
}
