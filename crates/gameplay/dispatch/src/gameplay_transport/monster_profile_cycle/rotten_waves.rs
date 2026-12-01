pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_monsterprof::rotten_waves::{
    RoomWaveStates, has_boss, warm,
};

#[cfg(test)]
tokio::task_local! {
    static WAVE_TEST_SEED: [u8; 32];
}

#[cfg(test)]
pub(in crate::gameplay_transport) async fn with_wave_seed_for_test<T>(
    seed: [u8; 32],
    wave: impl std::future::Future<Output = T>,
) -> T {
    WAVE_TEST_SEED.scope(seed, wave).await
}

#[cfg(test)]
pub(super) fn wave_seed(seed: [u8; 32]) -> [u8; 32] {
    WAVE_TEST_SEED.try_with(|seed| *seed).unwrap_or(seed)
}
