//! Fandom A Pirate's Tail Quest/Spoiler, Pirat Raids. Crystal 201189f8
//! eustacio.lua:53-91 has the greeting and shortcut, but no raid offer.
use super::classic_quests_fixtures::{install_positions, talk};
use super::fixture::{Harness, debug};
use super::qengine_rewards_fixtures::talk_outcome;
use super::qengine_voucher_stories_fixtures::quantity;
use super::quest_world_callbacks_fixtures::scenario::quest_npc_scenario;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use std::time::Instant;

const NAME: &str = "eustacio_raid_opening_slice";
const QUEST: &str = "oteryn:quest.a_pirates_tail";
const NPC: &str = "oteryn:npc.eustacio";

fn placement(npc: &str) -> TestResult<Position> {
    let placement = super::npc_placement_fixtures::published(npc)?.ok_or("quest NPC placement")?;
    let cell = &placement["cell"];
    Ok(Position {
        x: u16::try_from(cell["x"].as_u64().ok_or("NPC x")?)?,
        y: u16::try_from(cell["y"].as_u64().ok_or("NPC y")?)?,
        floor: -i8::try_from(cell["floor"].as_u64().ok_or("NPC floor")?)?,
    })
}

#[test]
fn eustacio_raid_opening_slice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
        // Premium, one tile west of Eustacio. No quest state or items prepared.
        quest_npc_scenario(placement(NPC)?, None, true, 16, |owner, admitted, h| {
            Box::pin(opening(owner, admitted, h, true))
        })?;
        // Fandom Eustacio (2025-07-26) excludes free accounts.
        quest_npc_scenario(placement(NPC)?, None, false, 16, |owner, admitted, h| {
            Box::pin(opening(owner, admitted, h, false))
        })
    })?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?}",
        start.elapsed()
    );
    Ok(())
}

async fn opening(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    premium: bool,
) -> TestResult {
    owner.quest_catalogue = Some(super::quest_container_chests_fixtures::embedded_catalogue()?);
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let [npc] = install_positions(owner, admitted, [NPC], [placement(NPC)?]).await?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("quest fence")?;
    let before = owner
        .root
        .read_character_quest_state(owner.character, fence.character_id)
        .await
        .map_err(debug)?;
    assert!(!before.states().contains_key(QUEST));
    let actor = admitted.runtime_actor.ok_or("player")?;
    let start = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?
        .position();
    // Settle the delivery latch before the NPC reads the in-memory account view.
    assert_eq!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current(),
        premium
    );
    let greeting = talk(owner, admitted, npc, 1, "hi").await?;
    if !premium {
        assert!(greeting.is_empty(), "free account received {greeting:?}");
        assert!(
            owner
                .states
                .chat
                .engaged(admitted.game_session_id)
                .is_none()
        );
        return Ok(());
    }
    assert_eq!(
        greeting,
        [
            "Hello my friend. What a delight to see you, even on a busy day. You can check your status or ask me about the location of ongoing raids."
        ]
    );
    // Fandom, Pirat Raids. Accept the mission and collect both tools, but
    // zero raid points cannot reveal the passage or unlock the boat.
    use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::{Ok as Accepted, Rejected};
    let mut tracks = before.tracks().clone();
    for (id, text, disposition, reply, change) in [
        (
            2,
            "mission",
            Accepted,
            Some("Will you help me fight the Pirats?"),
            Some(("raid_points", -1)),
        ),
        (
            3,
            "yes",
            Accepted,
            Some(
                "Ask me for an {orb} and a {flintstone} before you head out. You need 1500 points from Pirat raids.",
            ),
            Some(("raid_points", 0)),
        ),
        (4, "location", Accepted, None, None),
        (
            5,
            "orb",
            Accepted,
            Some("Here is your magical water orb."),
            Some(("orb_issued", 1)),
        ),
        (
            6,
            "flintstone",
            Accepted,
            Some("Here is your greenish flintstone."),
            Some(("flintstone_issued", 1)),
        ),
        (7, "status", Rejected, None, None),
        (8, "shortcut", Accepted, None, None),
        (9, "yes", Accepted, None, None),
    ] {
        let result = talk_outcome(owner, admitted, npc, id, text).await?;
        assert_eq!(result.disposition, disposition, "{text}");
        assert_eq!(
            result.conversation.map(|c| c.lines),
            reply.map(|line| vec![line.to_owned()]),
            "{text}"
        );
        // Every committed reward callback refreshes inventory, including
        // dialogue-only transitions. Check the actual tool quantities too.
        assert_eq!(result.inventory_changed, change.is_some(), "{text}");
        assert_eq!(quantity(h, 35376).await?, i64::from(id >= 5), "{text}");
        assert_eq!(quantity(h, 35337).await?, i64::from(id >= 6), "{text}");
        if let Some((key, value)) = change {
            tracks.insert(
                format!("oteryn:quest-progress/quest/u12_60/apirates_tail/{key}"),
                value,
            );
        }
        let after = owner
            .root
            .read_character_quest_state(owner.character, fence.character_id)
            .await
            .map_err(debug)?;
        assert_eq!(after.tracks(), &tracks, "{text}");
        assert!(
            !after.states().get(QUEST).ok_or("raid started")?.completed,
            "{text}"
        );
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            start
        );
    }
    // Distinguish an unhandled topic from losing NPC focus during the probe.
    assert_eq!(
        talk(owner, admitted, npc, 10, "name").await?,
        ["I am Eustacio. At your service."]
    );
    Ok(())
}

// Independent island slice. Only Premium and position beside Tik'hi are prepared.
// Fandom A Pirate's Tail Quest/Spoiler, Isle Events grants the shortcut on first contact.
#[test]
fn first_island_greeting_unlocks_shortcut() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    const TIK: &str = "oteryn:npc.tik_hi_tak_he";
    const SHORTCUT: &str = "oteryn:quest-progress/quest/u12_60/apirates_tail/rascacoon_shortcut";
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "first_island_greeting_unlocks_shortcut",
        256 << 20,
        || {
            quest_npc_scenario(placement(TIK)?, None, true, 16, |owner, admitted, _| {
                Box::pin(async move {
                    owner.quest_catalogue =
                        Some(super::quest_container_chests_fixtures::embedded_catalogue()?);
                    owner
                        .refresh_quest_session(admitted.game_session_id, false)
                        .await;
                    let [npc] =
                        install_positions(owner, admitted, [TIK], [placement(TIK)?]).await?;
                    assert!(
                        owner
                            .session_premium_gate(admitted.game_session_id)
                            .await
                            .premium_current()
                    );
                    let fence = owner
                        .current_quest_fence(admitted.game_session_id)
                        .await
                        .map_err(|()| "quest fence")?
                        .ok_or("quest fence")?;
                    let before = owner
                        .root
                        .read_character_quest_state(owner.character, fence.character_id)
                        .await
                        .map_err(debug)?;
                    assert!(!before.tracks().contains_key(SHORTCUT));
                    assert_eq!(
                        talk(owner, admitted, npc, 1, "hi").await?,
                        ["Hail, visitor! Welcome!"]
                    );
                    let after = owner
                        .root
                        .read_character_quest_state(owner.character, fence.character_id)
                        .await
                        .map_err(debug)?;
                    assert_eq!(after.tracks().get(SHORTCUT), Some(&1));
                    assert_eq!(
                        talk(owner, admitted, npc, 2, "help").await?,
                        [
                            "Look all over Rascacoon and the isle to find opportunities to help us out. Even back in the Corym caves you might find something useful to do."
                        ]
                    );
                    Ok(())
                })
            })
        },
    )
}
