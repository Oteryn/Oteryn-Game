use super::{recovery_can_complete, settled_keys};
use crate::durability::task_board::{TaskBoardRefusal, proves_quest_step};
use oteryn_gameplay_quests::quest::authored_bindings::Bindings;
use oteryn_gameplay_quests::quest::task_board::full::{
    TaskBoardAction, TaskBoardRefusal as RuleRefusal,
};
use std::collections::BTreeMap;

const TRACK: &str = "oteryn:quest-progress/board-fixture";
const KEY: &str = "oteryn:quest-task-board-use/board-fixture";

#[test]
fn failed_quest_entry_keeps_task_board_recovery_pending() {
    assert!(!recovery_can_complete(false));
    assert!(recovery_can_complete(true));
}

#[test]
fn a_step_is_settled_by_its_own_action_at_its_own_stage() -> Result<(), String> {
    let document = serde_json::json!({"schema":1,"quests":[{
        "quest":"oteryn:quest.board_fixture","recipe_sha256":"1".repeat(64),
        "sources":["engine fixture"],
        "tracks":[{"key":TRACK,"initial":0,"minimum":0,"maximum":1}],
        "stages":[{"key":"board","completes":false,"trigger":{"kind":"task_board_use","usage":{
            "key":KEY,"programme":"weekly","sources":["engine fixture"],
            "storage":[{"track":TRACK,"minimum":0,"maximum":0,"set":1}]}}}]}]});
    let bindings = Bindings::parse(&serde_json::to_vec(&document).map_err(|e| e.to_string())?)?;
    let settled = |action: &TaskBoardAction, held: &[(&str, i64)]| {
        let held: BTreeMap<_, _> = held.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect();
        settled_keys(&bindings, action, &held, |key| (key == TRACK).then_some(0))
    };
    let weekly = TaskBoardAction::StartWeekly { difficulty: 0 };
    assert_eq!(settled(&weekly, &[]), [KEY]);
    assert!(settled(&weekly, &[(TRACK, 1)]).is_empty());
    assert!(settled(&TaskBoardAction::BuyShop { offer: 1 }, &[]).is_empty());
    Ok(())
}

#[test]
fn only_an_accepted_programme_or_an_owned_offer_proves_a_step() {
    let weekly = TaskBoardAction::StartWeekly { difficulty: 0 };
    let buy = TaskBoardAction::BuyShop { offer: 1 };
    let owned = TaskBoardRefusal::Rule(RuleRefusal::AlreadyPurchased);
    let poor = TaskBoardRefusal::Rule(RuleRefusal::InsufficientResources);
    assert!(proves_quest_step(&weekly, None));
    assert!(proves_quest_step(&buy, None));
    assert!(proves_quest_step(&buy, Some(&owned)));
    assert!(!proves_quest_step(&buy, Some(&poor)));
    assert!(!proves_quest_step(&weekly, Some(&owned)));
    assert!(!proves_quest_step(&TaskBoardAction::Query, None));
}
