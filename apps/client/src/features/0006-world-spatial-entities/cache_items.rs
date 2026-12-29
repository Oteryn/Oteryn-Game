// UI cells share the scene's verified assets and packed atlas.
/// The appearance facts that decide which entries an item's menu has.
#[cfg(bevy_shell)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ItemFlags {
    pub(crate) container: bool,
    pub(crate) rotate: bool,
    pub(crate) wrap: bool,
    pub(crate) unwrap: bool,
    /// The item can be picked up and moved.
    pub(crate) carriable: bool,
    /// The item carries a text.
    pub(crate) inscribed: bool,
    /// The item wears out or expires.
    pub(crate) timed: bool,
}

impl PresentationCache {
    pub(super) fn container_flag(&self, appearance: u16) -> Option<bool> {
        #[cfg(test)]
        if self.fixture_containers.contains(&appearance) {
            return Some(true);
        }
        let assets = self.assets.as_ref()?.lock().unwrap_or_else(PoisonError::into_inner);
        assets.index.get(u32::from(appearance)).map(|item| item.container)
    }

    pub(super) fn stackable_flag(&self, appearance: u16) -> Option<bool> {
        let assets = self.assets.as_ref()?.lock().unwrap_or_else(PoisonError::into_inner);
        assets.index.get(u32::from(appearance)).map(|item| item.stackable)
    }

    #[cfg(bevy_shell)]
    pub(super) fn item_flags(&self, appearance: u16) -> Option<ItemFlags> {
        let assets = self.assets.as_ref()?.lock().unwrap_or_else(PoisonError::into_inner);
        assets.index.get(u32::from(appearance)).map(|item| ItemFlags {
            container: item.container,
            rotate: item.rotate,
            wrap: item.wrapable,
            unwrap: item.unwrapable,
            carriable: item.pickupable && !item.unmoveable,
            inscribed: item.inscribed,
            timed: item.timed,
        })
    }

    pub(super) fn item_rotatable(&self, appearance: u16) -> bool {
        self.assets.as_ref().is_some_and(|assets| {
            assets
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .index
                .get(u32::from(appearance))
                .is_some_and(|item| item.rotate)
        })
    }

    pub(super) fn prepare_item(&mut self, key: (u16, u32, u32)) {
        let (appearance_id, count, sub_type) = key;
        if self.items.contains_key(&key) {
            return;
        }
        let resolved = self.assets.as_ref().and_then(|assets| {
            let mut assets = assets.lock().unwrap_or_else(PoisonError::into_inner);
            let Assets { index, sheets } = &mut *assets;
            let mut placement = oteryn_client_assets::Placement::at(0, 0, 0);
            placement.count = count;
            placement.sub_type = sub_type;
            let entry = index
                .resolve(sheets, u32::from(appearance_id), placement)
                .ok()?;
            entry
                .cells
                .iter()
                .map(|cell| {
                    sheets
                        .cell_rgba(cell.sprite_id, cell.cell_x, cell.cell_y)
                        .ok()
                        .map(|rgba| ([cell.offset_x, cell.offset_y], rgba))
                })
                .collect::<Option<Vec<_>>>()
        });
        let Some(cells) = resolved else {
            return;
        };
        if cells.is_empty() || self.count() + cells.len() > oteryn_renderer::world::MAX_CELLS {
            return;
        }
        let draws = cells
            .into_iter()
            .filter_map(|(offset, rgba)| self.append(&rgba).map(|cell| Draw { cell, offset }))
            .collect();
        self.items.insert(key, draws);
    }

    pub(super) fn item(&self, key: (u16, u32, u32)) -> Option<&[Draw]> {
        self.items
            .get(&key)
            .filter(|draws| !draws.is_empty())
            .map(Vec::as_slice)
    }
}
