//! Verify Halloween selection and refusal of the duplicate Mad Mage raid.
//! Never inject a firing, kill, corpse or progress.
use super::fixture::{Harness, debug, fence, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::ProductionKey;
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::raid_live::RaidEffectProgress;
use oteryn_gameplay_encounter_rules::raid::{RaidCatalogue, RaidError};
use oteryn_gameplay_quests::quest::loader::load_embedded_quest_state;
use oteryn_protocol_oteryn::raid_schedule::decode_raid_schedule_state;
use std::time::Instant;

const NAME: &str = "mutated_pumpkin_raid_start_slice";

#[test]
fn mutated_pumpkin_raid_start_slice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            run(async |admin| {
                super::reset();
                let h = Harness::create_with_admission_seed(admin, NAME, true, false).await?;
                let result = exercise(&h).await;
                h.cleanup().await?;
                result
            })
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn exercise(h: &Harness) -> TestResult {
    let quests = load_embedded_quest_state("content-1").map_err(debug)?;
    let mut tracks = quests
        .catalogue()
        .declared_tracks()
        .filter(|track| track.quest == "oteryn:quest.the_mutated_pumpkin");
    let track = tracks.next().ok_or("pumpkin skinning track")?;
    assert!(track.key.ends_with("/skinned"));
    assert_eq!(track.initial, 0);
    assert!(tracks.next().is_none());

    let catalogue = RaidCatalogue::embedded()?;
    let key = ProductionKey::new("oteryn:raid.northern_darama_raids.the_mutated_pumpkin")?;
    let raid = catalogue.get(&key).ok_or("Halloween raid")?;
    assert!(raid.inactive_reasons.is_empty());
    assert!(catalogue.active().any(|entry| entry.key == raid.key));
    let firing = id(91);
    let seed = [7; 32];
    raid.select(seed, firing)?;

    // Their Master's Voice owns this boss, so the XML raid must stay blocked.
    let key = ProductionKey::new("raid:edron.madmage")?;
    let raid = catalogue.get(&key).ok_or("Mad Mage raid")?;
    assert_eq!(
        raid.inactive_reasons,
        ["world_change_owned:their_masters_voice"]
    );
    assert!(!catalogue.active().any(|entry| entry.key == raid.key));
    assert!(matches!(
        raid.select(seed, firing),
        Err(RaidError::InvalidDefinition)
    ));

    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let owner = deps.owner(h, &authority);
    let mut progress = RaidEffectProgress::default();
    // Neither an initial attempt nor its retry may publish a phantom boss.
    for command_id in [1, 2] {
        assert!(
            owner
                .drive_raid_firing(firing, &key, &catalogue, seed, 0, &mut progress)
                .await
                .is_err()
        );
        assert!(h.root.due_raid_firings(owner.channel_id).await?.is_empty());
        assert!(
            owner
                .runtime
                .lock()
                .await
                .raid_creatures(firing)
                .map_err(debug)?
                .is_empty()
        );
        let bytes = owner
            .raid_schedule(UseCommand {
                game_session_id: deps.admitted.game_session_id,
                command_id,
                item_fence: Some(fence(1)?.item_fence()),
            })
            .await
            .ok_or("raid status unavailable")?
            .map_err(|_| "raid query refused")?;
        let state = decode_raid_schedule_state(&bytes).map_err(debug)?;
        assert!(state.raid_key.is_empty());
        assert!(!state.running);
        assert_eq!((state.committed_steps, state.active_creatures), (0, 0));
    }
    Ok(())
}

// Check the generated personal stacks independently of the raid schedule.
// Boss settlement still scales the chance by the participant's contribution.
#[test]
fn mutated_pumpkin_personal_loot_has_fixed_stack_sizes() -> TestResult {
    use crate::content::creature_reward::LootTablesSection;

    let source: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/loot/the-mutated-pumpkin.json"
    ))?;
    let section: LootTablesSection = serde_json::from_slice(include_bytes!(
        "../../../../../../tools/content-schema/native-gameplay/loot-tables.json"
    ))?;
    let table = section
        .tables
        .iter()
        .find(|table| source["table"] == table.identity.key.as_str())
        .ok_or("Mutated Pumpkin loot table")?;
    let stacks = source["entries"].as_array().ok_or("personal stacks")?;
    assert_eq!(stacks.len(), 2);
    for stack in stacks {
        let entry = table
            .entries
            .iter()
            .find(|entry| stack["item"] == entry.item.key.as_str())
            .ok_or("missing personal drop")?;
        assert_eq!(entry.probability_ppm, Some(1_000_000));
        assert_eq!(entry.min_count, entry.max_count);
        assert_eq!(stack["count"], entry.min_count);
    }
    Ok(())
}
