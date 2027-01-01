// UI cells share the scene's verified assets and packed atlas.
/// The appearance facts that decide which entries an item's menu has.
#[cfg(bevy_shell)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemFlags {
    pub container: bool,
    pub rotate: bool,
    pub wrap: bool,
    pub unwrap: bool,
    /// The item can be picked up and moved.
    pub carriable: bool,
    /// The item carries a text.
    pub inscribed: bool,
    /// The item wears out or expires.
    pub timed: bool,
}

impl PresentationCache {
    pub(super) fn container_flag(&self, appearance: u16) -> Option<bool> {
        #[cfg(any(test, feature = "test-support"))]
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

    /// Whether a look passes over this item.
    pub(super) fn look_ignored(&self, appearance: u16) -> bool {
        self.assets.as_ref().is_some_and(|assets| {
            assets
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .index
                .get(u32::from(appearance))
                .is_some_and(|item| item.ignore_look)
        })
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

    /// Makes the picture an item of a window shows at `clock_ms`, as `Item::draw` animates every
    /// item widget.
    pub(super) fn prepare_item(&mut self, key: (u16, u32, u32), clock_ms: u64) {
        let (appearance_id, count, sub_type) = key;
        let phase = self.item_phase(appearance_id, clock_ms);
        if drawn(&mut self.items, &mut self.store, &(key, phase)).is_some() {
            self.item_phases.insert(key, phase);
            return;
        }
        let Some(assets) = self.assets.clone() else {
            return;
        };
        let mut assets = assets.lock().unwrap_or_else(PoisonError::into_inner);
        let Assets { index, sheets } = &mut *assets;
        let mut placement = oteryn_client_assets::Placement::at(0, 0, 0);
        placement.count = count;
        placement.sub_type = sub_type;
        let Ok(entry) = index.resolve_phase(sheets, u32::from(appearance_id), placement, phase) else {
            return;
        };
        if let Ok(draws) = self.place(sheets, &entry.cells)
            && !draws.is_empty()
        {
            remember(&mut self.items, &self.store, (key, phase), draws);
            if self.item_phases.len() >= MAX_PRESENTATIONS {
                let items = &self.items;
                self.item_phases
                    .retain(|key, phase| items.contains_key(&(*key, *phase)));
            }
            self.item_phases.insert(key, phase);
        }
    }

    pub(super) fn item(&self, key: (u16, u32, u32)) -> Option<&[Draw]> {
        self.items
            .get(&(key, *self.item_phases.get(&key)?))
            .map(|(_, draws)| draws.as_slice())
    }
}
