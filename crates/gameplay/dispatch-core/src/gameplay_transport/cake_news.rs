//! The World hears each step of "A Piece of Cake". One task of each Channel looks at the stored
//! phase, so neither a bite nor a lure waits for it.

use super::*;
use crate::durability::raid_runner::cake::CAKE_ACTIONS;
use oteryn_gameplay_world_change::cake_news::{CakeNews, KnownCake};

const LOOK_EVERY: Duration = Duration::from_secs(10);

impl AdmissionOwners<'_, '_, '_> {
    /// Ends once the shutdown is requested, or at once without texts.
    pub async fn run_cake_news(&self, shutdown: &CancellationToken) {
        let Some(news) = &CAKE_ACTIONS.news else {
            return;
        };
        let started = std::time::Instant::now();
        let mut known = KnownCake::default();
        while world_respawns::stopping_first(tokio::time::sleep(LOOK_EVERY), shutdown)
            .await
            .is_some()
        {
            let at = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
            if world_respawns::stopping_first(self.observe_cake(news, &mut known, at), shutdown)
                .await
                .is_none()
            {
                return;
            }
        }
    }

    pub async fn observe_cake(&self, news: &CakeNews, known: &mut KnownCake, now_ms: u64) {
        // A busy database is asked again at the next look; nothing is lost until then.
        let Ok(Some(view)) = self.root.read_cake_view(self.world_id).await else {
            return;
        };
        for line in known.look(news, view, now_ms) {
            let _ = self.states.server_messages.advance_everyone(line);
        }
    }
}
