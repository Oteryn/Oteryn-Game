//! S16b — earned training and level-8 statistics under a fixed vocation.
//!
//! The vocation is a required input of character creation (`docs/contracts/
//! CHARACTER_AUTHORITY_PLATFORM_BOUNDARY.md`), so an admitted Character always has one and no
//! later choice may convert it. The accepted first choice (skill conversion and refilled pools)
//! has no client path; `oressa_confirmed_choice_relog_postgres`,
//! `first_vocation_vitals_dispatch_refills_pools_once_and_restores_after_restart_postgres` and
//! the `convert_vocation` tests cover it.
//!
//! Concrete player scenario derived from the S16b matrix/re-audit row and its
//! `character_build` owner:
//! 1. Admit a dedicated Knight seeded one experience point short of level 8 (a rat gives 15 of
//!    the 4,200 points, so no row can earn them all); query GeneralStats and trained
//!    SkillProgress. It is placed near Oressa, whom no walking route from the town reaches.
//! 2. Say `hi`, another vocation, `yes` before level 8; require the refusal of `yes`,
//!    Oressa's level refusal conversation delta, and unchanged build/stat frames.
//! 3. Back in the town, walk to authored rat spawns and issue real ATTACK commands until exactly
//!    level 8, requiring creature removal plus an XP delta after every kill.
//! 4. Require genuinely earned nonzero training, GeneralStats and SkillProgress frames that
//!    agree, the created vocation, and the level-8 health and mana maxima (185/90).
//! 5. Placed near Oressa again, say `hi`, another vocation, `yes`; the level no longer refuses, so require
//!    the refusal of a second vocation and no change to vocation, stats, trained progress, or
//!    live maxima.
//! 6. Logout and freshly admit the Character; re-query every durable frame and
//!    require the vocation, trained skill/ML state and maxima to match.
use super::*;
use oteryn_dev_client::{DevClientSession, EntityKind};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::skill_progress::SkillProgressSnapshot;
use std::collections::BTreeSet;

const ACTIONS: &[&str] = &[
    "initial-snapshots",
    "underlevel-refusal",
    "player-earned-level-eight",
    "earned-training-kept-vocation",
    "level-eight-maxima",
    "second-choice-refusal",
    "fresh-admission-durable",
];

struct Row {
    passed: BTreeSet<&'static str>,
    started: std::time::Instant,
}

impl Row {
    fn pass(&mut self, action: &'static str, observed: impl std::fmt::Debug) {
        if ACTIONS.contains(&action) {
            self.passed.insert(action);
            evidence(&format!("S16B_CHECK {action} PASS observed={observed:?}"));
        }
    }

    fn finish(self, result: TestResult) {
        if let Err(error) = &result {
            evidence(&format!("S16B_GAP step-failed observed={error}"));
        }
        for action in ACTIONS {
            if !self.passed.contains(action) {
                evidence(&format!("S16B_CHECK {action} FAIL missing-delta-or-reply"));
            }
        }
        evidence(&format!(
            "e2e_all scenario=S16b.full status={} seconds={:.3}",
            if result.is_ok() && self.passed.len() == ACTIONS.len() { "PASS" } else { "FAIL" },
            self.started.elapsed().as_secs_f64()
        ));
    }
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut row = Row { passed: BTreeSet::new(), started: std::time::Instant::now() };
    let result = verdict::indexed_timeout(Duration::from_secs(480), verdict::observe(journey(&mut row, clients))).await;
    row.finish(match result {
        Ok(result) => result,
        Err(_) => Err("step deadline after real player command; server supplied no completing frame".into()),
    });
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Stats {
    xp: u64,
    level: u32,
    magic: u16,
    skills: [u16; 7],
    vocation: Option<u8>,
}

fn decode_stats(payload: &[u8], selection: general_stats::Selection) -> TestResult<Stats> {
    let vocation = general_stats::validate(payload, selection)?;
    if payload[0] != 1 || payload[33] > 1 {
        return Err(format!("GeneralStats malformed: len={} tab={:?}", payload.len(), payload.first()).into());
    }
    Ok(Stats {
        xp: u64::from_le_bytes(payload[1..9].try_into()?),
        level: u32::from_le_bytes(payload[9..13].try_into()?),
        magic: u16::from_le_bytes(payload[13..15].try_into()?),
        skills: std::array::from_fn(|i| u16::from_le_bytes([payload[15 + i * 2], payload[16 + i * 2]])),
        vocation,
    })
}

async fn stats(client: &mut DevClientSession) -> TestResult<Stats> {
    use oteryn_protocol_oteryn::cyclopedia_character as wire;
    let reply = client.session_mut().gated_command(
        wire::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
        wire::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
        &[1, 0, 0, 1],
    ).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("GeneralStats query status={:?} payload={:?}", reply.status, reply.payload).into());
    }
    decode_stats(&reply.payload, general_stats::selected(client))
}

