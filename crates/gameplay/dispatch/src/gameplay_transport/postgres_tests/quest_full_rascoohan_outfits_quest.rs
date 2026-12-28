//! Two slices. Enrol and obtain the raid equipment, then start a separate Premium character
//! next to Ratmiral to exercise real lethal settlement, personal loot and USE.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    classic_quests_fixtures::{install_positions, talk},
    fixture::{Harness, debug},
    m39_bone_journey_fixtures::{carried, stage},
    qengine_rewards_fixtures::talk_outcome,
    qengine_voucher_stories_fixtures::{mask, use_native},
    quest_world_callbacks_fixtures::{callback, scenario::quest_npc_scenario},
};
use crate::durability::reward_claim_mint::boss_reward::{
    BossRewardCollectRequest, BossRewardCollectionStatus, BossRewardSelection,
};
use crate::foundation::{CommandId, CommandRef};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{
    npc_rules::NpcRuleCatalog, source_deaths, world_callbacks::Position,
};
use oteryn_protocol_oteryn::{
    boss_rewards::{COMMAND_TYPE_BOSS_REWARD_TAKE, TakeRequest, encode_take_request},
    world_object::UseDisposition,
};
use std::time::Instant;

const NAME: &str = "rascoohan_outfits_quest";
const SOAP: u16 = 35595;
const BRUSH: u16 = 35695;

#[test]
fn campaign_entry_and_ratmiral_loot_to_honorary_rascoohan() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            let encounter = callback("boss-fight-ratmiral-blackwhiskers")?
                .effects
                .encounter
                .clone()
                .ok_or("Ratmiral encounter")?;
            let boss = encounter
                .monsters
                .iter()
                .find(|m| m.creature == "oteryn:creature.ratmiral_blackwhiskers")
                .ok_or("Ratmiral")?;
            let (_, position) = eustacio()?;
            let level = Some(encounter.minimum_level);
            quest_npc_scenario(position, level, true, 16, |owner, admitted, h| {
                Box::pin(entry(owner, admitted, h))
            })?;
            quest_npc_scenario(boss.position, level, true, 16, |owner, admitted, h| {
                Box::pin(rewards(owner, admitted, h))
            })
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn eustacio() -> TestResult<(
    &'static oteryn_gameplay_quests::quest::npc_rules::NpcRule,
    Position,
)> {
    let program = NpcRuleCatalog::runtime()
        .map_err(debug)?
        .program("oteryn:quest.a_pirates_tail")
        .ok_or("pirate campaign")?;
    let greet = program
        .document
        .rules
        .iter()
        .find(|r| r.key.ends_with("/eustacio/greet-before-access"))
        .ok_or("Eustacio greeting")?;
    let placement =
        super::npc_placement_fixtures::published(&greet.npc)?.ok_or("Venore harbour")?;
    let at: Position = serde_json::from_value(placement["cell"].clone())?;
    Ok((
        greet,
        Position {
            floor: -at.floor,
            ..at
        },
    ))
}

async fn entry(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let (greet, at) = eustacio()?;
    let [npc] = install_positions(owner, admitted, [&greet.npc], [at]).await?;
    assert_eq!(talk(owner, admitted, npc, 100, "hi").await?, greet.reply);
    // Equipment and the boat are unavailable before accepting the mission.
    let actor = admitted.runtime_actor.ok_or("player")?;
    let before = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?
        .position();
    for (id, word) in [
        (101, "orb"),
        (102, "flintstone"),
        (103, "shortcut"),
        (104, "yes"),
    ] {
        let reply = talk_outcome(owner, admitted, npc, id, word).await?;
        assert!(
            reply.conversation.is_none_or(|c| c.lines.is_empty()),
            "{word}"
        );
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            before
        );
    }
    let tracks: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_tracks WHERE track_key LIKE '%/apirates_tail/%'",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(tracks, 0);
    for item in [35376, 35337] {
        assert_eq!(carried(h, item).await?, 0);
    }
    let points = "oteryn:quest-progress/quest/u12_60/apirates_tail/raid_points";
    assert!(!talk(owner, admitted, npc, 105, "mission").await?.is_empty());
    assert!(!talk(owner, admitted, npc, 106, "yes").await?.is_empty());
    assert_eq!(stage(h, points).await?, Some(0));
    for (id, word, item) in [(107, "orb", 35376), (108, "flintstone", 35337)] {
        assert!(!talk(owner, admitted, npc, id, word).await?.is_empty());
        assert_eq!(carried(h, item).await?, 1);
    }
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native content")?;
    native
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    super::creature_death_fixtures::death(owner, admitted, "oteryn:creature.spyrat_east", 109)
        .await?;
    assert_eq!(stage(h, points).await?, Some(5));
    let _ = talk_outcome(owner, admitted, npc, 110, "status").await?;
    assert_ne!(
        stage(
            h,
            "oteryn:quest-progress/quest/u12_60/apirates_tail/passage_revealed"
        )
        .await?,
        Some(1)
    );
    super::qd_world_fixtures::select_talk_capabilities(
        owner,
        admitted,
        &[3, 4, 6, 11, 15, 18, 25],
    )?;
    let cell = Position {
        x: u16::try_from(before.x)?,
        y: u16::try_from(before.y)?,
        floor: -i8::try_from(before.floor)?,
    };
    // A separately purchased soap proves that an addon cannot bypass the base.
    let mut ordinal = 600;
    super::qengine_voucher_stories_fixtures::mint_at(owner, admitted, SOAP, 1, &mut ordinal, cell)
        .await?;
    use_native(owner, admitted, SOAP, UseDisposition::RequirementNotMet).await?;
    assert_eq!(carried(h, SOAP.into()).await?, 1);
    eprintln!(
        "POSTGRES_EUSTACIO accepted mission, received both tools and earned five raid points"
    );
    Ok(())
}

