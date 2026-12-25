use super::*;
use oteryn_client_ui::minimap::{COLUMNS, ROWS, TILE_PX};

const ICON_PX: i32 = 4;

pub(crate) struct MarkerIcon {
    #[cfg(bevy_shell)]
    pub(crate) name: &'static str,
    pub(crate) palette: u8,
    rows: [u8; ICON_PX as usize],
}

impl MarkerIcon {
    const fn new(_name: &'static str, palette: u8, rows: [u8; ICON_PX as usize]) -> Self {
        Self {
            #[cfg(bevy_shell)]
            name: _name,
            palette,
            rows,
        }
    }

    pub(crate) fn pixels(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.rows.iter().enumerate().flat_map(|(y, row)| {
            (0..ICON_PX as usize).filter_map(move |x| (row & (0b1000 >> x) != 0).then_some((x, y)))
        })
    }
}

impl Marker {
    // Indices are Crystal's MAPMARK_* IDs. Preserve the original palette for IDs 0–3.
    pub(crate) const ICONS: [MarkerIcon; 20] = [
        MarkerIcon::new("Tick",        180, [0b0001, 0b0001, 0b1010, 0b0100]),
        MarkerIcon::new("Question",      5, [0b0110, 0b0001, 0b0010, 0b0010]),
        MarkerIcon::new("Exclamation",  30, [0b0110, 0b0110, 0b0000, 0b0110]),
        MarkerIcon::new("Star",         210, [0b0100, 0b1111, 0b0110, 0b1010]),
        MarkerIcon::new("Cross",       181, [0b1001, 0b0110, 0b0110, 0b1001]),
        MarkerIcon::new("Temple",      215, [0b0110, 0b1111, 0b1001, 0b1111]),
        MarkerIcon::new("Kiss",        185, [0b0101, 0b1111, 0b1111, 0b0110]),
        MarkerIcon::new("Shovel",      174, [0b0001, 0b0010, 0b0110, 0b1100]),
        MarkerIcon::new("Sword",       179, [0b0001, 0b1010, 0b0100, 0b1010]),
        MarkerIcon::new("Flag",        131, [0b1111, 0b1111, 0b1000, 0b1000]),
        MarkerIcon::new("Lock",        204, [0b0110, 0b1001, 0b1111, 0b1111]),
        MarkerIcon::new("Bag",         168, [0b0110, 0b0010, 0b0110, 0b1111]),
        MarkerIcon::new("Skull",       214, [0b1111, 0b1001, 0b1111, 0b0110]),
        MarkerIcon::new("Dollar",      205, [0b0111, 0b1100, 0b0011, 0b1110]),
        MarkerIcon::new("Red north",   180, [0b0110, 0b1111, 0b0110, 0b0110]),
        MarkerIcon::new("Red south",   180, [0b0110, 0b0110, 0b1111, 0b0110]),
        MarkerIcon::new("Red east",    180, [0b0010, 0b1111, 0b1111, 0b0010]),
        MarkerIcon::new("Red west",    180, [0b0100, 0b1111, 0b1111, 0b0100]),
        MarkerIcon::new("Green north",  30, [0b0110, 0b1111, 0b0110, 0b0110]),
        MarkerIcon::new("Green south",  30, [0b0110, 0b0110, 0b1111, 0b0110]),
    ];
}

#[cfg(bevy_shell)]
impl crate::play::PlayView {
    pub(crate) fn minimap_marker_edit_position(&self, x: i32, y: i32) -> Option<(i32, i32, i16)> {
        let map = lock(&self.minimap);
        map.marker_at_pixel(x, y)
            .or_else(|| map.position(x / TILE_PX as i32, y / TILE_PX as i32))
    }
}

impl Minimap {
    /// Project local icons in saved order, with later marks drawn on top.
    pub(crate) fn projected_markers(&self) -> impl DoubleEndedIterator<Item = (&Marker, [i32; 2])> {
        let project = |tile, center, cells| {
            let offset: i32 = (tile - center) * TILE_PX as i32;
            offset.div_euclid(self.zoom) + (cells / 2 * TILE_PX) as i32
        };
        self.markers
            .iter()
            .filter(|marker| marker.floor == self.floor)
            .map(move |marker| {
                let x = project(marker.x, self.x, COLUMNS);
                let y = project(marker.y, self.y, ROWS);
                (marker, [x, y])
            })
            .filter(|&(_, [x, y])| {
                (1 - ICON_PX..(COLUMNS * TILE_PX) as i32).contains(&x)
                    && (1 - ICON_PX..(ROWS * TILE_PX) as i32).contains(&y)
            })
    }

    pub(in crate::play) fn marker_at_pixel(&self, x: i32, y: i32) -> Option<(i32, i32, i16)> {
        self.projected_markers()
            .rev()
            .find(|&(marker, [left, top])| {
                (left..left + ICON_PX).contains(&x)
                    && (top..top + ICON_PX).contains(&y)
                    && Marker::ICONS[usize::from(marker.color)]
                        .pixels()
                        .any(|(dx, dy)| (left + dx as i32, top + dy as i32) == (x, y))
            })
            .map(|(marker, _)| (marker.x, marker.y, marker.floor))
    }

