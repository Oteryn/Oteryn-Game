use super::*;

const _: () = assert!(oteryn_protocol_oteryn::item_view::COMMAND_TYPE_ITEM_MOVE_INTENT == 9);

#[test]
fn antidup_move() -> TestResult {
    antidup::run_case(stringify!(antidup_move), || {
        scenario(Mode::InterruptedMove)?;
        scenario(Mode::RelogMove)
    })
}
