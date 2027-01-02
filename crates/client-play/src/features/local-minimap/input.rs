use crate::play::PlayView;
use oteryn_client_ui::minimap::{COLUMNS, ROWS, TILE_PX};

/// The longest way in tiles that a minimap click walks; OTClient `uiminimap.lua:289`.
const WALK_RANGE: i64 = 250;
/// The pixels of the red cross of a mark that the server keeps for the player.
pub(crate) const PERSONAL_MARK: [[i32; 2]; 5] = [[0, 0], [2, 0], [1, 1], [0, 2], [2, 2]];

/// A mark by its picture and the first pixel of its place on the drawn map.
#[cfg(bevy_shell)]
type PlacedMark = (u8, [i32; 2]);

impl PlayView {
    /// Intentionally captures every click in the overlay rectangle before world selection.
    /// C24 owns negotiation and dispatch.
    pub fn minimap_click(&mut self, x: f64, y: f64) -> bool {
        if !self.live_map || !self.preferences().panel_visible("minimap") {
            return false;
        }
        // Even an unrepresentable goal at the world edge belongs to the overlay.
        if !(0.0..f64::from(COLUMNS * TILE_PX)).contains(&x)
            || !(0.0..f64::from(ROWS * TILE_PX)).contains(&y)
        {
            return false;
        }
        if let Some(goal) = self.minimap_position(x as i32, y as i32) {
            self.map_walk(goal);
        }
        true
    }

    /// Walks to a tile or mark clicked on a map, which must be near enough and on this floor.
    pub fn map_walk(&mut self, (x, y, floor): (i32, i32, i16)) {
        if self.out_of_walk_range(x, y) {
            super::state::lock(&self.minimap).feedback = tr!("Destination is out of range.").into();
        } else if floor != self.floor {
            super::state::lock(&self.minimap).feedback = tr!("There is no way.").into();
        } else {
            let tile = oteryn_renderer::TileCoord::new(x, y);
            if tile != self.own {
                self.walk_to(tile);
            }
        }
    }

    fn out_of_walk_range(&self, x: i32, y: i32) -> bool {
        let dx = i64::from(x) - i64::from(self.own.x);
        let dy = i64::from(y) - i64::from(self.own.y);
        dx * dx + dy * dy > WALK_RANGE * WALK_RANGE
    }
}

#[cfg(bevy_shell)]
pub struct MinimapSaves(super::state::SharedMinimap);

#[cfg(bevy_shell)]
impl MinimapSaves {
    pub fn poll(&self) -> bool {
        super::state::lock(&self.0).flush_background()
    }
}

impl PlayView {
    /// Route a native screen click through the overlay before selecting the world beneath it.
    pub fn click_screen(&mut self, x: f64, y: f64) -> Result<(), oteryn_renderer::BatchError> {
        if self.minimap_click(x, y) {
            return Ok(());
        }
        if let Some(tile) = self.click_tile(x, y) {
            self.click(tile)?;
        }
        Ok(())
    }
}

impl PlayView {
    #[cfg(bevy_shell)]
    pub fn enable_background_minimap_save(&mut self) {
        super::state::lock(&self.minimap).enable_background_save();
    }

    #[cfg(bevy_shell)]
    pub fn poll_background_minimap_save(&mut self) -> Option<std::io::Result<()>> {
        let (loaded, imported, exported) = {
            let mut map = super::state::lock(&self.minimap);
            (
                map.poll_background_save(),
                map.poll_background_import(),
                map.poll_background_export(),
            )
        };
        if loaded || imported.as_ref().is_some_and(Result::is_ok) {
            let rebuilt = self.rebuild().map_err(std::io::Error::other);
            if imported.is_some() {
                return Some(rebuilt);
            }
        }
        imported.or(exported)
    }

    #[cfg(bevy_shell)]
    pub fn minimap_saves(&self) -> MinimapSaves {
        MinimapSaves(self.minimap.clone())
    }

