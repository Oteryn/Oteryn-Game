use super::*;

const _: () = assert!(wire::COMMAND_TYPE_STORE_PURCHASE == 185);

#[test]
fn antidup_store_delivery() -> TestResult {
    antidup::run_case(stringify!(antidup_store_delivery), || {
        scenario_with_answer(Case::AntidupInterrupted)?;
        scenario_with_answer(Case::AntidupRelog)
    })
}
