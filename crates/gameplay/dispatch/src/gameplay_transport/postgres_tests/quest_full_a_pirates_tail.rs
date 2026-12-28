//! Fandom A Pirate's Tail Quest/Spoiler, Pirat Raids. Crystal 201189f8
//! eustacio.lua:53-91 has the greeting and shortcut, but no raid offer.
use super::classic_quests_fixtures::{install_positions, talk};
use super::fixture::debug;
use super::qengine_rewards_fixtures::talk_outcome;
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
        quest_npc_scenario(placement(NPC)?, None, true, 16, |owner, admitted, _| {
            Box::pin(opening(owner, admitted, true))
        })?;
        // Fandom Eustacio (2025-07-26) excludes free accounts.
        quest_npc_scenario(placement(NPC)?, None, false, 16, |owner, admitted, _| {
            Box::pin(opening(owner, admitted, false))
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
    // No raid acceptance, equipment, or passage before helping the islanders.
    for (id, text) in [
        (2, "mission"),
        (3, "yes"),
        (4, "location"),
        (5, "orb"),
        (6, "flintstone"),
        (7, "status"),
        (8, "shortcut"),
        (9, "yes"),
    ] {
        let result = talk_outcome(owner, admitted, npc, id, text).await?;
        assert_eq!(
            result.disposition,
            oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::Ok,
            "{text}"
        );
        assert!(result.conversation.is_none(), "unexpected reply to {text}");
        assert!(!result.inventory_changed, "{text}");
        let after = owner
            .root
            .read_character_quest_state(owner.character, fence.character_id)
            .await
            .map_err(debug)?;
        assert_eq!(after.tracks(), before.tracks(), "{text}");
        assert!(!after.states().contains_key(QUEST), "{text}");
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
