use super::fixture::{Harness, debug, id};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::durability::quest_state::npc_program::NpcProgramRequest;
use crate::durability::quest_state::{QuestTransitionOutcome, npc_program};
use crate::foundation::{CommandId, CommandRef, GameSessionId, WorldId};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::npc_rules::NpcRuleTrigger;
use std::collections::BTreeMap;

const NPC: &str = "oteryn:npc.gnomelvis";
const START: &str = "oteryn:quest-npc/bigfoot_s_burden_quest/gnomelvis/musical-start-True";

fn track(name: &str) -> String {
    format!("oteryn:quest-progress/quest/u9_60/bigfoots_burden/{name}")
}

fn request(session: GameSessionId, command_id: u64) -> TestResult<NpcProgramRequest> {
    Ok(NpcProgramRequest {
        command: CommandRef::new(session, CommandId::new(command_id).map_err(debug)?),
        npc: NPC.into(),
        trigger: NpcRuleTrigger::Say,
        message: "musical".into(),
        topic: 0,
        transition_key: START.into(),
    })
}

#[test]
fn train6_melody_preview_has_seven_command_bound_tones() -> TestResult {
    let session = GameSessionId::decode(&id(49)).map_err(debug)?;
    let catalogue = super::quest_container_chests_fixtures::embedded_catalogue()?;
    let tracks = BTreeMap::from([(track("quest_line"), 19)]);
    let plan = |command_id| -> TestResult<_> {
        npc_program::preview(
            &request(session, command_id)?,
            &tracks,
            &catalogue,
            0,
            &npc_program::NpcEligibility::default(),
        )
        .map_err(debug)?
        .ok_or_else(|| "Gnomelvis start plan".into())
    };
    let planned = plan(801)?;
    assert_eq!(planned.selected_rule_keys, [START]);
    assert_eq!(planned.track_changes.len(), 9);
    assert_eq!(planned.track_changes, plan(801)?.track_changes);
    // The fixed commands pin the source domain and all seven note indices.
    for (plan, tones) in [
        (planned, [4, 2, 2, 1, 3, 1, 4]),
        (plan(802)?, [4, 3, 1, 4, 3, 3, 3]),
    ] {
        for (index, tone) in tones.into_iter().enumerate() {
            let key = track(&format!("melody_tone{}", index + 1));
            let change = plan
                .track_changes
                .iter()
                .find(|change| change.key == key)
                .ok_or("tone change")?;
            assert_eq!(change.after, tone);
        }
    }
    Ok(())
}

#[test]
fn train6_melody_uses_native_owner() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(scenario)?;
    eprintln!("POSTGRES_CASE_COMPLETED train6_melody_uses_native_owner");
    Ok(())
}

async fn scenario(admin: String) -> TestResult {
    reset();
    let h = Harness::create_with_admission_seed(admin, "train6_melody", false, false).await?;
    let result = async {
        let fresh = prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let (generation, pin) =
            super::death_ml_loss_composed::production_generation_with_pin(world, "content-1")?;
        let active = generation.active().ok_or("active gameplay")?;
        super::tutorial_vitals_fixture::publish_native_activation(&h, &pin).await?;
        super::tutorial_vitals_fixture::native_asset_revisions(&h, active).await?;
        let room = pin.qualified_room().clone();
        let (channel_pin, _, _, _) = pin.into_channel_parts();
        let native = active.native_gameplay().ok_or("native gameplay")?;
        let deps = Dependencies::with_content(channel_pin, room, native.spell_book().clone())?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        owner.quest_catalogue = Some(super::quest_container_chests_fixtures::embedded_catalogue()?);
        native
            .install_companion_policies(&mut *owner.runtime.lock().await)
            .map_err(debug)?;
        super::tutorial_vitals_fixture::admit(&owner, &deps, &fresh).await?;
        let mut admitted = deps.admitted;
        owner.admit_progression_session(&mut admitted).await;
        deps.initialize(&owner).await;
        let character = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "quest fence")?
            .ok_or("quest fence")?
            .character_id;
        let [npc] = super::classic_quests_fixtures::install(&owner, &admitted, [NPC]).await?;
        let stage = track("quest_line");
        super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
            &h,
            &owner,
            &admitted,
            &[(stage.clone(), 19)],
            114,
        )
        .await?;
        owner.admit_quest_session(&admitted).await;

        super::classic_quests_fixtures::talk(&mut owner, &admitted, npc, 800, "hi").await?;
        let reply =
            super::classic_quests_fixtures::talk(&mut owner, &admitted, npc, 801, "musical")
                .await?;
        assert!(
            reply
                .iter()
                .any(|line| line.contains("Everyone has a very personal melody"))
        );
        let replay = h
            .root
            .reconcile_npc_program(
                &authority,
                character,
                request(admitted.game_session_id, 801)?,
            )
            .await
            .map_err(debug)?
            .ok_or("saved melody receipt")?;
        assert_eq!(replay.reply, reply);
        let QuestTransitionOutcome::AlreadyCommitted(receipt) = replay.transition else {
            return Err("melody receipt replay".into());
        };
        assert_eq!(receipt.changes.len(), 9);
        assert_eq!(
            receipt.committed_character_revision.get(),
            receipt.original_character_revision.get() + 1
        );
        let stored = h
            .root
            .read_character_quest_state(&authority, character)
            .await
            .map_err(debug)?;
        assert_eq!(stored.tracks().get(&stage), Some(&21));
        assert_eq!(stored.tracks().get(&track("melody_status")), Some(&1));
        for note in 1..=7 {
            let key = track(&format!("melody_tone{note}"));
            let change = receipt
                .changes
                .iter()
                .find(|change| change.track == key)
                .ok_or("tone receipt")?;
            assert!((1..=4).contains(&change.after));
            assert_eq!(stored.tracks().get(&key), Some(&change.after));
        }

        let reminder =
            super::classic_quests_fixtures::talk(&mut owner, &admitted, npc, 802, "musical")
                .await?;
        assert!(
            reminder
                .iter()
                .any(|line| line.contains("Use the harmonic crystals"))
        );
        assert_eq!(
            h.root
                .read_character_quest_state(&authority, character)
                .await
                .map_err(debug)?,
            stored
        );
        let receipts: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$1",
        )
        .bind(START)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(receipts, 1);
        Ok(())
    }
    .await;
    let cleanup = h.cleanup().await;
    result.and(cleanup)
}
