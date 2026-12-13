use super::fixture::{Harness, debug};
use super::qengine_rewards_fixtures::wire_conversation;
use super::qengine_voucher_stories_fixtures::{mint, quantity};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_gameplay_world_change::owner::{contribution_rule, is_active};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let world = admitted.world_id;
    owner.reset_epoch = 1;
    let key = "swamp_fever";
    let rule = contribution_rule(key).ok_or("swamp fever policy")?;
    let callbacks = oteryn_gameplay_quests::quest::reward_callbacks::load()?;
    let donation = callbacks
        .iter()
        .find(|row| row.world_contribution.as_deref() == Some(key))
        .ok_or("donation callback")?;
    let trade = callbacks
        .iter()
        .find(|row| row.key == "oteryn:quest-reward/l9-afflicted-pouch")
        .ok_or("personal exchange")?;
    let medicine = rule
        .item
        .rsplit(".i")
        .next()
        .ok_or("medicine item")?
        .parse()?;
    let belongings = trade
        .give
        .as_ref()
        .ok_or("personal reward")?
        .item
        .rsplit(".i")
        .next()
        .ok_or("belongings item")?
        .parse()?;
    let [ottokar] =
        super::classic_quests_fixtures::install(owner, admitted, [donation.npc.as_str()]).await?;
    // Ottokar's session setup follows the afflicted voucher story.
    let mut selected = admitted
        .continuity
        .selected_capabilities
        .as_slice()
        .to_vec();
    selected.extend([3, 6]);
    selected.sort_unstable();
    selected.dedup();
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &selected,
        )
        .ok_or("NPC service capabilities")?;
    owner
        .states
        .chat
        .admit(admitted.game_session_id, "Swamp donor", owner.owner_now());
    owner.admit_premium(super::fixture::id(40), admitted.game_session_id);

    // Seed the immutable save history and move its active pointer like
    // worldchg_owner. The ordinary reset-day reader composes the saved policy.
    for epoch in 1..=3_i64 {
        sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,$2,$3,'map-1',$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp($2::bigint),'1970-01')")
            .bind(world.as_bytes().as_slice()).bind(epoch).bind([7u8;32].as_slice()).execute(&h.pool).await?;
    }
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(world.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
    let before = h
        .root
        .world_changes(world, 1)
        .await?
        .ok_or("outbreak day")?;
    assert!(is_active(&before, key));
    let balance = rule.threshold.get() - u64::from(donation.take[0].count);
    sqlx::query("INSERT INTO game_world_change_tallies(world_id,reset_epoch,resource,tally) VALUES(encode($1,'hex')::uuid,1,$2,$3::text::numeric)")
        .bind(world.as_bytes().as_slice()).bind(rule.resource.key()).bind(balance.to_string()).execute(&h.pool).await?;

    let mut ordinal = 600;
    mint(owner, admitted, medicine, 2, &mut ordinal).await?;
    let (result, _, _) = wire_conversation(
        owner,
        admitted,
        ottokar,
        trade,
        false,
        vec!["hi", "medicine", "yes"],
    )
    .await?;
    assert_eq!(result, NpcIntentDisposition::Ok);
    assert_eq!(quantity(h, belongings).await?, 1);
    assert_eq!(quantity(h, medicine).await?, 1);
    let (result, _, command) = wire_conversation(
        owner,
        admitted,
        ottokar,
        donation,
        false,
        vec!["hi", "donate medicine", "yes"],
    )
    .await?;
    assert_eq!(result, NpcIntentDisposition::Ok);
    assert_eq!(quantity(h, medicine).await?, 0);
    assert_eq!(quantity(h, belongings).await?, 1);
    let payload = oteryn_protocol_oteryn::npc_service::encode_npc_talk_intent(
        &oteryn_protocol_oteryn::npc_service::NpcTalkIntent {
            npc_actor: ottokar,
            text: "yes".into(),
        },
    )
    .map_err(debug)?;
    super::quest_world_callbacks_fixtures::wire(owner, admitted, command, 7, payload).await?;
    let (result, _, _) = wire_conversation(
        owner,
        admitted,
        ottokar,
        donation,
        false,
        vec!["hi", "donate medicine", "yes"],
    )
    .await?;
    assert_eq!(result, NpcIntentDisposition::Rejected);
    let receipts: Vec<String> = sqlx::query_scalar("SELECT resulting_tally::text FROM game_world_change_contributions WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=1 AND resource=$2")
        .bind(world.as_bytes().as_slice()).bind(rule.resource.key()).fetch_all(&h.pool).await?;
    assert_eq!(receipts, [rule.threshold.get().to_string()]);
    assert!(h.root.world_change_active(world, key).await?);

    for (epoch, epidemic) in [(2_u64, false), (3, true)] {
        sqlx::query("UPDATE game_world_reset_active SET reset_epoch=$2::text::numeric WHERE world_id=encode($1,'hex')::uuid")
            .bind(world.as_bytes().as_slice()).bind(epoch.to_string()).execute(&h.pool).await?;
        let day = h
            .root
            .world_changes(world, epoch)
            .await?
            .ok_or("following day")?;
        assert_eq!(is_active(&day, key), epidemic);
        assert_eq!(rule.suppresses_loot(day.swamp_fever), !epidemic);
        assert_eq!(h.root.world_changes(world, epoch).await?, Some(day));
    }
    Ok(())
}
