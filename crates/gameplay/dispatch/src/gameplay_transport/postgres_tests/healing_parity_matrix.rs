//! Healing rune targeting through real native USE admission.
use super::TestResult;
use super::fixture::run;
use super::item_look_fixtures::large_stack;
use super::rune_use_bridge_fixtures::{Case, run_case};

#[test]
fn healing_parity_matrix_rune_3152_rejects_own_summon_without_spending() -> TestResult {
    large_stack(|| {
        run(async |admin| {
            run_case(admin, Case::HealingOwnSummon("oteryn:item.tibia.i3152")).await?;
            eprintln!("PG_EXECUTED rune_3152 TargetIllegal with unchanged summon health and charges");
            Ok(())
        })
    })
}

#[test]
fn healing_parity_matrix_rune_3160_rejects_own_summon_without_spending() -> TestResult {
    large_stack(|| {
        run(async |admin| {
            run_case(admin, Case::HealingOwnSummon("oteryn:item.tibia.i3160")).await?;
            eprintln!("PG_EXECUTED rune_3160 TargetIllegal with unchanged summon health and charges");
            Ok(())
        })
    })
}
