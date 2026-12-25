//! W15d — the node-boot Shrine of Guidance control.
//!
//! The full Paradox Tower and Way of the Monk journeys are exercised in dispatch's
//! `w15dq_quest_journey_readmission` PostgreSQL cases. This walk-in control verifies
//! one shrine mission against the node's real Platform admissions.
//!
//! Concrete player scenario (The Way of the Monk, Shrine of Guidance):
//! 1. Log in with a dedicated Monk whose declared seed is questline 3 and a placement near the
//!    shrine, walk to an adjacent tile at (32454, 32292, 7), and identify the authored shrine from the served bundle.
//! 2. Send native USE for that shrine. Expect an accepted/committed reply plus quest-log state
//!    advancement; the callback requires level 6, questline 3, and guidance 0 and sets guidance 1.
//! 3. Send USE again with the server's current object revision. Expect a rejected reply and no
//!    quest-log advancement because this one-way per-quest callback is no longer executable.
//! 4. Log out, obtain a fresh Platform admission, and require the same committed quest line.
use super::*;
use crate::map::view::MapFacts;
use oteryn_dev_client::client_runtime::quest_log as journal;
use oteryn_gameplay_quests::quest::{loader, log, monk_shrines};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

const SHRINE: TilePos = TilePos {
    x: 32454,
    y: 32292,
    floor: -7,
};
const APPEARANCE: u16 = 50242;

struct Row {
    started: std::time::Instant,
    step: &'static str,
}

impl Row {
    fn fail(self, observed: impl std::fmt::Display) {
        let observed = observed.to_string();
        evidence(&format!("W15D_GAP step={} observed={observed}", self.step));
        evidence(&format!(
            "SEAM_EVIDENCE e2e_all scenario=W15d.full status=FAIL seconds={:.3} evidence=step-{}:{}",
            self.started.elapsed().as_secs_f64(),
            self.step,
            observed.replace(char::is_whitespace, "_")
        ));
    }
}

pub(super) async fn run_packet(row: &'static str, clients: &SeamClients<'_>) {
    character_prep::indexed_with_dedicated_character(
        row,
        clients,
        "NODE_BOOT_W15D_ACCOUNT",
        async |clients, fixture| report(clients, fixture).await,
    )
    .await;
}

async fn report(clients: &SeamClients<'_>, fixture: &mut character_prep::PositionFixture) {
    character_prep::declare_seeded(
        "W15d.full",
        "level-100-monk,pilgrimage-questline-3,guidance-shrine-placement",
        "Prove one shrine mission; its predecessors are proven by the dispatch journeys",
    );
    let mut row = Row {
        started: std::time::Instant::now(),
        step: "admission",
    };
    let result = verdict::indexed_timeout(
        Duration::from_secs(180),
        verdict::observe(journey(&mut row, clients, fixture)),
    )
    .await;
    match result {
        Ok(Ok(())) => evidence(&format!(
            "SEAM_EVIDENCE e2e_all scenario=W15d.full status=PASS seconds={:.3}",
            row.started.elapsed().as_secs_f64()
        )),
        Ok(Err(error)) => row.fail(error),
        Err(_) => row.fail("timeout waiting for server reply/delta"),
    }
}

async fn quest_line(
    client: &mut oteryn_dev_client::DevClientSession,
    quest_index: u32,
) -> TestResult<journal::QuestLine> {
    let command = journal::encode_quest_log_query(&journal::QuestLogQuery::Quest { quest_index })
        .map_err(|error| format!("quest line command: {error:?}"))?;
    let result = character_prep::command_unless_busy(
        client,
        journal::CAPABILITY_QUEST_LOG_V1,
        journal::COMMAND_TYPE_QUEST_LOG_QUERY,
        &command,
    )
    .await?;
    if result.status != CommandStatus::Accepted {
        return Err(format!(
            "quest line {quest_index} reply status={:?} payload={:02x?}",
            result.status, result.payload
        )
        .into());
    }
    let delta = client
        .session_mut()
        .read_gated_delta(journal::STATE_DOMAIN_QUEST_LOG, 1)
        .await?;
    let log = journal::decode_quest_log(&delta.payload)
        .map_err(|error| format!("quest line delta: {error:?}"))?;
    match log.view {
        Some(journal::QuestLogView::Line(line)) if line.quest_index == quest_index => Ok(line),
        other => Err(format!("expected Monk quest line {quest_index}, got {other:?}").into()),
    }
}

