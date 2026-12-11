use super::fixture::{Harness, debug};
use super::npc_paid_travel_fixtures::{dispatch_talk, talk};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{MovementFacing, NpcPlacement};
use oteryn_protocol_oteryn::npc_service::{NpcConversationState, NpcIntentDisposition};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

#[path = "client_e2e/w05c.rs"]
mod client_e2e;

const NIGHT_NPC: &str = "oteryn:npc.talila";
const DAY_NPC: &str = "oteryn:npc.valindara";

#[test]
fn f_w05c_retired_night_npc_returns_stale_and_cannot_keep_dialogue_open() -> TestResult {
    run_rotation(false)
}

fn run_rotation(client: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "w05c_stale", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let owner = deps.owner(&h, &authority);
        deps.initialize(&owner).await;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;

        // Crystal 201189f8, data-global/scripts/world_changes/spawns_npc_by_time.lua:10-21.
        // Talila and Valindara share a cell across the night-to-day handoff. This
        // dispatch fixture holds that cell next to the admitted player.
        let [night] =
            super::classic_quests_fixtures::install(&owner, &deps.admitted, [NIGHT_NPC]).await?;
        if client {
            let result = client_e2e::exercise(&h, &owner, &deps, night).await;
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            return result;
        }
        let greeting = talk(&owner, &deps, night, 1, "hi").await?;
        assert_eq!(
            greeting.conversation.and_then(|dialogue| dialogue.open),
            Some((night, NpcConversationState::Open))
        );

        let (day, day_actor) = rotate(&deps).await?;
        assert_ne!(night, day);

        let stale = dispatch_talk(&owner, &deps, night, 2, "trade").await?;
        assert_eq!(stale.disposition, NpcIntentDisposition::Stale);
        assert_eq!(stale.conversation.ok_or("closing dialogue")?.open, None);
        assert!(stale.window.is_none());
        assert!(!stale.inventory_changed);

        let greeting = talk(&owner, &deps, day, 3, "hi").await?;
        assert_eq!(
            greeting.conversation.and_then(|dialogue| dialogue.open),
            Some((day, NpcConversationState::Open))
        );
        let delayed = dispatch_talk(&owner, &deps, night, 4, "trade").await?;
        assert_eq!(delayed.disposition, NpcIntentDisposition::Stale);
        assert!(delayed.conversation.is_none());
        assert!(delayed.window.is_none());
        assert_eq!(
            owner.states.chat.engaged(deps.admitted.game_session_id),
            Some(day_actor)
        );
        let trades: i64 = sqlx::query_scalar("SELECT count(*) FROM game_npc_trades")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(
            trades, 0,
            "retired NPC intents cannot create a trade receipt"
        );
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED f_w05c_retired_night_npc_returns_stale_and_cannot_keep_dialogue_open"
        );
        Ok(())
    })
}

async fn rotate(deps: &Dependencies) -> TestResult<(EntityRef, crate::foundation::ExactActorRef)> {
    let mut runtime = deps.runtime.lock().await;
    let visible = runtime.visible_entities();
    let before = visible.npcs.first().ok_or("night NPC")?;
    runtime
        .remove_dynamic_npc_actor(before.actor)
        .map_err(debug)?;
    let replacement = runtime
        .place_dynamic_npc(
            DAY_NPC,
            NpcPlacement {
                x: u16::try_from(before.position.x)?,
                y: u16::try_from(before.position.y)?,
                floor: -i8::try_from(before.position.floor)?,
                direction: MovementFacing::South,
            },
        )
        .map_err(debug)?;
    let visible = runtime.visible_entities();
    let [current] = visible.npcs.as_slice() else {
        return Err("expected one NPC after the handoff".into());
    };
    assert_eq!(current.actor, replacement);
    assert_eq!(current.position, before.position);
    assert_eq!(runtime.npc_key(current.actor), Some(DAY_NPC));
    Ok((
        EntityRef {
            identity: current.actor.placement_identity(),
            generation: current.generation,
        },
        current.actor,
    ))
}