    #[cfg(bevy_shell)]
    pub fn minimap_binding_generation(&self) -> u64 {
        super::state::lock(&self.minimap).binding_generation
    }

    pub fn bind_minimap_world(&mut self, world: &str) {
        super::state::lock(&self.minimap).bind_world(world);
    }
    pub fn minimap_input(&mut self, events: &[oteryn_input_actions::NormalizedInputEvent]) -> bool {
        // Both keys open the one marker editor, on the mark at the player's position.
        if !oteryn_client_ui::minimap::create_mark_key(events)
            && !oteryn_client_ui::minimap::editor_key(events)
        {
            return false;
        }
        let own = (self.own.x, self.own.y, self.floor);
        super::state::lock(&self.minimap).request_marker_edit(own);
        true
    }
}

#[cfg(bevy_shell)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AtlasFlagIcon {
    Local(u8),
    Quest,
    Personal,
}

#[cfg(bevy_shell)]
pub(crate) type AtlasFlag = (u16, u16, AtlasFlagIcon, String);

impl PlayView {
    #[cfg(bevy_shell)]
    pub fn atlas_flags(&self, bounds: [u16; 4], floor: i8) -> Vec<AtlasFlag> {
        let map = super::state::lock(&self.minimap);
        let mut flags = Vec::new();
        let [left, top, right, bottom] = bounds.map(i32::from);
        let mut add = |x: i32, y: i32, z: i16, icon: AtlasFlagIcon, label: &str| {
            if z == i16::from(floor) && (left..=right).contains(&x) && (top..=bottom).contains(&y) {
                flags.push((x as u16, y as u16, icon, label.to_owned()));
            }
        };
        for m in &map.markers {
            add(m.x, m.y, m.floor, AtlasFlagIcon::Local(m.color), &m.label);
        }
        for m in &map.quest_marks.0 {
            add(
                i32::from(m.x),
                i32::from(m.y),
                i16::from(m.floor),
                AtlasFlagIcon::Personal,
                &m.text,
            );
        }
        let personal: std::collections::BTreeSet<_> = map
            .quest_marks
            .0
            .iter()
            .map(|m| (i32::from(m.x), i32::from(m.y), i16::from(m.floor)))
            .collect();
        for m in &map.quest_markers {
            if !personal.contains(&(m.x, m.y, m.floor)) {
                add(m.x, m.y, m.floor, AtlasFlagIcon::Quest, &m.label);
            }
        }
        flags
    }
    /// Current player position for a separately navigable overview.
    pub fn satellite_player(&self) -> (i32, i32, i16) {
        (self.own.x, self.own.y, self.floor)
    }
    /// The player's marks and the player on the shown floor of the minimap, each by the first
    /// pixel of its icon of 4 pixels on the drawn map.
    #[cfg(bevy_shell)]
    pub fn minimap_icons(&self) -> (Vec<PlacedMark>, Option<[i32; 2]>) {
        let map = super::state::lock(&self.minimap);
        let marks = map
            .projected_markers()
            .map(|(marker, at)| (marker.color, at))
            .collect();
        let (x, y, floor) = self.satellite_player();
        let own = (map.floor == floor).then(|| map.icon_pixel(x, y));
        (marks, own)
    }
    /// Read local exploration and markers without changing sidebar navigation.
    pub fn satellite_map<R>(
        &self,
        read: impl FnOnce(
            &std::collections::BTreeMap<(i16, i32, i32), u8>,
            &[super::state::Marker],
        ) -> R,
    ) -> R {
        let map = super::state::lock(&self.minimap);
        read(&map.cells, &map.markers)
    }
}

