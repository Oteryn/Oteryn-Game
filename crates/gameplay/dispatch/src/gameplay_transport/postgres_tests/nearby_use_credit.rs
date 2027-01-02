//! One player's committed Use or step credits another player, once, in that player's own receipt.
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

const GATE: &str = "oteryn:quest-callback/nearby-use-fixture/gate";

/// The donor has four symbols; two are enough for one credit.
fn gate() -> serde_json::Value {
    serde_json::json!({
        "key": GATE, "quest": QUEST, "trigger": "step_in",
        "selector": {
            "position": {"x": 32928, "y": 31460, "floor": -7},
            "native": {"position": {"x": 32928, "y": 31460, "floor": -7},
                "appearance": 599, "ordinal": 0}
        },
        "lever": null, "reversible": false, "passages": [], "teleport": null,
        "storage": [{"track": TRACK, "minimum": 0, "maximum": 1, "set": 1, "at_least": true}],
        "effects": {"gathering": {"effect": 11, "stations": [
            {"from": {"x": 32928, "y": 31460, "floor": -7}, "to": {"x": 32951, "y": 31479, "floor": -6}},
            {"from": {"x": 32941, "y": 31510, "floor": -7}, "to": {"x": 32954, "y": 31479, "floor": -6}}
        ]}}, "offerings": [], "return_on_failure": false,
        "sources": ["crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/blood_brothers_quest/movements_unlock_entrace.lua:1-110"]
    })
}

const ROOM: &str = "oteryn:quest-callback/nearby-use-fixture/room";

/// A room of the pushed barrels: its counter goes up by one.
fn room() -> serde_json::Value {
    let mut room = gate();
    room["key"] = serde_json::json!(ROOM);
    room["storage"] = serde_json::json!([
        {"track": TRACK, "minimum": 0, "maximum": 0, "set": 1, "increment": true}]);
    room["effects"] = serde_json::json!({"blast_room": {
        "fuse": PUMP, "to": {"x": 32930, "y": 31465, "floor": -7}}});
    room
}

fn pump() -> serde_json::Value {
    serde_json::json!({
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
    })
}

fn catalogue(row: serde_json::Value) -> TestResult<Arc<QuestStateCatalogue>> {
    let bindings =
        Bindings::parse(super::m01c_collection_fixtures::BINDING.as_bytes()).map_err(debug)?;
    let base = QuestStateCatalogue::empty("content-1").ok_or("content revision")?;
    let callback = serde_json::from_value(row)?;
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
    credited_once("nearby_use_credit", PUMP, pump())
}

#[test]
fn a_gathering_credits_every_player_once_postgres() -> TestResult {
    credited_once("gathering_credit", GATE, gate())
}

#[test]
fn a_blast_counts_its_room_once_postgres() -> TestResult {
    credited_once("blast_room_credit", ROOM, room())
}

fn credited_once(
    schema: &'static str,
    transition: &'static str,
    row: serde_json::Value,
) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let catalogue = catalogue(row)?;
    run(async |admin| {
        let h = Harness::create(admin, schema, true).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let fence = super::fixture::fence(1)?;
        // The command belongs to another player's session.
        let user = GameSessionId::decode(&id(199)).map_err(debug)?;
        assert_ne!(user, fence.game_session_id);
        let used = CommandRef::new(user, CommandId::new(80_001).map_err(debug)?);
        let commit = async |key: &str, cause| {
            h.root
                .commit_character_quest_transition(
                    &authority,
                    &h.node,
                    fence,
                    QuestTransitionRequest {
                        transition_key: key.into(),
                        cause,
                    },
                    Arc::clone(&catalogue),
                )
                .await
        };
        assert!(
            commit(transition, QuestCause::Use(used)).await.is_err(),
            "another session's command is no authority of its own"
        );
        let cause = QuestCause::NearbyUse(SourceStepOccurrence::nearby_use(used, transition));
        assert!(
            commit("oteryn:quest-collection/m01c/black-knight-key", cause)
                .await
                .is_err(),
            "only a row that credits other players takes this cause"
        );
        let first = commit(transition, cause).await.map_err(debug)?;
        assert!(matches!(first, QuestTransitionOutcome::Committed(_)));
        // The committed credit moved the Character revision; a replay is found before it matters.
        let replay = commit(transition, cause).await.map_err(debug)?;
        assert!(matches!(
            replay,
            QuestTransitionOutcome::AlreadyCommitted(_)
        ));
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT r.cause_kind, t.value FROM game_character_quest_receipts r
             JOIN game_character_quest_tracks t USING (character_id)
             WHERE r.transition_key=$1 AND t.track_key=$2",
        )
        .bind(transition)
        .bind(TRACK)
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(rows, [("nearby_use".to_owned(), 1)]);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
