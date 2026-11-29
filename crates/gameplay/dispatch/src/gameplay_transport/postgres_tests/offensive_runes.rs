use super::rune_use_bridge_fixtures::{Case, OffensiveTarget, run_case};
use super::{TestResult, fixture};

#[test]
fn offensive_rune_use_dispatch_obeys_open_pvp_and_spends_only_on_hit() -> TestResult {
    scenario(OffensiveTarget::Horizontal)
}

#[test]
fn offensive_rune_use_dispatch_refuses_six_tiles_north() -> TestResult {
    scenario(OffensiveTarget::Vertical)
}

#[test]
fn offensive_rune_use_dispatch_hits_the_top_visible_actor() -> TestResult {
    scenario(OffensiveTarget::Stack)
}

#[test]
fn offensive_rune_use_dispatch_skips_the_hidden_top_player() -> TestResult {
    scenario(OffensiveTarget::HiddenStack)
}

#[test]
fn offensive_rune_use_dispatch_bare_use_does_not_hit_a_stacked_creature() -> TestResult {
    scenario(OffensiveTarget::Bare)
}

fn scenario(target: OffensiveTarget) -> TestResult {
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            fixture::run(async move |admin| run_case(admin, Case::StalagmitePlayer(target)).await)
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "offensive rune dispatch thread panicked")??;
    Ok(())
}
