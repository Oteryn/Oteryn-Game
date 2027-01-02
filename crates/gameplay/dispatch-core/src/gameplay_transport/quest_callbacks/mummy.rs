//! Core part of `gameplay_transport::quest_callbacks::mummy`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;

#[derive(Clone, Copy)]
pub struct Pending {
    pub scope: crate::foundation::RuntimeScopeRefV1,
    pub epoch: u64,
    pub command: CommandRef,
    pub step: u8,
}