    // Invoked by native Windows controls; the headless tests exercise the same state.
    #[allow(dead_code)]
    pub fn edit_marker(
        &mut self,
        x: i32,
        y: i32,
        floor: i16,
        label: String,
        color: u8,
    ) -> io::Result<()> {
        if !(0..=65_535).contains(&x)
            || !(0..=65_535).contains(&y)
            || !(0..=15).contains(&floor)
            || usize::from(color) >= Marker::ICONS.len()
            || !valid_marker_description(&label)
        {
            return Err(io::Error::other(tr!(
                "Use map coordinates 0-65535, floor 0 to 15 and a label of up to 128 bytes"
            )));
        }
        self.change_marker(
            (x, y, floor),
            Some(Marker {
                x,
                y,
                floor,
                label,
                color,
            }),
            false,
        )?;
        Ok(())
    }
    /// `Misc.: Create Mark`: opens the mark editor at `at`; nothing is stored until the
    /// player confirms the editor, as in the Global client.
    pub(in crate::play) fn request_marker_edit(&mut self, at: (i32, i32, i16)) {
        match self.check_marker_target(at, self.path().as_deref()) {
            Ok(()) => self.pending_edit = Some(at),
            Err(error) => self.feedback = error.to_string(),
        }
    }

    /// Inserts a default-labelled marker at `own` for tests that exercise the cache directly.
    /// Returns `false` and leaves the map unchanged when a marker already sits there.
    #[cfg(test)]
    pub fn create_mark_at(&mut self, own: (i32, i32, i16)) -> io::Result<bool> {
        let (x, y, floor) = own;
        if !cache_position(i32::from(floor), x, y) {
            return Err(io::Error::other(tr!(
                "Use map coordinates 0-65535, floor 0 to 15 and a label of up to 128 bytes"
            )));
        }
        self.change_marker(
            own,
            Some(Marker {
                x,
                y,
                floor,
                label: tr!("Mark").into(),
                color: 0,
            }),
            true,
        )
    }
    // Invoked by native Windows controls; the headless tests exercise the same state.
    #[allow(dead_code)]
    pub fn remove_marker(&mut self, x: i32, y: i32, floor: i16) -> io::Result<()> {
        self.change_marker((x, y, floor), None, false)?;
        Ok(())
    }

    /// Only the server's mark is there. The player's own mark on the same tile stays editable.
    pub(in crate::play) fn only_quest_marker(&self, position: (i32, i32, i16)) -> bool {
        let at = |marks: &[Marker]| marks.iter().any(|m| (m.x, m.y, m.floor) == position);
        at(&self.quest_markers) && !at(&self.markers)
    }

    fn check_marker_target(&self, position: (i32, i32, i16), path: Option<&Path>) -> io::Result<()> {
        if let Some(path) = path {
            self.require_cache_owner(path)?;
        } else if self.world.is_some() {
            return Err(io::Error::other("Minimap storage is unavailable"));
        }
        if self.only_quest_marker(position) {
            return Err(io::Error::other("Quest markers are supplied by the server"));
        }
        Ok(())
    }

    fn change_marker(
        &mut self,
        position: (i32, i32, i16),
        replacement: Option<Marker>,
        create_only: bool,
    ) -> io::Result<bool> {
        let path = self.path();
        self.check_marker_target(position, path.as_deref())?;
        let at_position = |marker: &Marker| (marker.x, marker.y, marker.floor) == position;
        let index = self.markers.iter().position(at_position);
        let current = index.map(|index| &self.markers[index]);
        if (create_only && current.is_some()) || current == replacement.as_ref() {
            #[cfg(bevy_shell)]
            if self.background_save {
                return Ok(false);
            }
            self.save()?;
            return Ok(false);
        }
        let mut markers = self.markers.clone();
        match (index, replacement) {
            (Some(index), Some(marker)) => markers[index] = marker,
            (Some(_), None) => markers.retain(|marker| !at_position(marker)),
            (None, Some(marker)) => {
                if markers.len() >= MAX_MARKERS {
                    return Err(io::Error::other(tr!(
                        "The minimap supports up to 512 markers"
                    )));
                }
                markers.push(marker);
            }
            (None, None) => return Ok(false),
        }
        if let Some(path) = path {
            #[cfg(bevy_shell)]
            if self.background_save {
                if self.load_failed {
                    return Err(io::Error::other(tr!("Invalid minimap file")));
                }
                self.markers = markers;
                self.cells_dirty = true;
                self.marker_save_queued = true;
                self.start_marker_save();
                return Ok(true);
            }
            self.write_cache(&path, markers)?;
        } else {
            self.markers = markers;
        }
        Ok(true)
    }
}