impl PlayView {
    /// Local camera only; navigation never queues a movement command.
    pub fn navigate_minimap(
        &mut self,
        action: super::view::MinimapNavigation,
    ) -> Result<(), oteryn_renderer::BatchError> {
        use super::view::MinimapNavigation as Nav;
        use oteryn_client_ui::minimap;
        {
            let mut map = super::state::lock(&self.minimap);
            match action {
                Nav::Pan(x, y) => map.pan(x, y),
                Nav::Shift(x, y) => map.shift(x, y),
                Nav::Centre => {
                    map.tracking = true;
                    map.follow(self.own.x, self.own.y, self.floor);
                }
                Nav::ZoomIn => map.zoom = minimap::zoom_in(map.zoom),
                Nav::ZoomOut => map.zoom = minimap::zoom_out(map.zoom),
                Nav::FloorUp => {
                    map.tracking = false;
                    map.floor = minimap::floor_up(map.floor);
                }
                Nav::FloorDown => {
                    map.tracking = false;
                    map.floor = minimap::floor_down(map.floor);
                }
            }
        }
        self.rebuild()
    }
    /// The size of the tiles that the player chose in an earlier session.
    #[cfg(bevy_shell)]
    pub fn set_minimap_zoom(&mut self, zoom: i32) -> Result<(), oteryn_renderer::BatchError> {
        let before = std::mem::replace(&mut super::state::lock(&self.minimap).zoom, zoom);
        if before == zoom {
            return Ok(());
        }
        self.rebuild()
    }
    /// The minimap does not follow the player's steps while the mouse drags it.
    #[cfg(bevy_shell)]
    pub fn set_minimap_dragging(&mut self, dragging: bool) {
        super::state::lock(&self.minimap).dragging = dragging;
    }
    /// Camera coordinates, floor, zoom, and player-follow mode.
    pub fn minimap_camera(&self) -> (i32, i32, i16, i32, bool) {
        let map = super::state::lock(&self.minimap);
        (map.x, map.y, map.floor, map.zoom, map.tracking)
    }
}

impl PlayView {
    #[cfg(bevy_shell)]
    pub fn minimap_marker_edit_binding(&self, at: (i32, i32, i16)) -> Option<u64> {
        let map = super::state::lock(&self.minimap);
        (!map.only_quest_marker(at)).then_some(map.binding_generation)
    }

    #[cfg(bevy_shell)]
    pub fn request_minimap_marker_edit(&self, at: (i32, i32, i16), binding: u64) -> bool {
        let mut map = super::state::lock(&self.minimap);
        if map.binding_generation != binding || map.only_quest_marker(at) {
            return false;
        }
        map.pending_edit = Some(at);
        true
    }

    #[cfg(bevy_shell)]
    pub fn take_minimap_marker_edit(&self) -> Option<(i32, i32, i16)> {
        super::state::lock(&self.minimap).pending_edit.take()
    }
    #[cfg(bevy_shell)]
    pub fn take_minimap_feedback(&self) -> String {
        std::mem::take(&mut super::state::lock(&self.minimap).feedback)
    }

    #[cfg(bevy_shell)]
    pub fn remove_minimap_marker(&mut self, at: (i32, i32, i16)) -> std::io::Result<()> {
        let removed = super::state::lock(&self.minimap).remove_marker(at.0, at.1, at.2);
        removed
            .and_then(|()| self.rebuild().map_err(std::io::Error::other))
            .inspect_err(|error| {
                super::state::lock(&self.minimap).feedback = format!("Map mark: {error}");
            })
    }

    /// The description of the mark drawn at this pixel of the minimap.
    #[cfg(bevy_shell)]
    pub fn minimap_mark_label(&self, x: i32, y: i32) -> Option<String> {
        let map = super::state::lock(&self.minimap);
        self.minimap_mark(&map, [x, y])
            .map(|(_, label)| label.to_owned())
    }

