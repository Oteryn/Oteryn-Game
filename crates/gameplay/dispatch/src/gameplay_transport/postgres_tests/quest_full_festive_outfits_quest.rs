//! First Dragon victory credit through both of Muriel's Festive exchanges.
use super::fixture::{Harness, debug, id};
use super::m39_bone_journey_fixtures::stage;
use super::qengine_outfit_stories_fixtures::{quantity, select_outfit_capabilities, supply};
use super::qengine_rewards_fixtures::{wire_conversation, wire_reward};
use super::quest_world_callbacks_fixtures::scenario::quest_npc_scenario;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::durability::{
    character_progression::ExperienceRewardOccurrence,
    quest_state::{
        QuestCause, QuestTransitionOutcome,
        native_kills::{NativeDeathSource, NativeQuestDeath},
        source_deaths::SourceDeathContext,
    },
};
use oteryn_gameplay_quests::quest::{
    reward_callbacks::offered_for, source_deaths, world_callbacks::Position,
};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use std::time::Instant;

const NAME: &str = "festive_outfits_full_journey";
const QUEST: &str = "oteryn:quest.festive_outfits_quest";
const MURIEL: &str = "oteryn:npc.muriel";
const OUTFIT: &str = "oteryn:outfit.festive";

#[test]
fn festive_outfits_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            let record =
                super::npc_placement_fixtures::published(MURIEL)?.ok_or("Muriel placement")?;
            let cell = &record["cell"];
            let at = Position {
                x: u16::try_from(cell["x"].as_u64().ok_or("Muriel x")?)?,
                y: u16::try_from(cell["y"].as_u64().ok_or("Muriel y")?)?,
                floor: -i8::try_from(cell["floor"].as_u64().ok_or("Muriel floor")?)?,
            };
            quest_npc_scenario(at, Some(40), true, 16, |owner, admitted, h| {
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

// Begin at the parent quest's terminal event. The production writer checks
// the room and the admitted character and earns the reward permission.
async fn victory(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult {
    let session = admitted.game_session_id;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|_| "fence")?
        .ok_or("fence")?;
    let rule = source_deaths::rule("oteryn:quest-transition/first-dragon/source-victory")
        .ok_or("First Dragon victory")?;
    let [left, top, _, _, floor] = rule.room.ok_or("defeat room")?;
    let death = NativeQuestDeath {
        transition: rule.transition.clone(),
        creature: rule.creature.clone(),
        observed_revision: fence.expected_character_revision.get(),
        definition_hash: None,
        source: NativeDeathSource::Source(SourceDeathContext {
            scope: fence.runtime_scope,
            scope_generation: fence.scope_ownership_generation.get(),
            character: *fence.character_id.as_bytes(),
            session,
            lease_generation: fence.character_lease_generation,
            position: [left, top, floor],
            dealt_damage: false,
            protected_victory: None,
            top_damage_character: None,
        }),
    };
    let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
    let occurrence = ExperienceRewardOccurrence::from_bytes(id(111)).map_err(debug)?;
    let outcome = slot
        .commit_native_quest_kill_with_admission(
            owner.root,
            owner.character,
            owner.holder,
            fence,
            QuestCause::CreatureDeath(occurrence),
            &death,
            owner.quest_catalogue.clone().ok_or("quest catalogue")?,
            &owner.premium_coordinator,
            None,
        )
        .await
        .map_err(debug)?;
    assert!(matches!(outcome, QuestTransitionOutcome::Committed(_)));
    drop(slot);
    owner.refresh_quest_session(session, false).await;
    Ok(())
}

async fn rewards(h: &Harness, addons: &[u8]) -> TestResult {
    let grants: Vec<String> = sqlx::query_scalar(
        "SELECT unlock_key FROM game_account_appearance_unlocks WHERE unlock_key LIKE $1 ORDER BY unlock_key"
    ).bind(format!("{OUTFIT}/quest-grant/%")).fetch_all(&h.pool).await?;
    assert_eq!(
        grants,
        addons
            .iter()
            .map(|bit| format!("{OUTFIT}/quest-grant/{bit}"))
            .collect::<Vec<_>>()
    );
    let earned: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/reason_to_celebrate'"
    ).fetch_one(&h.pool).await?;
    assert_eq!(earned, i64::from(addons == [0, 1, 2]));
    Ok(())
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    select_outfit_capabilities(owner, admitted)?;
    let rows = offered_for(owner.quest_catalogue.as_deref().ok_or("catalogue")?)?;
    let row = |suffix: &str| {
        let key = format!("oteryn:quest-reward/l2-festive-{suffix}");
        rows.iter().find(|c| c.key == key).ok_or(key)
    };
    let base = row("base")?;
    let feathers = &base.storage[0].track;
    // Collapse travel between the two NPCs as in the outfit story fixture.
    let [dragon, muriel] = super::classic_quests_fixtures::install_with_offsets(
        owner,
        admitted,
        [&base.npc, MURIEL],
        Some([(0, 1), (1, 0)]),
    )
    .await?;
    assert_eq!(stage(h, feathers).await?, None);
    assert_eq!(
        wire_reward(owner, admitted, muriel, row("mask")?, false)
            .await?
            .0,
        NpcIntentDisposition::Rejected
    );
    rewards(h, &[]).await?;
    victory(owner, admitted).await?;
    assert_eq!(stage(h, feathers).await?, Some(1));
    let (result, catalogues, _) = wire_reward(owner, admitted, dragon, base, true).await?;
    assert_eq!(result, NpcIntentDisposition::Ok);
    assert!(catalogues.iter().any(|c| {
        c.outfits
            .iter()
            .any(|o| o.key == OUTFIT && o.permitted_addons == 0)
    }));
    assert_eq!(stage(h, feathers).await?, Some(2));
    rewards(h, &[0]).await?;

    let mut bags = Vec::new();
    let mut occurrence = 500;
    for (word, item, count, bit) in [
        ("mask", "oteryn:item.tibia.i25088", 3, 1),
        ("feather", "oteryn:item.tibia.i25089", 50, 2),
    ] {
        let trade = row(&format!("{word}-outfit"))?;
        // The older "addons" conversation must enforce the same admission at hand-in.
        for exchange in [trade, row(word)?] {
            assert_eq!(exchange.minimum_level, Some(40), "{}", exchange.key);
            assert!(exchange.requires_premium, "{}", exchange.key);
            assert_eq!(exchange.quest, QUEST);
        }
        let [payment] = trade.take.as_slice() else {
            return Err("one Festive ingredient".into());
        };
        assert_eq!((payment.item.as_str(), payment.count), (item, count));
        let track = &trade.storage[0].track;
        assert_eq!(stage(h, track).await?, None);
        // Externally traded materials, including enough for a second exchange.
        let mut stock = payment.clone();
        stock.count *= 2;
        supply(owner, admitted, h, &stock, &mut bags, &mut occurrence).await?;
        let held = quantity(h, item).await?;
        assert!(held >= i64::from(stock.count));
        let earned = &[0, 1, 2][..=bit];
        for replay in [false, true] {
            let (result, catalogues, _) = wire_conversation(
                owner,
                admitted,
                muriel,
                trade,
                !replay,
                vec!["hi", "outfit", "yes", "yes", word],
            )
            .await?;
            if replay {
                assert_eq!(result, NpcIntentDisposition::Rejected);
            } else {
                assert_eq!(result, NpcIntentDisposition::Ok, "{word}");
                let mask = if bit == 1 { 1 } else { 3 };
                assert!(catalogues.iter().any(|c| {
                    c.outfits
                        .iter()
                        .any(|o| o.key == OUTFIT && o.permitted_addons == mask)
                }));
            }
            assert_eq!(quantity(h, item).await?, held - i64::from(count));
            assert_eq!(stage(h, track).await?, Some(2));
            rewards(h, earned).await?;
        }
    }
    eprintln!("POSTGRES_EXECUTED {NAME} both addons and Reason to Celebrate");
    Ok(())
}
