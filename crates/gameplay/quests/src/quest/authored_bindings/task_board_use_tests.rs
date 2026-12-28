use super::Bindings;
use crate::quest::task_board::full::{SHOP_OFFERS, TaskBoardAction, TaskBoardShopKind};

#[test]
fn a_purchase_of_a_named_offer_can_complete_a_quest() -> Result<(), String> {
    let offer = |kind| {
        SHOP_OFFERS
            .iter()
            .find(|offer| offer.kind == kind)
            .map(|offer| offer.id)
            .ok_or("shop offer")
    };
    let outfit = offer(TaskBoardShopKind::Outfit)?;
    let parse = |offer: u16| {
        let mut doc: serde_json::Value =
            serde_json::from_slice(include_bytes!("fixtures/task_board_use.json"))
                .map_err(|e| e.to_string())?;
        let stage = &mut doc["quests"][0]["stages"][0];
        stage["completes"] = true.into();
        stage["trigger"]["usage"]["programme"] = serde_json::json!({"purchase":{"offer":offer}});
        Bindings::parse(&serde_json::to_vec(&doc).map_err(|e| e.to_string())?)
    };
    let bindings = parse(outfit)?;
    let super::Trigger::TaskBoardUse { usage } = &bindings.quests[0].stages[0].trigger else {
        return Err("shop stage".into());
    };
    assert!(
        usage
            .programme
            .accepts(&TaskBoardAction::BuyShop { offer: outfit })
    );
    assert!(
        !usage
            .programme
            .accepts(&TaskBoardAction::BuyShop { offer: outfit + 1 })
    );
    assert!(
        !usage
            .programme
            .accepts(&TaskBoardAction::StartWeekly { difficulty: 0 })
    );
    assert!(parse(offer(TaskBoardShopKind::Item)?).is_err());
    assert!(parse(u16::MAX).is_err());
    Ok(())
}

#[test]
fn task_board_use_acceptance_is_source_bound_and_noncompleting() -> Result<(), String> {
    let bindings = Bindings::parse(include_bytes!("fixtures/task_board_use.json"))?;
    let catalogue = bindings
        .attach(&crate::quest::QuestStateCatalogue::empty("board-fixture").ok_or("catalogue")?)?;
    let transition = catalogue
        .transition("oteryn:quest-task-board-use/m01c-fixture")
        .ok_or("transition")?;
    let changes = catalogue
        .evaluate(transition, &Default::default(), 0)
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].after, 1);
    assert!(!catalogue.completes_after(transition, &changes));
    for (field, value) in [
        ("programme", serde_json::json!("query")),
        ("storage", serde_json::json!([])),
        ("sources", serde_json::json!([])),
    ] {
        let mut doc: serde_json::Value =
            serde_json::from_slice(include_bytes!("fixtures/task_board_use.json"))
                .map_err(|e| e.to_string())?;
        doc["quests"][0]["stages"][0]["trigger"]["usage"][field] = value;
        assert!(Bindings::parse(&serde_json::to_vec(&doc).map_err(|e| e.to_string())?).is_err());
    }
    Ok(())
}
