//! Core part of `gameplay_transport::soul_war_callbacks::white`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::super::soul_war_scene as scene;
use super::*;

#[derive(Debug, Default)]
pub struct WhiteTileState {
    pub restores: Vec<scene::SourceGround>,
    pub top_orders: std::collections::BTreeMap<u16, u8>,
    pub damage_targets: Option<Vec<(ExactActorRef, crate::foundation::GameSessionId, bool)>>,
}

impl WhiteTileState {
    pub fn for_room(room: &QualifiedNativeEntryRoom) -> Result<Self, ()> {
        bounds(room)?;
        Ok(Self {
            top_orders: scene::source_top_orders(room)?,
            ..Default::default()
        })
    }
}

pub fn bounds(
    room: &QualifiedNativeEntryRoom,
) -> Result<
    (
        std::ops::RangeInclusive<i32>,
        std::ops::RangeInclusive<i32>,
        i16,
    ),
    (),
> {
    use crate::content::bosses::activity_template::PinnedActivitySourceRoom as Role;
    let (x0, y0, x1, y1, z) = match room.pinned_activity_source_room() {
        Some(Role::GoshnarsMalice) => Ok(SOUL_ROOMS.malice),
        Some(Role::GoshnarsMegalomania) => Ok(realm::MEGALOMANIA_ROOM),
        _ => Err(()),
    }?;
    Ok((x0..=x1, y0..=y1, z))
}
