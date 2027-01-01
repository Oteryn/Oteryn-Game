use crate::input::StepDir;
use crate::play::PlayView;
use oteryn_renderer::{BatchError, TileCoord};
use oteryn_session::{ActorPosition, WorldSpatialEntity};

impl PlayView {
    pub(in crate::play) fn sync_outfit_palette(
        &mut self,
        link: &crate::play::PlayLink,
    ) -> Result<(), BatchError> {
        let changed = {
            let mailbox = crate::play::mailbox::lock(&link.mailbox);
            let catalogue = mailbox
                .properties
                .appearance
                .catalogue
                .as_ref();
            let palette = catalogue.map_or(&[][..], |c| c.palette.as_slice());
            let starter = catalogue.is_some_and(|c| c.selected.is_none() && c.palette.len() >= 133);
            self.scene.set_outfit_palette(palette) | self.scene.set_starter_colours(starter)
        };
        if changed {
            self.rebuild()?;
        }
        Ok(())
    }

    pub fn set_own_identity(&mut self, identity: [u8; 16]) {
        self.scene.set_own_identity(identity);
    }
    /// Draws the other visible entities the join snapshot carried.
    pub fn with_entities(mut self, entities: Vec<WorldSpatialEntity>) -> Result<Self, BatchError> {
        self.entities = entities;
        self.rebuild()?;
        Ok(self)
    }

    #[must_use]
    pub const fn own(&self) -> TileCoord {
        self.own
    }

    pub const fn map_center(&self) -> (i32, i32, i16) {
        (self.own.x, self.own.y, self.floor)
    }

    #[must_use]
    pub const fn facing(&self) -> StepDir {
        self.facing
    }

    pub(in crate::play) fn place(&mut self, position: ActorPosition) {
        // A newer place than the one behind the stairs.
        self.steps.arriving = None;
        if self.floor != position.floor {
            self.inputs.retain(|input| {
                !matches!(input, crate::play::Input::TargetWalk(target)
                    if target.floor != position.floor)
            });
        } else if self.own.x.abs_diff(position.x) > 1 || self.own.y.abs_diff(position.y) > 1 {
            self.drop_walks_of_the_old_place();
        }
        self.arrive(position);
    }

    /// The player walked to `position`; steps that arrive together may pass a tile.
    pub(in crate::play) fn arrive(&mut self, position: ActorPosition) {
        if self.own != TileCoord::new(position.x, position.y) || self.floor != position.floor {
            self.walk = None;
        }
        self.own = TileCoord::new(position.x, position.y);
        self.floor = position.floor;
    }
}

impl PlayView {
    pub fn set_presentations(
        &mut self,
        entries: Vec<oteryn_session::VisibleAppearance>,
    ) -> Result<(), BatchError> {
        self.appearances = entries;
        self.rebuild()
    }
}