    /// The place that a click on this pixel means: the tile of the mark drawn there, else the
    /// tile under the pointer. A mark covers many tiles of a map that is zoomed out. The own
    /// marks have a shape, and a click between its pixels passes through.
    pub fn minimap_position(&self, x: i32, y: i32) -> Option<(i32, i32, i16)> {
        let map = super::state::lock(&self.minimap);
        self.minimap_mark(&map, [x, y])
            .map(|(at, _)| at)
            .or_else(|| self.own_cross(&map, [x, y]))
            .or_else(|| map.position(x, y))
    }

    /// The own tile when the pixel is on the cross of the player. The cross covers many tiles
    /// of a map that is zoomed out, as a mark does.
    fn own_cross(&self, map: &super::state::Minimap, [x, y]: [i32; 2]) -> Option<(i32, i32, i16)> {
        let [left, top] = map.icon_pixel(self.own.x, self.own.y);
        let (dx, dy) = (x - left, y - top);
        let on_cross = ((-1..5).contains(&dx) && (1..3).contains(&dy))
            || ((1..3).contains(&dx) && (-1..5).contains(&dy));
        (map.zoom > 1 && map.floor == self.floor && on_cross)
            .then_some((self.own.x, self.own.y, self.floor))
    }

    /// The tile and the description of the mark drawn at this pixel. The tooltip, the menu and
    /// the walk all take this one mark.
    fn minimap_mark<'a>(
        &'a self,
        map: &'a super::state::Minimap,
        [x, y]: [i32; 2],
    ) -> Option<((i32, i32, i16), &'a str)> {
        let pixel = TILE_PX as i32;
        let inside = |[left, top]: [i32; 2]| {
            (left..left + pixel).contains(&x) && (top..top + pixel).contains(&y)
        };
        let shown = |at: &(i32, i32, i16)| {
            at.2 == map.floor && map.whole_icon(at.0, at.1).is_some_and(inside)
        };
        let marks = &map.quest_marks.0;
        let personal = move || {
            marks.iter().rev().map(|mark| {
                let at: (i32, i32, i16) = (mark.x.into(), mark.y.into(), mark.floor.into());
                (at, mark.text.as_str())
            })
        };
        // The marks in the order they lie on each other, the last drawn first.
        personal()
            .find(|(at, _)| {
                at.2 == map.floor
                    && map
                        .whole_icon(at.0, at.1)
                        .is_some_and(|[left, top]| PERSONAL_MARK.contains(&[x - left, y - top]))
            })
            .or_else(|| {
                map.marker_at_pixel(x, y)
                    .map(|mark| ((mark.x, mark.y, mark.floor), mark.label.as_str()))
            })
            .or_else(|| personal().find(|(at, _)| shown(at)))
            .or_else(|| {
                map.quest_markers
                    .iter()
                    .rev()
                    .map(|mark| ((mark.x, mark.y, mark.floor), mark.label.as_str()))
                    .find(|(at, _)| shown(at))
            })
            .or_else(|| {
                self.scene
                    .minimap_memory
                    .marks
                    .iter()
                    .rev()
                    .map(|mark| ((mark.x, mark.y, mark.floor), mark.label.as_str()))
                    .find(|(at, _)| shown(at))
            })
    }

    #[cfg(bevy_shell)]
    pub fn remembered_minimap_mark(
        &self,
        at: (i32, i32, i16),
    ) -> Option<&super::view::MinimapMark> {
        self.scene
            .minimap_memory
            .marks
            .iter()
            .find(|mark| (mark.x, mark.y, mark.floor) == at)
    }

    #[cfg(bevy_shell)]
    pub fn edit_minimap_marker(
        &mut self,
        at: (i32, i32, i16),
        label: String,
        color: u8,
    ) -> std::io::Result<()> {
        let edited = super::state::lock(&self.minimap).edit_marker(at.0, at.1, at.2, label, color);
        edited
            .and_then(|()| self.rebuild().map_err(std::io::Error::other))
            .inspect_err(|error| {
                super::state::lock(&self.minimap).feedback = format!("Map mark: {error}");
            })
    }
}
