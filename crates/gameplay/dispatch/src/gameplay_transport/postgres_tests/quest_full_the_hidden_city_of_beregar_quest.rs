//! Slice. Royal Rescue's crane and the mine side rewards are outside this route.
//! Independent Premium characters exercise the Mistrock clue, the sub-100
//! lair without mine errands, and the existing level 130 boots journey.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult, beregar_railway_fixtures as railway,
    classic_quests_fixtures::{install_positions, talk},
    fixture::{Harness, debug},
    npc_placement_fixtures::published,
    quest_world_callbacks_fixtures::{input_item, scenario, scenario::quest_npc_scenario, wire},
};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_gameplay_quests::quest::world_callbacks::{self, Offering, Position};
use oteryn_protocol_oteryn::world_spatial::{StepDirection, encode_step_intent};
use std::{sync::Arc, time::Instant};

fn contact(key: &str) -> TestResult<Position> {
    let row = published(key)?.ok_or("Beregar NPC")?;
    let mut p: Position = serde_json::from_value(row["cell"].clone())?;
    p.floor = -p.floor;
    Ok(p)
}

async fn lair(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let rows =
        world_callbacks::resolved_callbacks(owner.quest_catalogue.as_ref().ok_or("catalogue")?)?;
    let dungeon = rows
        .iter()
        .find(|r| r.key.ends_with("/beregar/pythius-dungeon"))
        .ok_or("dungeon")?
        .clone();
    let portal = dungeon.selector.position.ok_or("dungeon tile")?;
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    let world = railway::world(native)?;
    owner.movement_cells =
        Arc::new(world.movement_cells(&owner.movement_cells).map_err(debug)?).into();
    let key = "oteryn:npc.pythius_the_rotten";
    let p = contact(key)?;
    let actor = a.runtime_actor.ok_or("actor")?;
    super::l6_native_signs_fixtures::relocate(
        owner,
        actor,
        a.game_session_id,
        Position { x: p.x + 1, ..p },
    )
    .await?;
    let [npc] = install_positions(owner, a, [key], [p]).await?;
    super::qd_world_fixtures::select_talk_capabilities(
        owner,
        a,
        &[3, 4, 6, 11, 12, 13, 15, 16, 17, 18],
    )?;
    let fence = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("fence")?;
    let mug = Offering {
        item: "oteryn:item.tibia.i2903".into(),
        count: 1,
        position: p,
    };
    input_item(owner, fence.item_fence(), &mug, 500, true).await?;
    owner.admit_quest_session(a).await;
    let count = async || -> TestResult<i64> {
        Ok(sqlx::query_scalar("SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE lifecycle=1 AND definition_production_key=$1").bind(&mug.item).fetch_one(&h.pool).await?)
    };
    assert_eq!(count().await?, 1);
    for (i, word) in [
        "hi",
        "mission",
        "undead",
        "treasure",
        "yes",
        "offer",
        "yes",
        "golden mug",
        "bye",
    ]
    .into_iter()
    .enumerate()
    {
        talk(owner, a, npc, 5000 + u64::try_from(i)?, word).await?;
    }
    assert_eq!(count().await?, 0);
    let paid: i64 =
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(&dungeon.state_ops[0].track)
            .fetch_one(&h.pool)
            .await?;
    assert!(paid > 0);
    super::l6_native_signs_fixtures::relocate(
        owner,
        actor,
        a.game_session_id,
        Position {
            y: portal.y + 1,
            ..portal
        },
    )
    .await?;
    wire(
        owner,
        a,
        a.continuity.next_command_id,
        1,
        encode_step_intent(StepDirection::North),
    )
    .await?;
    assert!(
        crate::gameplay_transport::within_operation(
            tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW,
            owner.settle_step_publications(actor, a.game_session_id)
        )
        .await?
    );
    assert_eq!(
        super::l6_paradox_native_fixtures::at(owner, a).await?,
        dungeon.teleport.ok_or("landing")?
    );
    let entered: i64 =
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(&dungeon.storage[0].track)
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(entered, 1);
    Ok(())
}

fn play() -> TestResult {
    let maris = contact("oteryn:npc.maris_mistrock")?;
    let approach = Position {
        x: maris.x + 1,
        y: maris.y - 1,
        ..maris
    };
    // The same clue is refused without Premium and committed once with it.
    for name in ["npcfix-m38-mistrock-free", "npcfix-m38-mistrock"] {
        scenario(name, approach, false)?;
    }
    quest_npc_scenario(
        contact("oteryn:npc.pythius_the_rotten")?,
        Some(99),
        true,
        16,
        |owner, a, h| Box::pin(lair(owner, a, h)),
    )?;
    // This route prepares three gear wheels, cake, ale, mug and pick. It earns
    // the ring, fights Pythius, checks one pair, refuses a second USE and equips it.
    let entry = railway::lift_callback()?.selector.position.ok_or("lift")?;
    scenario(railway::NAME, entry, false)
}

#[test]
fn beregar_mistrock_lair_and_boots_slice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "beregar-slice",
        256 << 20,
        play,
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED beregar-slice duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}
