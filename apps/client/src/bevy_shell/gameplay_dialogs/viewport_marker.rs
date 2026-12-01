use super::{HostOwner, TileCoord};

pub(super) struct Target {
    at: (i32, i32, i16),
    binding: u64,
}

impl Target {
    pub(super) fn capture(owner: &HostOwner, tile: TileCoord) -> Option<Self> {
        let play = owner.play.as_ref()?;
        let floor = play.view.satellite_player().2;
        if play.view.gameplay_input_blocked(&play.link)
            || u16::try_from(tile.x).is_err()
            || u16::try_from(tile.y).is_err()
            || !(0..=15).contains(&floor)
        {
            return None;
        }
        Some(Self {
            at: (tile.x, tile.y, floor),
            binding: play.view.minimap_binding_generation(),
        })
    }

    pub(super) fn open_editor(self, owner: &HostOwner) -> bool {
        !owner.modal_active()
            && owner.play.as_ref().is_some_and(|play| {
                !play.view.gameplay_input_blocked(&play.link)
                    && play.view.request_minimap_marker_edit(self.at, self.binding)
            })
    }
}
