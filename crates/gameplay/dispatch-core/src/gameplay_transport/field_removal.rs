//! Core part of `gameplay_transport::field_removal`, moved unchanged from `oteryn-gameplay-dispatch-combat`.

use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::spell_items_abi::SpellGroundTarget;

#[derive(Debug)]
pub struct PendingFieldRemoval {
    pub actor: crate::foundation::ExactActorRef,
    pub fence: CurrentCharacterItemFence,
    pub content: [u8; 32],
    pub target: SpellGroundTarget,
    pub item: [u8; 16],
    pub tool: Option<[u8; 16]>,
    pub command: Option<u64>,
    pub binding: Option<[u8; 32]>,
    pub snow_events: Vec<[u8; 16]>,
}

#[cfg(any(test, feature = "test-support"))]
pub mod faults {
    use std::cell::RefCell;
    use tokio::sync::oneshot;
    pub const REMOVAL: u8 = 0;
    pub const PLAYER: u8 = 1;
    thread_local! {static ARMED:RefCell<Option<(u8,bool,oneshot::Sender<()>)>>=const{RefCell::new(None)};}
    pub fn arm(family: u8, after: bool) -> oneshot::Receiver<()> {
        let (sender, receiver) = oneshot::channel();
        ARMED.with_borrow_mut(|slot| {
            assert!(slot.is_none());
            *slot = Some((family, after, sender));
        });
        receiver
    }
    pub fn take(family: u8, after: bool) -> bool {
        ARMED.with_borrow_mut(|slot| {
            if let Some((_, _, sender)) =
                slot.take_if(|(kind, point, _)| *kind == family && *point == after)
            {
                let _ = sender.send(());
                true
            } else {
                false
            }
        })
    }
}