async fn rewards(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let rule = source_deaths::rules()?
        .iter()
        .find(|r| {
            r.creature == "oteryn:creature.ratmiral_blackwhiskers" && r.outfit_reward.is_some()
        })
        .ok_or("Ratmiral death")?;
    let reward = rule.outfit_reward.as_ref().ok_or("base outfit")?;
    assert_eq!(reward.outfit, "oteryn:outfit.rascoohan");
    let [credit] = rule.effects.as_slice() else {
        return Err("one kill flag".into());
    };
    assert_eq!(stage(h, &credit.track).await?, None);
    super::qd_world_fixtures::select_talk_capabilities(
        owner,
        admitted,
        &[3, 4, 6, 11, 15, 18, 25],
    )?;
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native content")?;
    native
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    // Empty bag only. No seeded voucher, unlock or quest stage.
    super::item_look_fixtures::seed_main_backpack(h, &[]).await?;
    super::creature_death_fixtures::death(owner, admitted, &rule.creature, 1000).await?;
    assert_eq!(stage(h, &credit.track).await?, Some(1));
    let trust = "oteryn:quest-progress/quest/u12_60/apirates_tail/trust_points";
    assert_eq!(stage(h, trust).await?, Some(100));
    mask(owner, admitted, &reward.outfit, 0).await?;
    let mut kills = 1;
    for (item, expected) in [(SOAP, 1), (BRUSH, 3)] {
        let key = format!("oteryn:item.tibia.i{item}");
        // Native drops are deterministic for the fixture's successive actor generations.
        // Bound the search and fail if the production table stops yielding either item.
        let (death, ordinal) = loop {
            if let Some(row) = sqlx::query_as::<_,(Vec<u8>,i32)>(
                "SELECT uuid_send(death_id), item_ordinal FROM game_boss_reward_items WHERE definition_production_key=$1 AND quantity=1 AND NOT expired AND collected_transaction_id IS NULL ORDER BY death_id,item_ordinal LIMIT 1"
            ).bind(&key).fetch_optional(&h.pool).await? {break row}
            assert!(kills < 512, "missing Ratmiral drop {key}");
            super::creature_death_fixtures::death(owner, admitted, &rule.creature, 1000 + kills)
                .await?;
            kills += 1;
        };
        let take = TakeRequest {
            death: death.try_into().map_err(|_| "death UUID")?,
            ordinal: u16::try_from(ordinal)?,
        };
        let before = carried(h, item.into()).await?;
        assert_eq!(before, 0, "voucher must come from Ratmiral");
        let command = 2000 + u64::from(item);
        collect(
            owner,
            admitted,
            &take,
            command,
            BossRewardCollectionStatus::Collected,
        )
        .await?;
        assert_eq!(carried(h, item.into()).await?, before + 1);
        collect(
            owner,
            admitted,
            &take,
            command + 1,
            BossRewardCollectionStatus::Empty,
        )
        .await?;
        assert_eq!(carried(h, item.into()).await?, before + 1);
        use_native(owner, admitted, item, UseDisposition::Committed).await?;
        assert_eq!(carried(h, item.into()).await?, before);
        mask(owner, admitted, &reward.outfit, expected).await?;
        let awards:i64 = sqlx::query_scalar("SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/honorary_rascoohan'").fetch_one(&h.pool).await?;
        assert_eq!(awards, i64::from(expected == 3));
    }
    assert_eq!(stage(h, trust).await?, Some(i64::try_from(kills)? * 100));
    let bases: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_appearance_unlock_receipts WHERE unlock_key=$1",
    )
    .bind(reward.grant_key(0))
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(bases, 1);
    eprintln!("POSTGRES_RATMIRAL kills={kills} both drops collected and Honorary Rascoohan earned");
    Ok(())
}

// As in questpc7_tokens, exercise the production TAKE owner with the physical
// chest interaction supplied by the fixture. The death and ordinal are earned.
async fn collect(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    take: &TakeRequest,
    id: u64,
    expected: BossRewardCollectionStatus,
) -> TestResult {
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    let mut intent = COMMAND_TYPE_BOSS_REWARD_TAKE.to_be_bytes().to_vec();
    intent.extend_from_slice(&encode_take_request(take).map_err(debug)?);
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|_| "fence")?
        .ok_or("fence")?
        .item_fence();
    let permit = owner
        .optional_spell_lane_permit()
        .await
        .ok_or("reward lane")?;
    let result = owner
        .root
        .collect_boss_rewards(
            &permit,
            owner.character,
            owner.holder,
            fence,
            BossRewardCollectRequest {
                command: CommandRef::new(
                    admitted.game_session_id,
                    CommandId::new(id).map_err(debug)?,
                ),
                selection: BossRewardSelection::Item {
                    death: take.death,
                    ordinal: take.ordinal,
                },
                intent,
                source_placement: "oteryn:reward-chest.rascoohan_fixture".into(),
                content_revision: format!(
                    "sha256:{}",
                    native
                        .source_digest()
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect::<String>()
                ),
                ruleset_revision: crate::interaction_chest_use::entry_chest::RULESET_REVISION
                    .into(),
                sim_revision: crate::interaction_chest_use::entry_chest::SIM_REVISION.into(),
            },
            &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
            false,
        )
        .await?
        .ok_or("collection")?;
    assert_eq!(
        (result.status, result.moved),
        (
            expected,
            u16::from(expected == BossRewardCollectionStatus::Collected)
        )
    );
    Ok(())
}
