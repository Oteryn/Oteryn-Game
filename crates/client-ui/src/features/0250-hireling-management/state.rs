use super::wire;
use oteryn_client_runtime::npc_shop::EntityRef;
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Panel {
    pub selected: bool,
    pub open: bool,
    pub entries: Vec<wire::Entry>,
    pub identity: Option<[u8; 16]>,
    pub pending: Option<wire::Request>,
    pub projection_target: Option<EntityRef>,
    pub feedback: Option<&'static str>,
}
#[derive(Debug, Clone, Copy)]
pub enum Intent {
    List,
    SelectNpc(EntityRef),
    Return,
    ReturnToLamp { hireling: [u8; 16] },
    Outfit { look_type: u16, colors: [u8; 4] },
}
