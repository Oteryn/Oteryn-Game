//! Keep player and combat labels anchored. Move NPC captions together with
//! their gauges, preferring the nearest free line above the actor.
use super::Scene;

#[derive(Clone, Copy, Debug)]
pub(super) struct Slot {
    pub(super) left: f32,
    pub(super) top: f32,
    right: f32,
    natural: f32,
    npc: bool,
}

fn separate(slots: &mut [Slot], line: f32, bottom: f32) {
    for index in 0..slots.len() {
        let slot = slots[index];
        if !slot.npc {
            continue;
        }
        let fits = |y: f32| {
            y >= 0.
                && y + line <= bottom
                && !slots.iter().enumerate().any(|(i, other)| {
                    (!other.npc || i < index)
                        && slot.left < other.right
                        && slot.right > other.left
                        && (y - other.top).abs() + 0.001 < line
                })
        };
        // Bound displacement in crowds so the label still identifies its actor.
        if !fits(slot.natural)
            && let Some(y) = [-1., 1., -2., 2.]
                .map(|step| slot.natural + line * step)
                .into_iter()
                .find(|&y| fits(y))
        {
            slots[index].top = y;
        }
    }
}

impl Scene {
    pub(super) fn layout_names(&mut self) {
        let scale = f32::from(self.label_scale) / 100.;
        let half_tile = self.view.tile_px() as f32 * 0.5;
        let (width, height) = self.view.viewport_px();
        self.name_slots.clear();
        let mut has_npc = false;
        for (index, (tile, name)) in self.names.iter().enumerate() {
            let [dx, dy] = self
                .name_entities
                .get(index)
                .map_or([0.; 2], |id| self.actor_offset(*id));
            let [x, y] = self.view.tile_to_screen(*tile);
            let span = name.width * scale;
            let mut left = (x + dx + half_tile - span * 0.5).max(0.);
            if name.npc {
                has_npc = true;
                left = left.min((width as f32 - span).max(0.));
            }
            let top = (y + dy - 14. * scale).max(0.);
            self.name_slots.push(Slot {
                left,
                top,
                right: left + span + 2. * scale,
                natural: top,
                npc: name.npc,
            });
        }
        if has_npc {
            separate(&mut self.name_slots, 18. * scale, height as f32);
        }
    }

    #[cfg(bevy_shell)]
    pub(crate) fn npc_name_shift(&self, id: oteryn_session::EntityRef) -> f32 {
        self.name_entities
            .iter()
            .zip(&self.name_slots)
            .find(|(entity, _)| **entity == id)
            .map_or(0., |(_, slot)| slot.top - slot.natural)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn slot(left: f32, top: f32, npc: bool) -> Slot {
        Slot {
            left,
            top,
            natural: top,
            right: left + 90.,
            npc,
        }
    }
    #[test]
    fn npc_names_yield_to_player_and_leave_distant_labels_anchored() {
        let mut rows = [
            slot(0., 48., true),
            slot(32., 48., true),
            slot(64., 48., false),
            slot(256., 48., true),
        ];
        separate(&mut rows, 18., 352.);
        assert_eq!(rows.map(|s| s.top), [30., 66., 48., 48.]);
    }
    #[test]
    fn npc_names_stack_down_at_top_edge_with_scaled_font() {
        let mut rows = [slot(0., 0., true), slot(32., 0., true), slot(64., 0., true)];
        separate(&mut rows, 27., 352.);
        assert_eq!(rows.map(|s| s.top), [0., 27., 54.]);
    }
}
