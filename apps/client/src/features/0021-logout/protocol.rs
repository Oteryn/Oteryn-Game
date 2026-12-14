use crate::play::PlayView;
use oteryn_session::LogoutResult;

/// The status line of a refused logout. `None` (the server refused the command before its logout
/// authority) and `BUSY` both ask the player to try again; `IN_FIGHT` names the whole seconds
/// left, rounded up.
#[must_use]
pub fn logout_refusal_text(result: Option<LogoutResult>) -> String {
    match result {
        Some(LogoutResult::InFight { retry_after_ms }) => lfmt!(
            "You may not logout during a fight ({} s)",
            retry_after_ms.div_ceil(1_000)
        ),
        Some(LogoutResult::Busy | LogoutResult::Accepted) | None => {
            tr!("You cannot logout now, try again").to_owned()
        }
    }
}

impl PlayView {
    /// Shows why the server refused a logout; the session keeps playing.
    pub fn apply_logout_refusal(&mut self, result: Option<LogoutResult>) {
        self.inputs.clear();
        self.cancel_touch_controls();
        self.cursor_spell = None;
        self.cancel_logout_step();
        self.logout_line = Some(logout_refusal_text(result));
    }

    pub(in crate::play) fn cancel_logout_step(&mut self) {
        self.in_flight = false;
        if let Some((origin, _)) = self.prewalk.take() {
            self.place(origin);
        }
    }
}
