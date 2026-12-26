//! Core part of `gameplay_transport::use_admission`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::item_use::ItemUseInventory;
use std::cell::RefCell;
use std::future::Future;
use std::sync::Arc;

/// The command that no carried owner had answered when its attempt began.
#[derive(Clone, Copy)]
pub struct FreshUse {
    pub command: u64,
    pub torch: bool,
}

#[derive(Default)]
pub struct Attempt {
    pub inventory: Option<(CurrentCharacterItemFence, Arc<ItemUseInventory>)>,
    pub fresh: Option<FreshUse>,
}

tokio::task_local! {
    pub static ATTEMPT: RefCell<Attempt>;
}

/// Every attempt of a command starts without any knowledge.
pub(super) fn with_use_attempt<F: Future>(future: F) -> impl Future<Output = F::Output> {
    ATTEMPT.scope(RefCell::default(), future)
}
