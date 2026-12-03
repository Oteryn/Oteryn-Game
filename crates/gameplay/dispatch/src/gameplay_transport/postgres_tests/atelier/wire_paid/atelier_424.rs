use super::*;

const _: () = assert!(wire::COMMAND_TYPE_ATELIER_MUTATE == 424);

#[test]
fn antidup_wheel_gem_split() -> TestResult {
    antidup::run_case(stringify!(antidup_wheel_gem_split), || {
        scenario_with_cut(Case::SplitDismantle, Some(true))?;
        scenario_with_cut(Case::SplitDismantle, Some(false))
    })
}
