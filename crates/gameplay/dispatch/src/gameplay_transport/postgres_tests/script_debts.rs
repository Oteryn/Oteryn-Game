//! A quest credit that is still owed when the player logs out is paid before the session ends,
//! and a payment whose answer was lost is found again.
use super::fixture::{Harness, debug};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async as run;
use super::{Dependencies, TestResult, maintain_ready, prepare_current_session, reset, track};
use crate::durability::with_single_stalled_commit_response;
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::connection::LogoutReply;
use oteryn_gameplay_quests::quest::{QuestStateCatalogue, QuestTrack, authored_bindings::Bindings};
use oteryn_protocol_oteryn::logout::LogoutResult;
use std::sync::Arc;

const QUEST: &str = "oteryn:quest.script_debt_fixture";
const TRACK: &str = "oteryn:quest-progress/script-debt-fixture/pump";
const ROW: &str = "oteryn:quest-callback/script-debt-fixture/pump";

fn catalogue() -> TestResult<Arc<QuestStateCatalogue>> {
    let row = serde_json::json!({
        "key": ROW, "quest": QUEST, "trigger": "use",
        "selector": {
            "position": {"x": 34033, "y": 32000, "floor": -14},
            "native": {"position": {"x": 34033, "y": 32000, "floor": -14},
                "appearance": 27500, "ordinal": 1}
        },
        "lever": null, "reversible": false, "passages": [], "teleport": null,
        "storage": [{"track": TRACK, "minimum": 0, "maximum": 1, "set": 1, "at_least": true}],
        "effects": {"credit_radius": 5}, "offerings": [], "return_on_failure": false,
        "sources": ["crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/dangerous_depth/actions_crude_lava_pump.lua:1-84"]
    });
    let bindings =
        Bindings::parse(super::m01c_collection_fixtures::BINDING.as_bytes()).map_err(debug)?;
    let base = QuestStateCatalogue::empty("content-1").ok_or("content revision")?;
    let track = QuestTrack {
        key: TRACK.into(),
        quest: QUEST.into(),
        initial: 0,
        min: 0,
        max: 1,
    };
    Ok(Arc::new(
        bindings
            .attach(&base)
            .map_err(debug)?
            .with_fixture_world_callback(track, serde_json::from_value(row)?)?,
    ))
}

/// The receipts of the row, and the value of its track.
async fn paid(h: &Harness) -> TestResult<(i64, Option<i64>)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$1),
                (SELECT value FROM game_character_quest_tracks WHERE track_key=$2)",
    )
    .bind(ROW)
    .bind(TRACK)
    .fetch_one(&h.pool)
    .await?)
}

#[test]
fn a_credit_owed_at_logout_is_paid_first_postgres() -> TestResult {
    logout_pays_once("script_debt_logout", false)
}

#[test]
fn a_credit_with_a_lost_answer_is_paid_once_postgres() -> TestResult {
    logout_pays_once("script_debt_replay", true)
}

fn logout_pays_once(schema: &'static str, answer_lost: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let catalogue = catalogue()?;
    run(async move |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, schema, true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let mut owner = deps.owner(&h, &authority);
        owner.quest_catalogue = Some(catalogue);
        deps.initialize(&owner).await;
        deps.bind_current_lease(&owner).await?;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        track(&owner, &deps)?;
        let session = deps.admitted.game_session_id;
        let command = CommandRef::new(session, CommandId::new(80_001).map_err(debug)?);

        owner.owe_credit_for_test((deps.actor, session), command, ROW);
        if answer_lost {
            // The read of the fence is the first commit, the credit the second.
            let ((), lost) =
                with_single_stalled_commit_response(1, owner.pay_due_script_debts()).await;
            assert!(lost, "the credit reached COMMIT");
            assert_eq!(paid(&h).await?, (1, Some(1)));
            maintain_ready(owner.root).await?;
        } else {
            assert_eq!(paid(&h).await?, (0, None));
        }
        assert_eq!(owner.open_script_debts(), 1, "no answer, so it is owed");

        assert_eq!(
            owner.logout_session(deps.admitted).await,
            LogoutReply::Result(LogoutResult::Accepted)
        );
        assert_eq!(paid(&h).await?, (1, Some(1)), "paid once");
        assert_eq!(owner.open_script_debts(), 0);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
