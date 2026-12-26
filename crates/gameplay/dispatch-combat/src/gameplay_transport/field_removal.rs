//! Retain a completed physical entry while its Ground retirement is uncertain.

use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::spell_items_abi::SpellGroundTarget;
#[cfg(any(test, feature = "test-support"))]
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
}

/// Multi-tools retain machete use alongside their primary terrain action.
pub fn is_machete(key: &str) -> bool {
    // Crystal 201189f8 data/scripts/actions/tools/{squeezing_gear_of_girlpower,
    // whacking_driller_of_fate}.lua fall through scythe/crowbar to onUseMachete.
    matches!(
        oteryn_gameplay_world::terrain_tools::TerrainTool::from_production_key(key),
        Some(oteryn_gameplay_world::terrain_tools::TerrainTool::Machete)
    ) || is_agent_tool(key)
}

pub fn is_agent_tool(key: &str) -> bool {
    matches!(
        key,
        "oteryn:item.tibia.i9594" | "oteryn:item.tibia.i9596" | "oteryn:item.tibia.i9598"
    )
}

pub enum FieldUse {
    Declined,
    OutOfReach,
    Refused,
    Removed,
    Jam,
}

pub fn park(removal: PendingFieldRemoval) -> Box<dyn std::any::Any + Send> {
    Box::new(
        crate::gameplay_transport::actor_spell::native_combat_cast::UnresolvedSpellCommit::FieldRemoval(Box::new(
            removal,
        )),
    )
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
