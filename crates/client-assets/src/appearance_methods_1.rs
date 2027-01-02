fn read_appearances(store: &AssetStore, file: &str) -> Result<AppearancesMsg, AssetError> {
    let bytes = store.read_verified(file, MAX_APPEARANCES_BYTES)?;
    AppearancesMsg::decode(bytes.as_slice()).map_err(|error| AssetError::Malformed {
        file: file.to_owned(),
        reason: error.to_string(),
    })
}

impl AppearanceIndex {
    /// Loads the verified base file and required object-only supplement.
    pub fn load(store: &AssetStore, catalog: &Catalog) -> Result<Self, AssetError> {
        let file = catalog.appearances_file();
        let message = read_appearances(store, file)?;
        let name = catalog.item_appearances_file.as_str();
        let extra = read_appearances(store, name)?;
        if !extra.outfit.is_empty() || !extra.effect.is_empty() || !extra.missile.is_empty() {
            return Err(AssetError::Malformed {
                file: name.to_owned(),
                reason: "item supplement contains non-object appearances".into(),
            });
        }
        let convert_all = |entries: Vec<AppearanceMsg>,
                           extra: Option<(&str, Vec<AppearanceMsg>)>| {
            let mut converted = HashMap::with_capacity(entries.len());
            // Reserve ids even for rows that have no renderable frame group.
            let mut seen = vec![false; MAX_APPEARANCE_ID as usize + 1];
            for (source, rows) in std::iter::once((file, entries)).chain(extra) {
                for entry in rows {
                    let malformed = |reason| AssetError::Malformed {
                        file: source.to_owned(),
                        reason,
                    };
                    let Some(id) = entry.id.filter(|id| (1..=MAX_APPEARANCE_ID).contains(id))
                    else {
                        return Err(malformed("object without a valid id".into()));
                    };
                    if std::mem::replace(&mut seen[id as usize], true) {
                        return Err(malformed(format!("duplicate appearance id {id}")));
                    }
                    if let Some(appearance) = convert(id, entry) {
                        converted.insert(id, appearance);
                    }
                }
            }
            Ok(converted)
        };
        let clocked_outfits = message
            .outfit
            .iter()
            .filter(|entry| clocked(entry))
            .filter_map(|entry| entry.id)
            .collect();
        let moving_outfits = message
            .outfit
            .iter()
            .filter_map(|entry| {
                let id = entry.id?;
                convert_movement(id, entry).map(|outfit| (id, outfit))
            })
            .collect();
        Ok(Self {
            moving_outfits,
            clocked_outfits,
            objects: convert_all(message.object, Some((name, extra.object)))?,
            outfits: convert_all(message.outfit, None)?,
            effects: convert_all(message.effect, None)?,
            missiles: convert_all(message.missile, None)?,
        })
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.objects.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }

    #[must_use]
    pub fn max_id(&self) -> Option<u32> {
        self.objects.keys().copied().max()
    }

    #[must_use]
    pub fn get(&self, id: u32) -> Option<&Appearance> {
        self.objects.get(&id)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Appearance> {
        self.objects.values()
    }

    /// Frame group 0 (standing) of an outfit (look type).
    #[must_use]
    pub fn outfit(&self, look_type: u32) -> Option<&Appearance> {
        self.outfits.get(&look_type)
    }

    /// Whether the walking frames of this outfit run by the clock, also while it stands.
    #[must_use]
    pub fn outfit_clocked(&self, look_type: u32) -> bool {
        self.clocked_outfits.contains(&look_type)
    }

    /// Walking frame group when present; single-group outfits retain their existing frames.
    #[must_use]
    pub fn outfit_preview(&self, look_type: u32, moving: bool) -> Option<&Appearance> {
        if moving || self.outfit_clocked(look_type) {
            self.moving_outfits
                .get(&look_type)
                .or_else(|| self.outfit(look_type))
        } else {
            self.outfit(look_type)
        }
    }

    /// The cells of an outfit's base layer, standing, facing `direction` (0 north, 1 east,
    /// 2 south, 3 west), without addons or mount. The colour-mask layer is not drawn.
    pub fn resolve_outfit(
        &self,
        sheets: &SpriteSheets,
        look_type: u32,
        direction: u32,
    ) -> Result<ResolvedEntry, AssetError> {
        let appearance = self
            .outfits
            .get(&look_type)
            .ok_or(AssetError::UnknownAppearance { id: look_type })?;
        let pattern_x = direction % appearance.pattern_width;
        entry(appearance, sheets, (pattern_x, 0, 0), 0..1, 0)
    }

    /// The cells to draw for one entry, chosen as the Tibia client does. `floor` is the native
    /// floor `0..=15` selects the depth pattern directly.
    pub fn resolve(
        &self,
        sheets: &SpriteSheets,
        appearance_id: u32,
        placement: Placement,
    ) -> Result<ResolvedEntry, AssetError> {
        self.resolve_phase(sheets, appearance_id, placement, 0)
    }

    /// All phases of the same placement, preserving its count, fluid, hook and floor patterns.
    pub fn resolve_frames(
        &self,
        sheets: &SpriteSheets,
        appearance_id: u32,
        placement: Placement,
    ) -> Result<Vec<ResolvedEntry>, AssetError> {
        let phases = self.objects.get(&appearance_id).map_or(1, |a| a.phases);
        (0..phases)
            .map(|phase| self.resolve_phase(sheets, appearance_id, placement, phase))
            .collect()
    }

    /// Resolve one map animation phase with the same placement patterns as `resolve`.
    pub fn resolve_phase(
        &self,
        sheets: &SpriteSheets,
        appearance_id: u32,
        placement: Placement,
        phase: u32,
    ) -> Result<ResolvedEntry, AssetError> {
        if !(1..=MAX_APPEARANCE_ID).contains(&appearance_id) {
            return Err(AssetError::InvalidAppearanceId { id: appearance_id });
        }
        if !(0..=15).contains(&placement.floor) {
            return Err(AssetError::InvalidFloor {
                floor: placement.floor,
            });
        }
        let appearance = self
            .objects
            .get(&appearance_id)
            .ok_or(AssetError::UnknownAppearance { id: appearance_id })?;
        if phase >= appearance.phases {
            return Err(AssetError::UnknownSprite { sprite_id: 0 });
        }
        let (pattern_x, pattern_y, pattern_z) = pattern(appearance, placement);
        entry(
            appearance,
            sheets,
            (pattern_x, pattern_y, pattern_z),
            0..appearance.layers,
            phase,
        )
    }
}
