use super::*;

const _: () = assert!(oteryn_protocol_oteryn::npc_shop::COMMAND_TYPE_NPC_SHOP == 97);

#[test]
fn antidup_npc_sell() -> TestResult {
    antidup::run_case(stringify!(antidup_npc_sell), || {
        scenario_with_cut(ShopScenario::Sell, Some(true))?;
        scenario_with_cut(ShopScenario::Sell, Some(false))
    })
}
