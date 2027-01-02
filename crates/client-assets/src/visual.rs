/// Quantize a missile path into the eight 45-degree artwork sectors.
#[must_use]
pub fn missile_direction([x, y]: [i32; 2]) -> [i32; 2] {
    if x == 0 && y == 0 { return [0, 0]; }
    let sector = ((f64::from(y).atan2(f64::from(x)) / std::f64::consts::FRAC_PI_4 + 0.5).floor() as i32).rem_euclid(8);
    [[1, 0], [1, 1], [0, 1], [-1, 1], [-1, 0], [-1, -1], [0, -1], [1, -1]][sector as usize]
}

impl Appearance {
    /// Modern area effects tile around the map centre. The X axis starts at
    /// column 1 and runs backwards. Match the unsigned coordinate conversion
    /// used by the modern renderer, then wrap wide grids to valid columns.
    #[must_use]
    pub fn effect_pattern(&self, [dx, dy]: [i32; 2]) -> [i32; 2] {
        let width = self.pattern_width.max(1);
        let height = self.pattern_height.max(1);
        if width == 1 && height == 1 {
            return [0, 0];
        }
        let column = dx as u32 % width;
        let x = (1 - i64::from(column)).rem_euclid(i64::from(width));
        [x as i32, (dy as u32 % height) as i32]
    }

    /// Effects play once. Explicit animation timing overrides the legacy
    /// 75 ms tick, including for effect 33 which otherwise lasts four ticks per phase.
    #[must_use]
    pub fn phase_at(&self, mut elapsed_ms: u64) -> Option<u32> {
        let fallback = if self.id == 33 { 300 } else { 75 };
        for phase in 0..self.phases {
            let duration = self.phase_ms.get(phase as usize).copied().unwrap_or(fallback);
            let duration = u64::from(duration);
            if elapsed_ms < duration {
                return Some(phase);
            }
            elapsed_ms = elapsed_ms.saturating_sub(duration);
        }
        None
    }

    /// The phase an endless animation shows; one that runs a counted number of times rests on
    /// its last phase.
    #[must_use]
    pub fn looped_phase(&self, elapsed_ms: u64) -> u32 {
        if self.counted {
            return self.phases.saturating_sub(1);
        }
        let cycle: u64 = self.phase_ms.iter().map(|ms| u64::from(*ms)).sum();
        self.phase_at(elapsed_ms % cycle.max(1)).unwrap_or(0)
    }

    /// How many tiles west and north this one covers, if it is a lying corpse.
    #[must_use]
    pub fn lying_over(&self, sheets: &SpriteSheets) -> [i32; 2] {
        if !self.lying {
            return [0; 2];
        }
        self.sprite_ids
            .iter()
            .find_map(|id| sheets.sheet_of(*id))
            .map_or([0; 2], |sheet| {
                let (width, height) = sheet.layout.cells();
                [width as i32 - 1, height as i32 - 1]
            })
    }
}
impl AppearanceIndex {
    #[must_use]
    pub fn visual(&self, id: u32, missile: bool) -> Option<&Appearance> {
        (if missile {
            &self.missiles
        } else {
            &self.effects
        })
        .get(&id)
    }
    /// The vector is a flight delta for missiles or an offset from the map centre for effects.
    /// Exact catalog frame; missiles use the 3 × 3 direction pattern, effects use phase timing.
    pub fn resolve_visual(
        &self,
        sheets: &SpriteSheets,
        id: u32,
        missile: bool,
        phase: u32,
        vector: [i32; 2],
    ) -> Result<ResolvedEntry, AssetError> {
        let appearance = self
            .visual(id, missile)
            .ok_or(AssetError::UnknownAppearance { id })?;
        if phase >= appearance.phases {
            return Err(AssetError::UnknownSprite { sprite_id: 0 });
        }
        let pattern = if missile {
            let direction = missile_direction(vector);
            (
                (direction[0].signum() + 1) as u32 % appearance.pattern_width,
                (direction[1].signum() + 1) as u32 % appearance.pattern_height,
                0,
            )
        } else {
            let [x, y] = appearance.effect_pattern(vector);
            (x as u32, y as u32, 0)
        };
        entry(appearance, sheets, pattern, 0..appearance.layers, phase)
    }
}
