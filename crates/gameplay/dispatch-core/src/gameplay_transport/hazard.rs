//! Core part of `gameplay_transport::hazard`, moved unchanged from `oteryn-gameplay-dispatch`.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HazardDrop {
    PrimalPod,
    PlunderPatriarch,
}

/// One drop of hazard_primal.lua:99-135, drawn at the death and realized by the Channel's
/// next creature think turn.
#[derive(Debug, Clone, Copy)]
pub struct HazardDeathDrop {
    pub drop: HazardDrop,
    pub target: crate::foundation::ExactActorRef,
    /// The dead creature's position, and the position of the player the donor searches near.
    pub at: crate::foundation::MovementLocalPosition,
    pub near: crate::foundation::MovementLocalPosition,
}
