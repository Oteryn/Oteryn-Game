use super::{HighscoresPanel, Request};
use std::time::{Duration, Instant};

const DELAYS_MS: [u64; 3] = [400, 1000, 2500];

#[derive(Default)]
pub(super) struct Backoff {
    attempts: usize,
    due: Option<Instant>,
}

impl Backoff {
    pub(super) fn cancel(&mut self) {
        self.attempts = DELAYS_MS.len();
        self.due = None;
    }

    pub(super) fn poll(&mut self, panel: &HighscoresPanel, now: Instant) -> Option<Request> {
        if !panel.open || !panel.selected {
            *self = Self::default();
            return None;
        }
        if panel.pending {
            self.due = None;
            return None;
        }
        let Some(request) = panel.busy_retry else {
            *self = Self::default();
            return None;
        };
        let delay = DELAYS_MS.get(self.attempts)?;
        let due = self
            .due
            .get_or_insert_with(|| now + Duration::from_millis(*delay));
        if now < *due {
            return None;
        }
        self.due = None;
        self.attempts += 1;
        Some(request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_client_runtime::{
        cui3::refusal_detail::RefusalDetail,
        server_mechanic::{CommandStatus, ServerMechanicResponse},
    };
    use oteryn_client_ui::highscores::{apply_result, request};

    fn refuse(panel: &mut HighscoresPanel, detail: RefusalDetail) {
        apply_result(
            panel,
            &ServerMechanicResponse {
                command_id: 1,
                status: CommandStatus::Rejected,
                server_sequence: 1,
                payload: vec![0x78, detail as u8],
            },
        );
    }

    #[test]
    fn only_busy_retries_and_keeps_error() {
        let mut panel = HighscoresPanel::default();
        panel.open = true;
        panel.selected = true;
        let mut retry = Backoff::default();
        let mut now = Instant::now();
        for delay in DELAYS_MS {
            assert!(request(&mut panel, Request::Refresh).is_some());
            assert!(retry.poll(&panel, now).is_none());
            refuse(&mut panel, RefusalDetail::Busy);
            assert!(panel.feedback.is_some());
            assert!(retry.poll(&panel, now).is_none());
            now += Duration::from_millis(delay);
            assert!(retry.poll(&panel, now - Duration::from_millis(1)).is_none());
            assert_eq!(retry.poll(&panel, now), Some(Request::Refresh));
        }
        assert!(request(&mut panel, Request::Refresh).is_some());
        refuse(&mut panel, RefusalDetail::Busy);
        assert!(retry.poll(&panel, now).is_none());
        assert!(retry.poll(&panel, now + Duration::from_secs(60)).is_none());
        assert!(panel.feedback.is_some());
        assert!(request(&mut panel, Request::Refresh).is_some());
        refuse(&mut panel, RefusalDetail::Unavailable);
        assert!(panel.busy_retry.is_none());
    }

    #[test]
    fn busy_page_retains_its_snapshot() -> Result<(), &'static str> {
        let mut panel = HighscoresPanel::default();
        panel.selected = true;
        panel.reply = Some(oteryn_client_runtime::highscores::wire::HighscoresResult {
            world: None,
            total_pages: None,
            own_page: None,
            category: 1,
            snapshot_id: 7,
            computed_at: 60000,
            page: 2,
            has_more: true,
            rows: vec![],
            own_row: None,
        });
        let initial = request(&mut panel, Request::Next).ok_or("missing next page")?;
        refuse(&mut panel, RefusalDetail::Busy);
        let retry = panel.busy_retry.ok_or("no retry")?;
        assert_eq!(retry, Request::Next);
        let repeated = request(&mut panel, retry).ok_or("missing retry command")?;
        assert_eq!(initial.payload, repeated.payload);
        assert!(panel.busy_retry.is_none());
        Ok(())
    }

    #[test]
    fn catalogue_busy_cancels_when_closed() {
        let mut panel = HighscoresPanel::default();
        panel.open = true;
        panel.selected = true;
        panel.catalogue_selected = true;
        assert!(request(&mut panel, Request::Refresh).is_some());
        refuse(&mut panel, RefusalDetail::Busy);
        assert_eq!(panel.busy_retry, Some(Request::Catalogue));
        let mut retry = Backoff::default();
        let now = Instant::now();
        assert!(retry.poll(&panel, now).is_none());
        panel.open = false;
        assert!(retry.poll(&panel, now + Duration::from_secs(2)).is_none());
    }
}