fn shrine_target(world: &BundleWorld) -> TestResult<WorldObjectTarget> {
    let tile = world
        .base()
        .tile(SHRINE.x, SHRINE.y, SHRINE.floor)
        .ok_or("authored guidance shrine tile absent")?;
    let ordinal = tile
        .ids()
        .iter()
        .zip(tile.depths())
        .filter(|(_, depth)| **depth == 0)
        .enumerate()
        .find_map(|(ordinal, (id, _))| {
            let ordinal = u8::try_from(ordinal).ok()?;
            world
                .facts()
                .base_entry(SHRINE, ordinal, *id)
                .filter(|facts| facts.appearance_id == APPEARANCE)
                .map(|_| ordinal)
        })
        .ok_or("authored guidance shrine appearance absent")?;
    let key = crate::map::view::placement_key(SHRINE, ordinal).ok_or("shrine placement key")?;
    let mut placement = world.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    Ok(WorldObjectTarget {
        placement,
        expected_revision: world.facts().object_revision(key),
    })
}

/// USE the shrine. Only the recognisable busy refusal, which changed nothing, is sent again;
/// every other answer is returned as it came, with the number of busy ones before it.
async fn use_shrine_unless_busy(
    client: &mut oteryn_dev_client::DevClientSession,
    target: &WorldObjectTarget,
) -> TestResult<(
    oteryn_dev_client::native_session::GatedCommandResult,
    UseDisposition,
    u32,
)> {
    let payload = oteryn_protocol_oteryn::world_object::encode_use_intent(target)
        .map_err(|error| format!("shrine USE intent: {error:?}"))?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let mut repeats = 0;
    loop {
        let reply = client.session_mut().world_context_use(&payload).await?;
        let busy = reply.status == CommandStatus::Rejected
            && reply.payload == oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL;
        if busy && tokio::time::Instant::now() < deadline {
            repeats += 1;
            client.service_liveness(Duration::from_millis(250)).await?;
            continue;
        }
        if busy || (reply.status == CommandStatus::Rejected && reply.payload.is_empty()) {
            return Ok((reply, UseDisposition::Rejected, repeats));
        }
        let disposition = client
            .session_mut()
            .decode_use_receipt(&reply.payload)
            .map_err(|error| format!("shrine USE result: {error:?} reply={reply:?}"))?
            .disposition;
        return Ok((reply, disposition, repeats));
    }
}

fn shrine_revision(base: u64, published: Option<u64>) -> TestResult<u64> {
    published.filter(|revision| *revision > base).ok_or_else(|| format!("repeat-use needs a newer published shrine revision, base={base} observed={published:?}").into())
}

