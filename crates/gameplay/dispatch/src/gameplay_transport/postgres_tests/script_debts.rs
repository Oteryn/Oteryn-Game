//! A quest credit that is still owed when the player logs out is paid before the session ends,
//! and a payment whose answer was lost is found again. The credit of a room that blew up is
//! owed in the same way.
use super::fixture::{Harness, debug};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async as run;
use super::script_debt_fixtures::{QUEST, ROW, TRACK, catalogue, paid, pump};
use super::{Dependencies, TestResult, maintain_ready, prepare_current_session, reset, track};
use crate::durability::with_single_stalled_commit_response;
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::connection::LogoutReply;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::logout::LogoutResult;

const ROOM: &str = "oteryn:quest-callback/script-debt-fixture/room";

/// A room of the pushed barrels: a blast in it counts its track up by one.
fn room() -> serde_json::Value {
    serde_json::json!({
        "key": ROOM, "quest": QUEST, "trigger": "step_in",
        "selector": {
            "position": {"x": 32928, "y": 31460, "floor": -7},
            "native": {"position": {"x": 32928, "y": 31460, "floor": -7},
                "appearance": 599, "ordinal": 0}
        },
        "lever": null, "reversible": false, "passages": [], "teleport": null,
        "storage": [
            {"track": TRACK, "minimum": 0, "maximum": 0, "set": 1, "increment": true}],
        "effects": {"blast_room": {
            "fuse": ROW, "to": {"x": 32930, "y": 31465, "floor": -7}}},
        "offerings": [], "return_on_failure": false,
        "sources": ["crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/dangerous_depth/actions_lever_barrel.lua:1-134"]
    })
}

#[test]
fn a_credit_owed_at_logout_is_paid_first_postgres() -> TestResult {
    logout_pays_once("script_debt_logout", ROW, false)
}

#[test]
fn a_credit_with_a_lost_answer_is_paid_once_postgres() -> TestResult {
    logout_pays_once("script_debt_replay", ROW, true)
}

#[test]
fn a_blast_owed_at_logout_counts_first_postgres() -> TestResult {
    logout_pays_once("blast_debt_logout", ROOM, false)
}

#[test]
fn a_blast_with_a_lost_answer_counts_once_postgres() -> TestResult {
    logout_pays_once("blast_debt_replay", ROOM, true)
}

fn logout_pays_once(schema: &'static str, row: &'static str, answer_lost: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let catalogue = catalogue(if row == ROOM { room() } else { pump() })?;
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

        let player = (deps.actor, session);
        if row == ROOM {
            let at = |x, y| Position { x, y, floor: -7 };
            owner.owe_blast_for_test(player, command, (ROW, at(32_931, 31_462)));
            assert_eq!(owner.open_script_debts(), 0, "it blew up outside the room");
            owner.owe_blast_for_test(player, command, (ROW, at(32_929, 31_462)));
        } else {
            owner.owe_credit_for_test(player, command, row);
        }
        if answer_lost {
            // The fence is the first commit, the Character's revision the second, the credit the
            // third.
            let ((), lost) =
                with_single_stalled_commit_response(2, owner.pay_due_script_debts()).await;
            assert!(lost, "the credit reached COMMIT");
            assert_eq!(paid(&h, row).await?, (1, Some(1)));
            maintain_ready(owner.root).await?;
        } else {
            assert_eq!(paid(&h, row).await?, (0, None));
        }
        assert_eq!(owner.open_script_debts(), 1, "no answer, so it is owed");

        assert_eq!(
            owner.logout_session(deps.admitted).await,
            LogoutReply::Result(LogoutResult::Accepted)
        );
        assert_eq!(paid(&h, row).await?, (1, Some(1)), "paid once");
        assert_eq!(owner.open_script_debts(), 0);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
