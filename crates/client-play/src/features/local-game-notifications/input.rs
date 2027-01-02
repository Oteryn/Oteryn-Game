use crate::play::PlayView;
use oteryn_input_actions::{ButtonState, Modifier, Modifiers, NormalizedInputEvent};
/// The key W.
const CLEAR_TEXTS: u16 = 26;

impl PlayView {
    /// Preferences apply to queued and future notices in this connection.
    pub fn configure_notifications(&self, banners: bool, popups: bool) {
        let mut center = super::state::lock(&self.game_notifications.0);
        center.banners_enabled = banners;
        center.popups_enabled = popups;
    }
    /// Ctrl+Alt+Shift+F10/F11 toggle banners/popups; F8 dismisses current notices
    /// (F12 with these modifiers is registered for the blessings). Ctrl+W clears all texts on
    /// the screen, as in OTClient; the player's own binding of it goes first.
    pub fn notification_input(&self, events: &[NormalizedInputEvent]) -> bool {
        let chord = Modifiers::one(Modifier::Control)
            .with(Modifier::Alt)
            .with(Modifier::Shift);
        let mut handled = false;
        for event in events {
            if let NormalizedInputEvent::Key {
                code,
                state: ButtonState::Pressed,
                modifiers,
                repeat: false,
            } = event
                && (*modifiers == chord
                    || code.get() == CLEAR_TEXTS && *modifiers == Modifiers::one(Modifier::Control))
            {
                let mut center = super::state::lock(&self.game_notifications.0);
                match code.get() {
                    CLEAR_TEXTS
                        if *modifiers == chord || self.preferences().uses_chord("CTRL+W", "") =>
                    {
                        continue;
                    }
                    67 => center.banners_enabled = !center.banners_enabled,
                    68 => center.popups_enabled = !center.popups_enabled,
                    65 | CLEAR_TEXTS => {
                        center.dismiss_all();
                        self.game_notifications.0.screen_dismissals.fetch_add(
                            1,
                            std::sync::atomic::Ordering::Relaxed,
                        );
                    }
                    _ => continue,
                }
                handled = true;
            }
        }
        handled
    }
}
