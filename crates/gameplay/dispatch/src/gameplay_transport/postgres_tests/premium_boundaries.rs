use super::fixture::{Harness, debug, run};
use super::npcfix_m38_travel_guards_fixtures::NoPremium;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
use crate::durability::npc_travel::TravelRefusal;
use crate::durability::quest_state::{QuestCause, QuestTransitionOutcome, QuestTransitionRequest};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::NpcTalkBook;
use oteryn_gameplay_quests::quest::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestStateCatalogue, QuestTransition,
    loader::load_embedded_quest_state,
};
use std::sync::Arc;

#[test]
fn free_account_refused_at_premium_boundaries() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("premium-boundaries", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "premium_boundaries", true, false)
                .await?;
            let result = check_quotes(&h).await;
            h.cleanup().await?;
            result
        })
    })
}

async fn check_quotes(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let owner = deps.owner(h, &authority);
    let session = deps.admitted.game_session_id;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "current fence")?
        .ok_or("current fence")?;
    let catalogue = NpcDataCatalogue::load(
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
        std::ffi::OsStr::new("world"),
        npc_catalogue_preproduction_limits(),
    )
    .map_err(debug)?;
    let book = NpcTalkBook::from_model(&catalogue.service_model_for_project().map_err(debug)?);
    let route = |npc: &str, destination: &str| {
        book.get(&format!("oteryn:npc.{npc}"))
            .and_then(|entry| {
                entry
                    .travel_routes
                    .iter()
                    .find(|r| r.route.key == destination)
            })
            .cloned()
            .ok_or_else(|| format!("missing production route {npc}/{destination}"))
    };
    let quote = |fence, route| {
        h.root
            .quote_npc_travel(&authority, &h.node, fence, route, &NoPremium)
    };
    for (npc, destination) in [
        ("captain_bluebear", "edron"),
        ("captain_seagull", "gray_island"),
        ("captain_seahorse", "oramond"),
        ("karith", "port_hope"),
    ] {
        assert_eq!(
            quote(fence, route(npc, destination)?)
                .await
                .map_err(debug)?,
            Err(TravelRefusal::PremiumRequired),
            "{npc}/{destination}",
        );
    }
    let inbound_passages = [
        ("captain_bluebear", "yalahar"),
        ("captain_fearless", "yalahar"),
        ("captain_greyhound", "yalahar"),
        ("captain_sinbeard", "yalahar"),
    ];

    let free_passages = [
        ("karith", "ab_dendriel"),
        ("karith", "carlin"),
        ("karith", "thais"),
        ("karith", "venore"),
    ];
    for (npc, destination) in free_passages.into_iter().chain(inbound_passages) {
        assert_eq!(
            quote(fence, route(npc, destination)?)
                .await
                .map_err(debug)?,
            Err(TravelRefusal::UnavailableRoute),
            "{npc}/{destination} still requires the quest",
        );
    }

    // Arrange the all-routes milestone through the fenced Character writer.
    let track_key = "oteryn:quest-progress/quest/u8_4/in_service_of_yalahar/searoutes_around_yalahar/towns_counter";
    let transition_key = "oteryn:quest-transition/fixture/yalahar-sea-routes";
    let source = load_embedded_quest_state("content-1").map_err(debug)?;
    let track = source
        .catalogue()
        .track(track_key)
        .ok_or("sea routes track")?;
    let transition = QuestTransition {
        key: transition_key.into(),
        quest: track.quest.clone(),
        completes: false,
        experience: None,
        world_change: None,
        effects: vec![QuestEffect {
            track: track.key.clone(),
            from: QuestComparison::Eq(track.initial),
            effect: QuestEffectKind::Set(5),
        }],
    };
    let catalogue = QuestStateCatalogue::new("content-1", vec![track.clone()], vec![transition])
        .map_err(debug)?;
    let cause = QuestCause::Command(CommandRef::new(session, CommandId::new(1).map_err(debug)?));
    let outcome = owner
        .revision_sequencer
        .acquire(fence.character_id)
        .await
        .commit_quest_transition(
            &h.root,
            &authority,
            &h.node,
            fence,
            QuestTransitionRequest {
                transition_key: transition_key.into(),
                cause,
            },
            Arc::new(catalogue),
        )
        .await
        .map_err(debug)?;
    let QuestTransitionOutcome::Committed(receipt) = outcome else {
        return Err(format!("sea routes milestone did not commit: {outcome:?}").into());
    };
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "committed fence")?
        .ok_or("committed fence")?;
    assert_eq!(
        fence.expected_character_revision,
        receipt.committed_character_revision
    );
    for (npc, destination) in free_passages.into_iter().chain(inbound_passages) {
        let passage = route(npc, destination)?;
        let fare = passage.route.price;
        assert_eq!(
            quote(fence, passage).await.map_err(debug)?,
            Ok(fare),
            "{npc}/{destination}"
        );
    }
    Ok(())
}
