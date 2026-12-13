use super::TestResult;
use super::assassin_erayo_fixtures::NAME;
use super::quest_world_callbacks_fixtures::{callback, scenario};

#[test]
fn assassin_erayo_step_accepts_carried_ring() -> TestResult {
    run("ring")
}

#[test]
fn assassin_erayo_step_accepts_live_invisible() -> TestResult {
    run("invisible")
}

#[test]
fn assassin_erayo_step_relocates_without_either_requirement() -> TestResult {
    run("neither")
}

#[test]
fn assassin_erayo_step_relocates_after_invisible_expires() -> TestResult {
    run("expired")
}

fn run(variant: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            let case = || -> TestResult {
                let gate = callback(NAME)?;
                scenario(
                    &format!("{NAME}#{variant}"),
                    gate.selector.native.ok_or("Erayo stair selector")?.position,
                    false,
                )
            };
            case().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Erayo PostgreSQL fixture panicked")??;
    Ok(())
}
