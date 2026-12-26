//! Core part of `gameplay_transport::primal_menace`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::foundation::ExactActorRef;
use crate::foundation::RuntimeScopeRefV1;
use oteryn_gameplay_encounters::bosses::hazard_primal::primal_menace_think::PrimalMenaceEffect;
use oteryn_gameplay_encounters::bosses::hazard_primal::primal_menace_think::PrimalMenaceThinkOwner;
use std::sync::Mutex;
use std::sync::atomic::AtomicU64;

#[derive(Default)]
pub struct PrimalMenace {
    // A leaf lock, taken only under this exact runtime owner. Exact actor refs
    // include scope/generation: another Instance or a reused slot inherits nothing.
    pub live: Mutex<Vec<(ExactActorRef, Fight)>>,
    pub next_tick_ms: AtomicU64,
    pub qualification: Mutex<Option<Qualification>>,
}

pub struct Qualification {
    pub scope: RuntimeScopeRefV1,
    pub generation: u64,
    pub digest: [u8; 32],
    pub ready: bool,
}

#[derive(Default)]
pub struct Fight {
    pub think: PrimalMenaceThinkOwner,
    pub draw: u64,
    pub next_beast: u64,
    pub beasts: Vec<(u64, ExactActorRef)>,
    pub pending: Vec<PrimalMenaceEffect>,
}
