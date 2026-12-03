use super::*;

const _: () = assert!(oteryn_protocol_oteryn::npc_service::COMMAND_TYPE_NPC_TRADE_INTENT == 8);

#[test]
fn antidup_npc_buy() -> TestResult {
    antidup::run_case(stringify!(antidup_npc_buy), || {
        scenario_with_cut(ShopScenario::PackedBuy, Some(true))?;
        scenario_with_cut(ShopScenario::PackedBuy, Some(false))
    })
}
