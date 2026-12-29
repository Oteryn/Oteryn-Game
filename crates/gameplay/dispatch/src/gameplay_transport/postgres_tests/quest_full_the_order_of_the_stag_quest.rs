//! Slice through the Etzel writ offer. The cathedral has no pick or chest callback.
use super::classic_quests_fixtures::{install, progress, talk};
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::quest_state::{
    QuestCause, QuestTransitionOutcome, QuestTransitionRequest, npc_program::NpcProgramRequest,
};
use crate::durability::stag_beaks::STAGE;
use crate::foundation::{CommandId, CommandRef, WorldId};
use oteryn_gameplay_quests::quest::{
    QuestStateCatalogue, hero_of_bounac as lion, loader,
    npc_rules::{NpcRuleCatalog, NpcRuleGuard, NpcRuleTrigger},
};
use std::{sync::Arc, time::Instant};

#[test]
fn stag_lion_gate_and_etzel_writ_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "stag-writ",
        256 << 20,
        || {
            run(async |admin| {
                let h = Harness::create_appearance(admin, "stag_writ").await?;
                let result = exercise(&h).await;
                let cleanup = h.cleanup().await;
                result?;
                cleanup
            })
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED stag-writ duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn exercise(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (generation, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    let active = generation.active().ok_or("active")?;
    let room = pin.qualified_room().clone();
    let (channel_pin, _, _, _) = pin.into_channel_parts();
    let deps = Dependencies::with_content(
        channel_pin,
        room,
        active
            .native_gameplay()
            .ok_or("native")?
            .spell_book()
            .clone(),
    )?;
    let premium = super::qengine_endgame_stories_fixtures::current_premium(h).await?;
    let mut owner = deps.owner(h, &authority);
    owner.premium_coordinator = Some(&premium);
    owner.active_generation = Some(active);
    let loaded = loader::load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = loaded.catalogue();
    let stag = catalogue.track(STAGE).ok_or("Stag questline")?;
    let source = NpcRuleCatalog::runtime()
        .map_err(debug)?
        .program(&stag.quest)
        .ok_or("Stag dialogue")?;
    let rule = |suffix: &str| {
        source
            .document
            .rules
            .iter()
            .find(|r| r.npc == lion::NPC && r.key.ends_with(suffix))
            .ok_or("Kesar dialogue")
    };
    let offer = rule("/writ-offer")?;
    let required = offer
        .guards
        .iter()
        .find_map(|guard| match guard {
            NpcRuleGuard::Storage { track, value, .. } if track == lion::MISSION => Some(*value),
            _ => None,
        })
        .ok_or("Lion prerequisite")?;
    owner.quest_catalogue = Some(Arc::new(catalogue.clone()));
    let mut admitted = deps.admitted;
    let session = admitted.game_session_id;
    // Kesar offers the writ to Premium players from level 250.
    owner.admit_premium(id(40), session);
    super::qengine_outfit_stories_fixtures::seed_production_progression_context(h, &owner, session)
        .await?;
    super::w11_journey_session::prepare(&deps, &owner, &mut admitted).await?;
    let level = offer
        .guards
        .iter()
        .find_map(|guard| match guard {
            NpcRuleGuard::Level { value, .. } => Some(*value),
            _ => None,
        })
        .ok_or("writ level")?;
    super::qengine_outfit_stories_fixtures::earn_level(
        &owner,
        &admitted,
        &authority,
        u32::try_from(level)?,
    )
    .await?;
    assert!(owner.session_premium_gate(session).await.premium_current());
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("fence")?;
    // The live session must see the earned level, as the durable commit does.
    owner.states.level_refresh.mark([fence.character_id]);
    Box::pin(owner.refresh_level_up_vitals(deps.actor, session)).await;
    assert!(!owner.states.level_refresh.is_marked(fence.character_id));
    // The fixture starts a level-8 monk. A level refresh cannot rebase a
    // different vocation, so publish the earned level as character entry does.
    let earned = owner
        .root
        .read_character_progression(&authority, fence.character_id)
        .await
        .map_err(debug)?
        .ok_or("Stag progression")?
        .level;
    assert_eq!(earned, u32::try_from(level)?);
    {
        let runtime = owner.runtime.lock().await;
        owner
            .states
            .spell_states
            .lock()
            .await
            .get_mut(&runtime, deps.actor, session)
            .ok_or("Stag live state")?
            .facts
            .level = earned;
    }
    let [kesar] = install(&owner, &admitted, [&offer.npc]).await?;
    talk(&mut owner, &admitted, kesar, 1000, "hi").await?;
    let refused = talk(&mut owner, &admitted, kesar, 1001, "help").await?;
    assert_eq!(refused, rule("/lion-prerequisite")?.reply);
    assert!(
        !owner
            .root
            .read_character_quest_state(&authority, fence.character_id)
            .await
            .map_err(debug)?
            .tracks()
            .contains_key(STAGE)
    );

    // Start the earlier Lion quest at its post-siege report. Only the
    // canonical report may write this protected mission. No Stag track is
    // present in this prerequisite fixture or changed by the report.
    let report = catalogue.transition(lion::COMPLETE).ok_or("Lion report")?;
    let mut mission = catalogue
        .track(lion::MISSION)
        .ok_or("Lion mission")?
        .clone();
    mission.initial = required;
    let door = catalogue.track(lion::DOOR).ok_or("Lion door")?.clone();
    let prior = QuestStateCatalogue::new("content-1", vec![mission, door], vec![report.clone()])
        .map_err(debug)?;
    let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
    let result = slot
        .commit_quest_transition(
            owner.root,
            &authority,
            owner.holder,
            fence,
            QuestTransitionRequest {
                transition_key: lion::COMPLETE.into(),
                cause: QuestCause::Command(CommandRef::new(
                    session,
                    CommandId::new(1002).map_err(debug)?,
                )),
            },
            Arc::new(prior),
        )
        .await
        .map_err(debug)?;
    drop(slot);
    assert!(
        matches!(result, QuestTransitionOutcome::Committed(_)),
        "{result:?}"
    );
    owner.refresh_quest_session(session, false).await;
    assert_eq!(
        progress(&owner, &admitted, &authority, lion::MISSION).await?,
        required
    );
    let accepted = talk(&mut owner, &admitted, kesar, 1003, "help").await?;
    assert_eq!(accepted, offer.reply);
    assert_eq!(progress(&owner, &admitted, &authority, STAGE).await?, 1);
    let replay = owner
        .root
        .reconcile_npc_program(
            &authority,
            fence.character_id,
            NpcProgramRequest {
                command: CommandRef::new(session, CommandId::new(1003).map_err(debug)?),
                npc: offer.npc.clone(),
                trigger: NpcRuleTrigger::Say,
                message: "help".into(),
                topic: 0,
                transition_key: offer.key.clone(),
            },
        )
        .await
        .map_err(debug)?
        .ok_or("writ receipt")?;
    let QuestTransitionOutcome::AlreadyCommitted(receipt) = replay.transition else {
        return Err("expected the original writ receipt".into());
    };
    let [change] = receipt.changes.as_slice() else {
        return Err("expected only the Stag questline to change".into());
    };
    assert_eq!(change.track, STAGE);
    assert_eq!((change.before, change.after), (stag.initial, 1));
    let reminder = talk(&mut owner, &admitted, kesar, 1004, "help").await?;
    assert_eq!(reminder, rule("/writ-reminder")?.reply);
    assert_eq!(progress(&owner, &admitted, &authority, STAGE).await?, 1);
    Ok(())
}
