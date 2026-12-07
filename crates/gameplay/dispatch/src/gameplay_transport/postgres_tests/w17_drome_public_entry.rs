//! Exercise the public Drome command and its ordinary owner tick.
use super::{
    TestResult,
    reaudit_arena_lifecycle_fixtures::{Physical, physical_context},
};

#[test]
fn w17_drome_postgres_public_wave_presents_native_opponents() -> TestResult {
    public_wave(Physical::PublicNativeWave)
}

#[test]
fn w17_drome_postgres_native_opponents_execute_scaled_attacks() -> TestResult {
    public_wave(Physical::PublicNativeCombat)
}

fn public_wave(case: Physical) -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || physical_context(10, false, false, case).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "Public Drome entry scenario panicked")??;
    eprintln!("W17_DROME_NATIVE_OPPONENTS_POSTGRES_CASE_COMPLETED");
    Ok(())
}