async fn trained(client: &mut DevClientSession) -> TestResult<SkillProgressSnapshot> {
    use oteryn_protocol_oteryn::skill_progress as wire;
    let reply = client.session_mut().gated_command(
        wire::CAPABILITY_SKILL_PROGRESS_V1,
        wire::COMMAND_TYPE_SKILL_PROGRESS_QUERY,
        &[],
    ).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("SkillProgress query status={:?} payload={:?}", reply.status, reply.payload).into());
    }
    SkillProgressSnapshot::decode(&reply.payload)
        .ok_or_else(|| "SkillProgress reply missing or malformed".into())
}

async fn talk(
    client: &mut DevClientSession,
    npc: oteryn_dev_client::EntityRef,
    text: &str,
    disposition: NpcIntentDisposition,
    line: &str,
) -> TestResult {
    use oteryn_protocol_oteryn::npc_service as wire;
    let payload = wire::encode_npc_talk_intent(&wire::NpcTalkIntent { npc_actor: npc, text: text.into() })
        .map_err(|error| format!("step NPC {text} encode: {error:?}"))?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let reply = loop {
        let reply = character_prep::command_unless_busy(
            client,
            wire::CAPABILITY_NPC_SERVICE_V1,
            wire::COMMAND_TYPE_NPC_TALK_INTENT,
            &payload,
        ).await?;
        let observed = wire::decode_npc_intent_result(&reply.payload)
            .map_err(|error| format!("step NPC {text} result: {error:?} {reply:?}"))?;
        // The server sends the disposition Rejected with the command status Rejected.
        let status = if observed == wire::NpcIntentDisposition::Rejected {
            CommandStatus::Rejected
        } else {
            CommandStatus::Accepted
        };
        if reply.status != status {
            return Err(format!("step NPC {text} status and disposition differ: {reply:?}").into());
        }
        if observed == wire::NpcIntentDisposition::RateLimited && tokio::time::Instant::now() < deadline {
            client.service_liveness(Duration::from_millis(50)).await?;
            client.take_events();
            continue;
        }
        if observed != disposition {
            return Err(format!("step NPC {text} disposition={observed:?}, expected={disposition:?}").into());
        }
        break reply;
    };
    loop {
        let delta = client.session_mut().read_gated_delta(wire::STATE_DOMAIN_NPC_CONVERSATION, 1).await?;
        if delta.server_sequence <= reply.server_sequence { continue; }
        let conversation = wire::decode_npc_conversation(&delta.payload)
            .map_err(|error| format!("step NPC {text} conversation: {error:?}"))?;
        if conversation.open.map(|(actor, _)| actor) != Some(npc) || conversation.lines != [line] {
            return Err(format!("step NPC {text} observed conversation={conversation:?}").into());
        }
        return Ok(());
    }
}

async fn approach(
    client: &mut DevClientSession,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
) -> TestResult<oteryn_dev_client::EntityRef> {
    let npc = npcs.npcs.iter().find(|npc| npc.key == "oteryn:npc.oressa")
        .ok_or("step approach: compiled Oressa placement missing")?;
    let path = rat_followup_route(world, tile(client.world_spatial().actor_position)?, |at| {
        npc.placements.iter().any(|p| p.floor == at.floor && at.x.abs_diff(p.x).max(at.y.abs_diff(p.y)) <= 3)
    }).ok_or("step approach: no legitimate walking route to Oressa")?;
    walk_town_actions(client, world, &path).await?;
    npc_lookup::live_npc(client, world, npc).await
}

