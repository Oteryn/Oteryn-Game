//! G19 battle list metadata query (capability 17, command 740).
//! 1. Admit both provisioned characters and wait until each sees the other.
//! 2. Each queries the metadata of the other player entity plus an unknown entity: the server
//!    must fill in the other player's vocation and answer nothing for the unknown reference.
//! 3. Require both first logout intents to be accepted.

use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::EntityRef;
use oteryn_dev_client::native_session::SessionEvent;
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::battle_metadata as wire;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(120), verdict::observe(journey(clients)))
            .await;
    let (status, detail) = match result {
        Ok(Ok(())) => (
            "PASS",
            "battle-metadata-vocation-for-visible-players".to_owned(),
        ),
        Ok(Err(error)) => ("FAIL", compact(&error.to_string())),
        Err(_) => ("FAIL", "step=journey-observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=G19.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn compact(value: &str) -> String {
    let joined = value.split_whitespace().collect::<Vec<_>>().join("-");
    joined.chars().take(400).collect()
}

const CAPABILITY: u32 = 17;

pub(super) fn own(client: &DevClientSession) -> TestResult<EntityRef> {
    let entities = client
        .world_entities()
        .ok_or("step=admit observed=no-entity-view")?;
    entities
        .iter()
        .find(|entry| entry.entity.identity == *entities.own_identity())
        .map(|entry| entry.entity)
        .ok_or_else(|| "step=admit observed=own-entity-absent".into())
}

fn seen(client: &DevClientSession, identity: [u8; 16]) -> Option<EntityRef> {
    client
        .world_entities()?
        .iter()
        .find(|entry| entry.entity.identity == identity)
        .map(|entry| entry.entity)
}

pub(super) fn check_events(client: &mut DevClientSession) -> TestResult {
    let duplicates = client.session_mut().take_duplicate_outcomes();
    if !duplicates.is_empty() {
        return Err(
            format!("unexpected duplicate battle metadata outcomes: {duplicates:?}").into(),
        );
    }
    for event in client.take_events() {
        match event {
            SessionEvent::Inventory(_)
            | SessionEvent::ContainerViews(_)
            | SessionEvent::OpenContainer(_)
            | SessionEvent::AchievementEarned(_)
            | SessionEvent::ItemEffects(_) => {
                return Err(format!(
                    "unexpected publication during read-only battle metadata: {event:?}"
                )
                .into());
            }
            _ => {}
        }
    }
    Ok(())
}

async fn pump(a: &mut DevClientSession, b: &mut DevClientSession) -> TestResult {
    a.service_liveness(Duration::from_millis(25)).await?;
    b.service_liveness(Duration::from_millis(25)).await?;
    check_events(a)?;
    check_events(b)
}

/// Wait for both admitted handles to be published and bind their exact generations.
async fn see_each_other(
    a: &mut DevClientSession,
    b: &mut DevClientSession,
) -> TestResult<(EntityRef, EntityRef)> {
    let a_ref = own(a)?;
    let b_ref = own(b)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
    loop {
        if seen(a, b_ref.identity) == Some(b_ref) && seen(b, a_ref.identity) == Some(a_ref) {
            return Ok((a_ref, b_ref));
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("expected mutual visibility of {a_ref:?} and {b_ref:?}").into());
        }
        pump(a, b).await?;
    }
}

fn unknown_entity() -> EntityRef {
    EntityRef {
        identity: [0x5a; 16],
        generation: 1,
    }
}

/// The World bootstrap creates these two characters with NODE_BOOT_PROFILE.
pub(super) fn provisioned_family() -> TestResult<u8> {
    // Global Battle List filters use vocation families. These are command 740's
    // wire discriminants for those families, using the declared bootstrap input.
    // https://tibia.fandom.com/wiki/Battle_Window
    let profile = std::env::var("NODE_BOOT_PROFILE")?;
    match profile.as_str() {
        "sorcerer" => Ok(1),
        "druid" => Ok(2),
        "paladin" => Ok(3),
        "knight" | "explorer" => Ok(4),
        "monk" => Ok(5),
        _ => Err(format!("unsupported G19 bootstrap profile {profile:?}").into()),
    }
}

