//! One player's committed Use credits a player beside it, once, in the bystander's own receipt.
use super::TestResult;
use super::fixture::{Harness, debug, id, run};
use crate::durability::quest_state::{
    QuestCause, QuestTransitionOutcome, QuestTransitionRequest, SourceStepOccurrence,
};
use crate::foundation::{CommandId, CommandRef, GameSessionId};
use oteryn_gameplay_quests::quest::{QuestStateCatalogue, QuestTrack, authored_bindings::Bindings};
use std::sync::Arc;

const QUEST: &str = "oteryn:quest.nearby_use_fixture";
const TRACK: &str = "oteryn:quest-progress/nearby-use-fixture/pump";
const PUMP: &str = "oteryn:quest-callback/nearby-use-fixture/pump";

fn catalogue() -> TestResult<Arc<QuestStateCatalogue>> {
    let bindings =
        Bindings::parse(super::m01c_collection_fixtures::BINDING.as_bytes()).map_err(debug)?;
    let base = QuestStateCatalogue::empty("content-1").ok_or("content revision")?;
    let callback = serde_json::from_value(serde_json::json!({
        "key": PUMP, "quest": QUEST, "trigger": "use",
        "selector": {
            "position": {"x": 34033, "y": 32000, "floor": -14},
            "native": {"position": {"x": 34033, "y": 32000, "floor": -14},
                "appearance": 27500, "ordinal": 1}
        },
        "lever": null, "reversible": false, "passages": [], "teleport": null,
        "storage": [{"track": TRACK, "minimum": 0, "maximum": 1, "set": 1, "at_least": true}],
        "effects": {"credit_radius": 5}, "offerings": [], "return_on_failure": false,
        "sources": ["crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/dangerous_depth/actions_crude_lava_pump.lua:1-84"]
    }))?;
    Ok(Arc::new(
        bindings
            .attach(&base)
            .map_err(debug)?
            .with_fixture_world_callback(
                QuestTrack {
                    key: TRACK.into(),
                    quest: QUEST.into(),
                    initial: 0,
                    min: 0,
                    max: 1,
                },
                callback,
            )?,
    ))
}

#[test]
fn a_nearby_use_credits_the_bystander_once_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run(async |admin| {
        let h = Harness::create(admin, "nearby_use_credit", true).await?;
        let catalogue = catalogue()?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let fence = super::fixture::fence(1)?;
        // The Use belongs to another player's session.
        let user = GameSessionId::decode(&id(199)).map_err(debug)?;
        assert_ne!(user, fence.game_session_id);
        let used = CommandRef::new(user, CommandId::new(80_001).map_err(debug)?);
        let commit = async |transition: &str, cause| {
            h.root
                .commit_character_quest_transition(
                    &authority,
                    &h.node,
                    fence,
                    QuestTransitionRequest {
                        transition_key: transition.into(),
                        cause,
                    },
                    Arc::clone(&catalogue),
                )
                .await
        };
        assert!(
            commit(PUMP, QuestCause::Use(used)).await.is_err(),
            "another session's Use is no authority of its own"
        );
        let cause = QuestCause::NearbyUse(SourceStepOccurrence::nearby_use(used, PUMP));
        assert!(
            commit("oteryn:quest-collection/m01c/black-knight-key", cause)
                .await
                .is_err(),
            "only a row with a credit radius takes this cause"
        );
        let first = commit(PUMP, cause).await.map_err(debug)?;
        assert!(matches!(first, QuestTransitionOutcome::Committed(_)));
        // The committed credit moved the Character revision; a replay is found before it matters.
        let replay = commit(PUMP, cause).await.map_err(debug)?;
        assert!(matches!(
            replay,
            QuestTransitionOutcome::AlreadyCommitted(_)
        ));
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT r.cause_kind, t.value FROM game_character_quest_receipts r
             JOIN game_character_quest_tracks t USING (character_id)
             WHERE r.transition_key=$1 AND t.track_key=$2",
        )
        .bind(PUMP)
        .bind(TRACK)
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(rows, [("nearby_use".to_owned(), 1)]);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
