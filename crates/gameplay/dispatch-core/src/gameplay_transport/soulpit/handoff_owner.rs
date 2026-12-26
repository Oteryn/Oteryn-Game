//! Core part of `gameplay_transport::soulpit::handoff_owner`, moved unchanged from `oteryn-gameplay-dispatch`.

pub struct NativeSoulpitHandoff;

/// What the source fixtures drive on the shared owner; the admission of the dispatch crate has it.
#[cfg(any(test, feature = "test-support"))]
#[allow(async_fn_in_trait)]
pub trait SoulpitFixtureDrive {
    type Wake;
    type Failure;
    async fn drive_soulpit(
        &self,
        owner: &NativeSoulpitHandoff,
        now_micros: u64,
        global_tick: bool,
    ) -> Result<Self::Wake, Self::Failure>;
}

#[cfg(any(test, feature = "test-support"))]
impl NativeSoulpitHandoff {
    pub async fn drive_soulpit<A: SoulpitFixtureDrive>(
        &self,
        admission: &A,
        now_micros: u64,
        global_tick: bool,
    ) -> Result<A::Wake, A::Failure> {
        admission.drive_soulpit(self, now_micros, global_tick).await
    }
}