async fn journey(
    row: &mut Row,
    clients: &SeamClients<'_>,
    fixture: &mut character_prep::PositionFixture,
) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin: serde_json::Value =
        serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let revision = pin["content_revision"]
        .as_str()
        .ok_or("World content revision")?;
    let lowered = loader::load_embedded_quest_state(revision)
        .map_err(|error| format!("quest state catalogue: {error:?}"))?;
    let journal = log::loader::load_embedded_quest_log(&lowered)?;
    // The node adds the shared season quests to the sorted list, so an index counts them too.
    let content = oteryn_gameplay_dispatch::gameplay_transport::quest_log::with_shared_seasons(
        journal.content,
    )
    .map_err(|error| format!("seasonal quest log: {error:?}"))?;
    let quest_index = u32::try_from(
        content
            .active()
            .quests()
            .iter()
            .position(|quest| quest.key == monk_shrines::QUEST)
            .ok_or("Monk quest index")?,
    )?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let client = connect_world(clients, 0xd4).await?;
    let mut client = provisioning::provision_profile(client, clients, 1, 100, "monk").await?;
    full_e2ef5::player_logout(&mut client).await?;
    drop(client);
    // The journal lists the quest only once its start track is set (production START sets both).
    character_prep::seed_quest_track(
        clients,
        1,
        monk_shrines::QUEST,
        monk_shrines::START_TRACK,
        1,
    )
    .await?;
    character_prep::seed_quest_track(
        clients,
        1,
        monk_shrines::QUEST,
        monk_shrines::PILGRIMAGE_TRACK,
        3,
    )
    .await?;
    let mut client = connect_world(clients, 0xd6).await?;
    row.step = "walk-to-guidance-shrine";
    let start = character_prep::interaction_start(world, SHRINE, 1)
        .ok_or("no fixture approach to guidance shrine")?;
    fixture
        .relocate(clients, &mut client, start, "guidance-shrine")
        .await?;
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        at.floor == SHRINE.floor
            && at.x.abs_diff(SHRINE.x).max(at.y.abs_diff(SHRINE.y)) <= 1
            && at != SHRINE
    })
    .ok_or("no legitimate walking route to guidance shrine")?;
    walk(&mut client, world, &path).await?;

    row.step = "first-use-commit";
    let target = shrine_target(world)?;
    let guidance_done = |line: &journal::QuestLine| {
        line.missions
            .iter()
            .any(|mission| mission.name == "Shrine of Guidance" && mission.done)
    };
    let before = quest_line(&mut client, quest_index).await?;
    if before.completed || guidance_done(&before) {
        return Err(
            "Guidance control requires an unfinished pilgrimage with an unused shrine".into(),
        );
    }
    client.take_events();
    let (first, disposition, busy) = use_shrine_unless_busy(&mut client, &target).await?;
    if first.status != CommandStatus::Accepted || disposition != UseDisposition::Committed {
        let at = client.world_spatial().actor_position;
        let published = client
            .world_object_overlay()
            .iter()
            .find(|entry| entry.placement == target.placement)
            .map(|entry| entry.revision);
        return Err(format!(
            "USE reply status={:?} disposition={disposition:?} payload={:?} busy-repeats={busy} at={at:?} revision-sent={} revision-published={published:?} events={:?}; seeded questline=3,guidance=0,level=100",
            first.status, first.payload, target.expected_revision, client.take_events()
        )
        .into());
    }
    let after = quest_line(&mut client, quest_index).await?;
    if after.completed || !guidance_done(&after) {
        return Err(
            "committed USE did not complete the Guidance mission within the pilgrimage".into(),
        );
    }

    row.step = "repeat-use-refusal";
    let observed_revision = client
        .world_object_overlay()
        .iter()
        .find(|entry| entry.placement == target.placement)
        .map(|entry| entry.revision);
    let revision = shrine_revision(target.expected_revision, observed_revision)?;
    let used_target = WorldObjectTarget {
        placement: target.placement.clone(),
        expected_revision: revision,
    };
    // A busy answer says nothing about the used shrine, so it never proves the refusal.
    let (second, repeated, busy) = use_shrine_unless_busy(&mut client, &used_target).await?;
    if second.status != CommandStatus::Rejected
        || repeated != UseDisposition::Rejected
        || second.payload == oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL
    {
        return Err(format!(
            "repeat USE status={:?} disposition={repeated:?} payload={:?} busy-repeats={busy}",
            second.status, second.payload
        )
        .into());
    }
    // Two queries have used this connection's one-second journal budget.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(1);
    while tokio::time::Instant::now() < deadline {
        client.service_liveness(Duration::from_millis(50)).await?;
    }
    if quest_line(&mut client, quest_index).await? != after {
        return Err("refused repeat USE changed quest-log state".into());
    }

    row.step = "logout-fresh-admission";
    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("logout refused after callback".into());
    }
    drop(client);
    let mut fresh = connect_world(clients, 0xd5).await?;
    if quest_line(&mut fresh, quest_index).await? != after {
        return Err("fresh admission lost committed quest-log state".into());
    }
    if fresh.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("fresh admission logout refused".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn journey_regression_replays_with_the_published_shrine_revision() {
        assert!(shrine_revision(2, None).is_err());
        assert!(shrine_revision(2, Some(2)).is_err());
        assert_eq!(shrine_revision(2, Some(3)).ok(), Some(3));
    }
}
