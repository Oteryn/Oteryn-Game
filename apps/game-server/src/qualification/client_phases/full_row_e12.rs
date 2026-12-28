//! E12 full-row player scenario, derived from the E12 audit/matrix and the native owners.
//!
//! Prove the lamp, summon, outfit, Banker and Cook lifecycle through the admitted player.
//! Read the live gourmet bonus and active hireling after a fresh admission, then return the
//! hireling to the Inbox and prove its inactive outfit and lamp after another fresh admission.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::hireling::management;

#[path = "hireling_food_readback.rs"]
pub(super) mod hireling_food_readback;
#[path = "hireling_lifecycle_checks.rs"]
pub(super) mod hireling_lifecycle_checks;

use hireling_lifecycle_checks as lifecycle;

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
) -> Result<(u64, CommandStatus, Option<management::Reply>), StepFailure> {
    let response = client
        .session_mut()
        .settled_reply(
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
    Ok((response.command_id, response.status, reply))
}

pub(super) async fn talk(
    client: &mut DevClientSession,
    npc: oteryn_dev_client::EntityRef,
    text: &str,
) -> TestResult<(u64, oteryn_protocol_oteryn::npc_service::NpcConversation)> {
    use oteryn_protocol_oteryn::npc_service as wire;
    let payload = wire::encode_npc_talk_intent(&wire::NpcTalkIntent {
        npc_actor: npc,
        text: text.into(),
    })
    .map_err(|error| format!("encode {text} talk: {error:?}"))?;
    let result = client
        .session_mut()
        .settled_reply(
            wire::CAPABILITY_NPC_SERVICE_V1,
            wire::COMMAND_TYPE_NPC_TALK_INTENT,
            &payload,
        )
        .await?;
    if result.status != CommandStatus::Accepted
        || wire::decode_npc_intent_result(&result.payload) != Ok(wire::NpcIntentDisposition::Ok)
    {
        return Err(format!("hireling talk {text} failed: {result:?}").into());
    }
    let delta = client
        .session_mut()
        .read_gated_delta(
            wire::STATE_DOMAIN_NPC_CONVERSATION,
            wire::DELTA_TYPE_NPC_CONVERSATION_V1,
        )
        .await?;
    let conversation = wire::decode_npc_conversation(&delta.payload)
        .map_err(|error| format!("decode {text} dialogue: {error:?}"))?;
    if delta.server_sequence <= result.server_sequence
        || conversation.open.map(|(actor, _)| actor) != Some(npc)
        || conversation.lines.is_empty()
    {
        return Err(format!("missing live dialogue for {text}: {conversation:?}").into());
    }
    Ok((result.command_id, conversation))
}

async fn journey(clients: &SeamClients<'_>) -> Result<(), StepFailure> {
    let mut client = connect_world(clients, 0xe1)
        .await
        .map_err(|error| step_failure(1, "fresh-player-admission", error))?;
    if !client
        .selected_capabilities()
        .contains(&management::CAPABILITY_HIRELING_MANAGEMENT_V1)
    {
        return Err(step_failure(
            1,
            "activated-hireling-capability",
            "capability 250 was not selected".into(),
        ));
    }

    let (_, status, reply) = management_command(&mut client, management::Request::List).await?;
    let listed = match (status, reply) {
        (CommandStatus::Accepted, Some(management::Reply::State(entries))) => {
            match entries.as_slice() {
                [entry] if entry.position.is_none() => entry.clone(),
                _ => {
                    return Err(step_failure(
                        1,
                        "one-inactive-owned-hireling",
                        format!("List returned {entries:?}").into(),
                    ));
                }
            }
        }
        (status, reply) => {
            return Err(step_failure(
                1,
                "player-obtainable-owned-house-and-hireling-lamp",
                format!("{status:?}/{reply:?}").into(),
            ));
        }
    };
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
        .map_err(|error| step_failure(2, "settled-house", error))?;
    let mut db = hireling_food_readback::database(clients)
        .await
        .map_err(|error| step_failure(2, "durable-hireling-readback", error))?;

    let (active, npc) = lifecycle::summon_and_outfit(&mut db, &mut client, world, &house, &listed)
        .await
        .map_err(|error| step_failure(2, "lamp-summon-and-outfit-lifecycle", error))?;
    let meal_command =
        lifecycle::bank_and_cook(&mut db, &mut client, &house.row.house, active.hireling, npc)
            .await
            .map_err(|error| step_failure(3, "live-banker-and-cook-services", error))?;
    hireling_food_readback::finish(clients, world, &mut db, client, house, active, meal_command)
        .await
        .map_err(|error| step_failure(4, "retrieve-use-relog-and-return-to-lamp", error))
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
