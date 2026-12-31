//! Crystal 201189f8 usable_afflicted_outfit_items.lua and ottokar.lua.
//! Fandom Afflicted Outfits Quest/Spoiler also permits buying the two addons.
use super::fixture::Harness;
use super::m39_bone_journey_fixtures::carried;
use super::qengine_rewards_fixtures::{talk_outcome, wire_reward};
use super::qengine_voucher_stories_fixtures::{mask, mint_at, use_native};
use super::quest_world_callbacks_fixtures::scenario::quest_npc_scenario;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use oteryn_gameplay_quests::quest::reward_callbacks::{self, RewardCallback};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::time::Instant;

const NAME: &str = "afflicted_outfits_quest";
const OUTFIT: &str = "oteryn:outfit.afflicted";

fn exchange() -> TestResult<RewardCallback> {
    let quest = format!("oteryn:quest.{NAME}");
    reward_callbacks::load()?
        .into_iter()
        .find(|row| row.quest == quest)
        .ok_or_else(|| "missing Afflicted pouch exchange".into())
}

fn placement(trade: &RewardCallback) -> TestResult<Position> {
    let row = super::npc_placement_fixtures::published(&trade.npc)?.ok_or("Ottokar placement")?;
    let part = |key: &str| row["cell"][key].as_i64().ok_or("NPC coordinate");
    Ok(Position {
        x: u16::try_from(part("x")?)?,
        y: u16::try_from(part("y")?)?,
        floor: i8::try_from(-part("floor")?)?,
    })
}

#[test]
fn afflicted_outfits_hunt_exchange_and_addons() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            let mut at = placement(&exchange()?)?;
            at.y -= 1;
            // Prepare Premium, the adjacent staging tile and native encounters, no quest state.
            quest_npc_scenario(at, None, true, 16, |owner, admitted, h| {
                Box::pin(play(owner, admitted, h))
            })
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn rewards(h: &Harness) -> TestResult<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_account_appearance_unlock_receipts
                 WHERE source_kind='item_action'),
                (SELECT count(*) FROM game_account_achievements
                 WHERE achievement_key='oteryn:achievement/beak_doctor')",
    )
    .fetch_one(&h.pool)
    .await?)
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    super::qd_world_fixtures::select_talk_capabilities(
        owner,
        admitted,
        &[3, 4, 6, 11, 15, 18, 25],
    )?;
    owner
        .states
        .chat
        .admit(admitted.game_session_id, "Quest witness", owner.owner_now());
    let trade = exchange()?;
    let at = placement(&trade)?;
    assert_eq!(trade.npc, "oteryn:npc.ottokar");
    let [npc] =
        super::classic_quests_fixtures::install_positions(owner, admitted, [&trade.npc], [at])
            .await?;
    // Crystal ottokar.lua:61-68 only opens the exchange with a carried pouch.
    talk_outcome(owner, admitted, npc, 101, "hi").await?;
    let missing = talk_outcome(owner, admitted, npc, 102, "medicine").await?;
    assert_eq!(missing.disposition, NpcIntentDisposition::Ok);
    assert_eq!(
        missing.conversation.ok_or("Ottokar's pouch request")?.lines,
        [
            "I need a {medicine pouch}, to give you the {belongings of deceased}. Come back when you have them."
        ]
    );
    assert_eq!(carried(h, 12413).await?, 0);

    // Each kill rolls the production loot table and moves its drop out of the corpse.
    super::afflicted_loot_fixtures::hunt(owner, admitted, h).await?;
    let pieces = &oteryn_gameplay_items::item_cosmetics::rule("oteryn:item.tibia.i12551")
        .ok_or("cloth rule")?
        .required_items;
    assert_eq!(pieces, &[12551, 12552, 12553, 12554, 12555, 12556]);
    let premium = owner.premium_coordinator.take();
    use_native(owner, admitted, 12551, UseDisposition::PremiumRequired).await?;
    owner.premium_coordinator = premium;
    for &id in pieces {
        assert_eq!(carried(h, id).await?, 1);
    }
    assert_eq!(rewards(h).await?, (0, 0));
    use_native(owner, admitted, 12551, UseDisposition::Committed).await?;
    for &id in pieces {
        assert_eq!(carried(h, id).await?, 0);
    }
    mask(owner, admitted, OUTFIT, 0).await?;
    assert_eq!(rewards(h).await?, (1, 0));

    assert_eq!(carried(h, 12517).await?, 1);
    assert_eq!(carried(h, 12413).await?, 0);
    let (paid, _, _) = wire_reward(owner, admitted, npc, &trade, false).await?;
    assert_eq!(paid, NpcIntentDisposition::Ok);
    assert_eq!(carried(h, 12517).await?, 0);
    assert_eq!(carried(h, 12413).await?, 1);
    let (unpaid, _, _) = wire_reward(owner, admitted, npc, &trade, false).await?;
    assert_eq!(unpaid, NpcIntentDisposition::Rejected);
    assert_eq!(carried(h, 12413).await?, 1);
    let progress: i64 = sqlx::query_scalar(
        "SELECT progress FROM game_character_achievement_progress
         WHERE achievement_key='oteryn:achievement/doctor_doctor'",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(progress, 1);

    // Crystal random_items.lua:2-32. The shared bag catalogue lacks this draw.
    use_native(owner, admitted, 12413, UseDisposition::NothingToUse).await?;
    assert_eq!(carried(h, 12413).await?, 1);
    assert_eq!(carried(h, 12787).await?, 0);
    assert_eq!(carried(h, 12786).await?, 0);
    eprintln!(
        "Afflicted: earned cloth, base and pouch exchange verified; switching to purchased addons"
    );

    // Only the bell, mask and a duplicate mask for the replay are bought elsewhere.
    let mut ordinal = 600;
    for (id, bits, expected) in [(12787, 1, (2, 0)), (12786, 3, (3, 1))] {
        mint_at(owner, admitted, id, 1, &mut ordinal, at).await?;
        use_native(owner, admitted, id, UseDisposition::Committed).await?;
        assert_eq!(carried(h, u32::from(id)).await?, 0);
        mask(owner, admitted, OUTFIT, bits).await?;
        assert_eq!(rewards(h).await?, expected);
    }
    // Owned cosmetic USE acknowledges the command but refuses a second grant or charge.
    mint_at(owner, admitted, 12786, 1, &mut ordinal, at).await?;
    use_native(owner, admitted, 12786, UseDisposition::Committed).await?;
    assert_eq!(carried(h, 12786).await?, 1);
    assert_eq!(rewards(h).await?, (3, 1));
    mask(owner, admitted, OUTFIT, 3).await
}