fn judge(rows: &[wire::PlayerMetadata], player: EntityRef, expected: u8) -> TestResult {
    let expected = [
        wire::PlayerMetadata {
            entity: player,
            vocation: Some(expected),
            same_guild: Some(false),
        },
        wire::PlayerMetadata {
            entity: unknown_entity(),
            vocation: None,
            same_guild: None,
        },
    ];
    if rows != expected {
        return Err(format!("battle metadata got {rows:?}, expected {expected:?}").into());
    }
    Ok(())
}

async fn ask(
    client: &mut DevClientSession,
    player: EntityRef,
) -> TestResult<Vec<wire::PlayerMetadata>> {
    let payload = wire::encode_query(&[player, unknown_entity()])
        .ok_or("step=metadata observed=query-encode")?;
    let reply = client
        .session_mut()
        .gated_command(
            CAPABILITY,
            wire::COMMAND_TYPE_BATTLE_METADATA_QUERY,
            &payload,
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "battle metadata refused command_id={} server_sequence={} status={:?}",
            reply.command_id, reply.server_sequence, reply.status
        )
        .into());
    }
    let decoded =
        wire::decode_reply(&reply.payload).ok_or("battle metadata reply decode failed")?;
    check_events(client)?;
    Ok(decoded)
}

async fn body(a: &mut DevClientSession, b: &mut DevClientSession, family: u8) -> TestResult {
    let (a_ref, b_ref) = see_each_other(a, b).await?;
    judge(&ask(a, b_ref).await?, b_ref, family)?;
    judge(&ask(b, a_ref).await?, a_ref, family)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let family = provisioned_family()?;
    let mut a = connect_character(clients, 0x80, 0).await?;
    let mut b = match connect_character(clients, 0x81, 1).await {
        Ok(b) => b,
        Err(error) => {
            verdict::record_error(error.as_ref());
            let _ = verdict::observe(harness_support::asserted_logout(&mut a, clients.url)).await;
            return Err(error);
        }
    };
    let outcome = verdict::observe(body(&mut a, &mut b, family)).await;

    let closed_b = verdict::observe(harness_support::asserted_logout(&mut b, clients.url)).await;
    let closed_a = verdict::observe(harness_support::asserted_logout(&mut a, clients.url)).await;
    outcome?;
    closed_b?;
    closed_a?;
    check_events(&mut a)?;
    check_events(&mut b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_is_one_bounded_token() {
        assert_eq!(
            compact("step=a  observed=b\nneeded=c"),
            "step=a-observed=b-needed=c"
        );
        assert!(!compact(&"x ".repeat(500)).contains(' '));
        assert!(compact(&"y".repeat(900)).len() <= 400);
    }

    #[test]
    fn judge_requires_ordered_vocation_and_guild_facts_and_unknown_silence() {
        let player = EntityRef {
            identity: [1; 16],
            generation: 3,
        };
        let row = |entity, vocation| wire::PlayerMetadata {
            entity,
            vocation,
            same_guild: (entity == player).then_some(false),
        };
        let visible = || row(player, Some(2));
        let unknown = || row(unknown_entity(), None);
        assert!(judge(&[visible(), unknown()], player, 2).is_ok());
        assert!(judge(&[unknown(), visible()], player, 2).is_err());
        let mut missing_guild = visible();
        missing_guild.same_guild = None;
        assert!(judge(&[missing_guild, unknown()], player, 2).is_err());
        assert!(judge(&[visible()], player, 2).is_err());
        assert!(judge(&[visible(), unknown(), visible()], player, 2).is_err());
        let mut guild_leak = unknown();
        guild_leak.same_guild = Some(false);
        assert!(judge(&[visible(), guild_leak], player, 2).is_err());
        assert!(judge(&[row(player, None), unknown()], player, 0).is_err());
        assert!(judge(&[row(player, Some(1)), unknown()], player, 2).is_err());
        assert!(judge(&[], player, 2).is_err());
        assert!(
            judge(
                &[row(player, Some(2)), row(unknown_entity(), Some(1))],
                player,
                2
            )
            .is_err()
        );
    }
}
