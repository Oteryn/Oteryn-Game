use super::*;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_gameplay_quests::quest::authored_bindings::{HORSE_RENTAL_CALLBACKS, HORSE_RENTAL_TRACK};
use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;

pub(super) const NAME: &str = "qengine-rewards-horse-station-rental";

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let world = owner.world_id;
    // A committed reset is ordinarily supplied by the server-save owner.
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,1,$2,'map-1',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,clock_timestamp(),to_char(clock_timestamp() AT TIME ZONE 'Europe/Berlin','YYYY-MM'))")
        .bind(world.as_bytes().as_slice()).bind([7u8;32].as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(world.as_bytes().as_slice()).execute(&h.pool).await?;
    let callbacks = oteryn_gameplay_quests::quest::reward_callbacks::load()?;
    let rental = callbacks.iter().find(|row| row.key == HORSE_RENTAL_CALLBACKS[1]).ok_or("Palomino rental")?;
    let [npc] = super::classic_quests_fixtures::install(owner, admitted, [rental.npc.as_str()]).await?;
    // NPC talk is a gated command: the session needs NPC service capability 3.
    let mut selected = admitted.continuity.selected_capabilities.as_slice().to_vec();
    selected.push(oteryn_protocol_oteryn::npc_service::CAPABILITY_NPC_SERVICE_V1);
    selected.sort_unstable();
    selected.dedup();
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &selected,
        )
        .ok_or("NPC service capability")?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .contains(oteryn_protocol_oteryn::npc_service::CAPABILITY_NPC_SERVICE_V1)
    );
    let term = vec!["hi", "rent", "yes"];
    let (result, _, _) = super::qengine_rewards_fixtures::wire_conversation(
        owner, admitted, npc, rental, false, term.clone(),
    ).await?;
    assert_eq!(result, NpcIntentDisposition::Rejected);
    let cycle_rows: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_world_change_creature_cycles",
    ).fetch_one(&h.pool).await?;
    assert_eq!(cycle_rows, 0, "the refused fee rolls back World state");

    let fee = rental.fee.as_ref().ok_or("rental fee")?;
    let fence = owner.current_quest_fence(admitted.game_session_id)
        .await.map_err(|_| "quest fence")?.ok_or("quest fence")?;
    super::quest_world_callbacks_fixtures::input_item(
        owner, fence.item_fence(),
        &Offering {
            position: Position { x: 33294, y: 31677, floor: -15 },
            item: "oteryn:item.tibia.i3035".into(),
            count: u16::try_from(fee.gold / 100)?,
        },
        701, true,
    ).await?;
    let (result, _, _) = super::qengine_rewards_fixtures::wire_conversation(
        owner, admitted, npc, rental, false, term.clone(),
    ).await?;
    assert_eq!(result, NpcIntentDisposition::Ok);
    let (stamp, count, paid): (i64, i64, i64) = sqlx::query_as(
        "SELECT t.value,(SELECT count(*) FROM game_quest_reward_fees WHERE transition_key=$2), \
         (SELECT sum(fee_gold_units)::bigint FROM game_quest_reward_fees WHERE transition_key=$2) \
         FROM game_character_quest_tracks t WHERE t.track_key=$1",
    ).bind(HORSE_RENTAL_TRACK).bind(&rental.key).fetch_one(&h.pool).await?;
    assert!(stamp > 0);
    assert_eq!((count, paid), (1, i64::try_from(fee.gold)?));
    let (result, _, _) = super::qengine_rewards_fixtures::wire_conversation(
        owner, admitted, npc, rental, false, term,
    ).await?;
    assert_eq!(result, NpcIntentDisposition::Rejected);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_quest_reward_fees WHERE transition_key=$1")
        .bind(&rental.key).fetch_one(&h.pool).await?;
    assert_eq!(count, 1);
    Ok(())
}