pub(super) async fn earn_level_eight(
    client: &mut DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
) -> TestResult<Stats> {
    use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(300);
    verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
    let mut before = stats(client).await?;
    while before.level < 8 {
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("step level-8 timeout after ATTACK: observed={before:?}; server needs reachable credited spawns").into());
        }
        super::travel_to_spawn(client, world, spawns, "oteryn:creature.rat").await
            .map_err(|error| { verdict::record_error(verdict::IndexedError::as_error(&error)); verdict::context(format!("step level-8 legitimate rat route: {error}"), error) })?;
        let here = client.world_spatial().actor_position;
        let target = client.world_entities().and_then(|entities| entities.iter().find(|entry| {
            entry.kind == EntityKind::Creature && entry.position.floor == here.floor
                && entry.position.x.abs_diff(here.x).max(entry.position.y.abs_diff(here.y)) <= 1
        })).copied().ok_or("step level-8: no adjacent creature after walking")?;
        client.take_events();
        let attack = client.session_mut().attack_target(Some(&target.entity)).await?;
        if attack.disposition != AttackIntentDisposition::Ok {
            return Err(format!("step level-8 ATTACK reply={attack:?}").into());
        }
        let kill_deadline = (tokio::time::Instant::now() + Duration::from_secs(60)).min(deadline);
        loop {
            client.service_liveness(Duration::from_millis(50)).await?;
            client.take_events();
            if client.world_entities().is_some_and(|entities| entities.get(&target.entity).is_none()) {
                let after = stats(client).await?;
                if after.xp <= before.xp || after.level < before.level {
                    return Err(format!("step level-8 removed creature but missing XP delta: {before:?}->{after:?}").into());
                }
                before = after;
                break;
            }
            if tokio::time::Instant::now() >= kill_deadline {
                return Err(format!("step level-8 ATTACK accepted but creature/XP delta timed out: {attack:?}").into());
            }
        }
    }
    client.session_mut().attack_target(None).await?;
    if before.level != 8 { return Err(format!("step level-8 overshot exact level: {before:?}").into()); }
    Ok(before)
}

fn assert_consistent(stats: &Stats, skills: &SkillProgressSnapshot) -> TestResult {
    if stats.magic != skills.skills[0].level
        || stats.skills != std::array::from_fn(|i| skills.skills[i + 1].level)
    {
        return Err(format!("stats and trained progress disagree: {stats:?}/{skills:?}").into());
    }
    Ok(())
}

async fn logout(client: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::logout::LogoutResult;
    // The fight that earned the level refuses the logout for a while.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(70);
    loop {
        let reply = client.session_mut().logout().await?;
        match reply.result {
            Some(LogoutResult::Accepted) => return Ok(()),
            Some(LogoutResult::InFight { .. } | LogoutResult::Busy)
                if tokio::time::Instant::now() < deadline => {}
            _ => return Err(format!("step logout refused: {reply:?}").into()),
        }
        client.service_liveness(Duration::from_millis(250)).await?;
        client.take_events();
    }
}

/// Every vocation shares these health and mana maxima at level 8 (`characters::vitals`).
const LEVEL_EIGHT_MAXIMA: (u32, u32) = (185, 90);

fn maxima(client: &DevClientSession) -> TestResult<(u32, u32)> {
    let vitals = client
        .actor_vitals()
        .ok_or("step maxima missing ActorVitals frame")?;
    Ok((vitals.max_health, vitals.max_mana))
}

/// A base vocation that differs from the created one, so a choice that took effect would show.
fn other_vocation(created: Option<u8>) -> TestResult<&'static str> {
    use oteryn_protocol_oteryn::cyclopedia_character::vocation_id;
    use oteryn_protocol_oteryn::tutorial_vocation::VOCATIONS;
    let created = created.ok_or("step created-vocation missing from GeneralStats")?;
    if !VOCATIONS
        .into_iter()
        .any(|name| vocation_id(name) == Some(created))
    {
        return Err(format!("step created-vocation {created} is not a base vocation").into());
    }
    VOCATIONS
        .into_iter()
        .find(|name| vocation_id(name) != Some(created))
        .ok_or_else(|| "step created-vocation leaves no other vocation".into())
}

