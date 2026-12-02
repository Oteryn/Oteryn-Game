use super::*;

const _: () = assert!(oteryn_protocol_oteryn::player_trade::COMMAND_TYPE_PLAYER_TRADE_INTENT == 78);

#[test]
fn antidup_trade() -> TestResult {
    antidup::run_case(stringify!(antidup_trade), || {
        run_antidup_trade(true)?;
        run_antidup_trade(false)
    })
}
