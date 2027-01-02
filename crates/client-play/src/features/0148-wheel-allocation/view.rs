use crate::play::{PlayLink, mailbox::lock};
use oteryn_client_ui::wheel_allocation::WheelPanel;

impl PlayLink {
    #[must_use]
    pub fn wheel_panel(&self) -> WheelPanel {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.wheel;
        if panel
            .gift_status_refresh_at
            .is_some_and(|due| std::time::Instant::now() >= due)
        {
            panel.gift_status = None;
            panel.gift_activation = None;
        }
        panel.clone()
    }
}


#[path = "presets.rs"]
pub(in crate::play) mod presets;

#[cfg(any(test, feature = "test-support"))]
#[path = "gem_surface.rs"]
pub(in crate::play) mod gem_surface;

#[cfg(any(test, feature = "test-support"))]
#[path = "wheel_surface.rs"]
pub(in crate::play) mod wheel_surface;

#[cfg(any(test, feature = "test-support"))]
pub(super) fn vessel_choices(panel: &WheelPanel) -> impl ExactSizeIterator<Item = String> {
    (0..panel.vessel_slot_count()).map(oteryn_client_ui::wheel_allocation::vessel_name)
}

#[cfg(any(test, feature = "test-support"))]
mod capability_tests {
    use super::*;

    #[test]
    fn vessel_controls_follow_capability_selection() {
        let (link, _, outbox) = crate::play::play_channel();
        for atelier_v2 in [false, true, false] {
            outbox.wheel_initialize(true, atelier_v2, false);
            let panel = link.wheel_panel();
            let choices = vessel_choices(&panel);
            assert_eq!(choices.len(), usize::from(panel.vessel_slot_count()));
            for slot in 0..panel.vessel_slot_count() {
                super::super::input::gem_presentation::activate(
                    &mut lock(&link.mailbox),
                    &link.commands,
                    super::super::input::gem_presentation::Action::Vessel(slot),
                );
                assert_eq!(link.wheel_panel().vessel_slot, slot);
            }
            assert_eq!(
                choices.last(),
                Some(oteryn_client_ui::wheel_allocation::vessel_name(
                    panel.vessel_slot_count() - 1
                ))
            );
        }
    }
}
