use super::*;

const _: () = assert!(oteryn_protocol_oteryn::player_trade::COMMAND_TYPE_PLAYER_TRADE_INTENT == 78);

#[test]
fn antidup_trade() -> TestResult {
    // The trade driver can hold two real serving futures at once.
    antidup::run_case_with_stack(stringify!(antidup_trade), 256 << 20, || {
        run_antidup_trade(true)?;
        run_antidup_trade(false)
    })
}