fn is_fresh_session(initial: [u8; 16], prior: [u8; 16], fresh: [u8; 16]) -> bool {
    fresh != initial && fresh != prior
}

async fn journey(row: &mut Row, clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = crate::qualification::client_world::served_walk(&bytes)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(bytes, &pin, WorldId::decode(&clients.world)?, ChannelId::decode(&clients.channel)?)?;
    character_prep::declare_seeded(
        "S16b",
        "knight-near-level8,placement",
        "a rat gives 15 of the 4200 experience points and no walking route leads to Oressa",
    );
    let (accounts, characters) =
        character_prep::dedicated_slots(clients, &[(0, "NODE_BOOT_S16B_ACCOUNT")]).await?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    character_prep::prepare_build(clients, 0, 7, "knight-near-level8").await?;
    let oressa = metadata
        .npcs
        .npcs
        .iter()
        .find(|npc| npc.key == "oteryn:npc.oressa")
        .and_then(|npc| character_prep::npc_fixture_tile(world, npc))
        .ok_or("step approach: no walkable tile near Oressa")?;
    character_prep::place_released_character(clients, 0, "S16b", oressa, "oressa").await?;
    let mut client = connect_character(clients, 0xb0, 0).await?;
    let initial_session = client.join_snapshot().game_session_id;
    let initial = stats(&mut client).await?;
    let other = other_vocation(initial.vocation)?;
    let question =
        format!("Do you wish to become a {other}? Say yes to confirm, or no to reconsider.");
    let initial_skills = trained(&mut client).await?;
    assert_consistent(&initial, &initial_skills)?;
    if initial.level >= 8 { return Err(format!("step initial prerequisite already level {}", initial.level).into()); }
    row.pass("initial-snapshots", (&initial, &initial_skills));

    let npc = approach(&mut client, world, &metadata.npcs).await?;
    talk(&mut client, npc, "hi", NpcIntentDisposition::Ok, "Welcome. Ask about a vocation when you are ready to choose.").await?;
    talk(&mut client, npc, other, NpcIntentDisposition::Ok, &question).await?;
    talk(&mut client, npc, "yes", NpcIntentDisposition::Rejected, "Reach level 8 before making your first vocation choice.").await?;
    if stats(&mut client).await? != initial || trained(&mut client).await? != initial_skills {
        return Err("step underlevel refusal changed stats or trained progress".into());
    }
    row.pass("underlevel-refusal", "Rejected + unchanged frames");

    // Clear retained refused conversation through an ordinary fresh admission.
    logout(&mut client).await?;
    drop(client);
    character_prep::place_released_character(clients, 0, "S16b", TOWN, "rat-hunt").await?;
    let mut client = connect_character(clients, 0xb1, 0).await?;
    let earned = earn_level_eight(&mut client, world, &metadata.spawns).await?;
    row.pass("player-earned-level-eight", &earned);
    let before = stats(&mut client).await?;
    let before_skills = trained(&mut client).await?;
    if before_skills == initial_skills
        || !before_skills.skills.iter().any(|skill| skill.progress > 0)
    {
        return Err(format!("step training need=skill-or-magic-training-earned-before-level-eight observed={before_skills:?}").into());
    }
    assert_consistent(&before, &before_skills)?;
    if (before.xp, before.level) != (earned.xp, earned.level)
        || before.vocation != initial.vocation
    {
        return Err(format!("step training changed the created vocation or the earned stats: {initial:?}->{earned:?}->{before:?}").into());
    }
    row.pass(
        "earned-training-kept-vocation",
        (&initial_skills, &before_skills),
    );
    let pools = maxima(&client)?;
    if pools != LEVEL_EIGHT_MAXIMA {
        return Err(format!(
            "step level-8 maxima expected {LEVEL_EIGHT_MAXIMA:?}, observed={pools:?}"
        )
        .into());
    }
    row.pass("level-eight-maxima", pools);

    // Away from the rats, which would train a skill after the snapshot and hold the logout.
    let home = rat_followup_route(world, tile(client.world_spatial().actor_position)?, |at| at == TOWN)
        .ok_or("step return: no walking route from the rats to the town")?;
    walk_town_actions(&mut client, world, &home).await?;
    let saved = (stats(&mut client).await?, trained(&mut client).await?, pools);
    logout(&mut client).await?;
    drop(client);
    character_prep::place_released_character(clients, 0, "S16b", oressa, "oressa").await?;
    let mut client = connect_character(clients, 0xb3, 0).await?;
    // Compared here, before the walk and the refusal take their own baseline.
    let restored = (stats(&mut client).await?, trained(&mut client).await?, maxima(&client)?);
    if restored != saved {
        return Err(format!("step readmission near Oressa changed the earned state: {saved:?} -> {restored:?}").into());
    }
    let npc = approach(&mut client, world, &metadata.npcs).await?;
    // Creatures on the way can still train a defensive skill, so the refusal has its own baseline.
    let before = stats(&mut client).await?;
    let before_skills = trained(&mut client).await?;
    assert_consistent(&before, &before_skills)?;
    talk(&mut client, npc, "hi", NpcIntentDisposition::Ok, "Welcome. Ask about a vocation when you are ready to choose.").await?;
    talk(&mut client, npc, other, NpcIntentDisposition::Ok, &question).await?;
    // The level is reached, so only the vocation that the character already has refuses this. The
    // server answers both causes with the same line.
    talk(&mut client, npc, "yes", NpcIntentDisposition::Rejected, "Reach level 8 before making your first vocation choice.").await?;
    if stats(&mut client).await? != before
        || trained(&mut client).await? != before_skills
        || maxima(&client)? != pools
    {
        return Err("step second-choice refusal changed committed frames".into());
    }
    row.pass("second-choice-refusal", "Rejected + unchanged frames");
    let prior_session = client.join_snapshot().game_session_id;
    logout(&mut client).await?;
    drop(client);
    let mut fresh = connect_character(clients, 0xb2, 0).await?;
    if !is_fresh_session(
        *initial_session.as_bytes(),
        *prior_session.as_bytes(),
        *fresh.join_snapshot().game_session_id.as_bytes(),
    ) || stats(&mut fresh).await? != before
        || trained(&mut fresh).await? != before_skills
        || maxima(&fresh)? != pools
    {
        return Err(
            "step fresh admission did not restore the vocation, stats, progress or maxima".into(),
        );
    }
    row.pass("fresh-admission-durable", (&before, &before_skills, pools));
    logout(&mut fresh).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trained_state_must_reload_in_a_new_session() {
        assert!(!is_fresh_session([1; 16], [2; 16], [2; 16]));
        assert!(!is_fresh_session([1; 16], [2; 16], [1; 16]));
        assert!(is_fresh_session([1; 16], [2; 16], [3; 16]));
    }

    #[test]
    fn a_created_character_has_a_base_vocation_and_another_to_ask_for() -> TestResult {
        use oteryn_protocol_oteryn::cyclopedia_character::vocation_id;
        assert_eq!(other_vocation(vocation_id("knight"))?, "sorcerer");
        assert_eq!(other_vocation(vocation_id("monk"))?, "knight");
        assert!(other_vocation(vocation_id("none")).is_err());
        assert!(other_vocation(None).is_err());
        Ok(())
    }

    #[test]
    fn stats_decoder_reads_magic_and_all_seven_skills() -> TestResult {
        let mut payload = vec![0; 42];
        payload[0] = 1;
        payload[1..9].copy_from_slice(&123u64.to_le_bytes());
        payload[9..13].copy_from_slice(&8u32.to_le_bytes());
        payload[13..15].copy_from_slice(&4u16.to_le_bytes());
        for i in 0..7 {
            payload[15 + i * 2..17 + i * 2].copy_from_slice(&(10 + i as u16).to_le_bytes());
        }
        assert_eq!(
            decode_stats(&payload, general_stats::Selection::default())?,
            Stats {
                xp: 123,
                level: 8,
                magic: 4,
                skills: [10, 11, 12, 13, 14, 15, 16],
                vocation: None
            }
        );
        assert!(decode_stats(&payload[..41], general_stats::Selection::default()).is_err());
        Ok(())
    }
}
