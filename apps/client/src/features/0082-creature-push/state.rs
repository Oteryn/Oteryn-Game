use oteryn_renderer::TileCoord;
use oteryn_session::EntityRef;
#[derive(Debug, Clone, Default)]
pub(crate) struct CreatureDrag {
    pub pointer: Option<(f64, f64)>,
    pub source: Option<(TileCoord, i16, Option<EntityRef>)>,
    /// Where the primary button went down, and whether the pointer has left that place since.
    pub start: Option<(f64, f64)>,
    pub dragged: bool,
    /// The creature under the button that went down last.
    // Only the window shell reads it.
    #[cfg_attr(not(bevy_shell), allow(dead_code))]
    pub pressed: Option<EntityRef>,
}

/// How far the pointer moves with the button down before that is a drag, as in OTClient.
pub(crate) const DRAG_PX: f64 = 4.;

impl CreatureDrag {
    /// The pointer is at `point` now.
    pub fn follow(&mut self, point: (f64, f64)) {
        self.dragged |= self
            .start
            .is_some_and(|(x, y)| (x - point.0).hypot(y - point.1) >= DRAG_PX);
        self.pointer = Some(point);
    }
}
