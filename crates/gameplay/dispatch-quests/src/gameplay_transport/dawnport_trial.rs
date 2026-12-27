//! S16c: Dawnport vocation trial tiles on the committed step-in.
//!
//! Crystal 201189f8 `data-global/scripts/movements/others/dawnport_vocation_trial.lua`:
//! the trial action ids are the keys of `vocationTrials` (lines 26-172: 25005 sorcerer,
//! 25006 druid, 25007 paladin, 25008 knight, 25000 monk); `onStepIn` (lines 323-355) refuses
//! the current vocation and level 20 or more (line 334), then calls `changeVocation`
//! (`data-global/lib/others/dawnport.lua:26-120`), which re-levels magic level and skills and
//! refills the pools above level 8. Stepping on another trial tile switches back.
//!
//! Only the vocation conversion is admitted here; the trial's items, outfit and spell list
//! (lines 205-321) have no audited Game owner yet and are not granted.

use crate::foundation::{GameSessionId, MovementPositionSnapshot};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::overlay::TilePos;
use crate::map::view::{MapFacts, placement_key};

pub fn trial_vocation(action: u16) -> Option<&'static str> {
    TRIAL
        .actions
        .iter()
        .find(|(id, _)| *id == action)
        .map(|(_, vocation)| *vocation)
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static TRIAL_TRAINING_UNRESOLVED: std::cell::Cell<bool>;
    pub static TRIAL_INSTALL_UNRESOLVED: std::cell::Cell<bool>;
}

/// Releases the last-position hold however the trial ends.
pub struct TrialHold<'a>(
    pub &'a std::sync::Mutex<std::collections::HashSet<GameSessionId>>,
    pub GameSessionId,
);

impl Drop for TrialHold<'_> {
    fn drop(&mut self) {
        if let Ok(mut held) = self.0.lock() {
            held.remove(&self.1);
        }
    }
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// The one trial action id among the entered tile's visible ground placements.
    pub fn entered_trial(&self, entered: MovementPositionSnapshot) -> Option<&'static str> {
        let map = self.bundle_map()?;
        let p = entered.position();
        let at = TilePos {
            x: p.x.try_into().ok()?,
            y: p.y.try_into().ok()?,
            floor: i8::try_from(p.floor).ok()?.checked_neg()?,
        };
        let base = map.overlay.base().tile(at.x, at.y, at.floor)?;
        let mut trials = (0..base.depths().iter().filter(|d| **d == 0).count()).filter_map(|o| {
            let key = placement_key(at, u8::try_from(o).ok()?)?;
            (!map.facts.base_hidden(key))
                .then(|| map.facts.action_at(key))
                .flatten()
                .and_then(trial_vocation)
        });
        let vocation = trials.next()?;
        trials.next().is_none().then_some(vocation)
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrialContent {
    #[serde(borrow)]
    pub actions: [(u16, &'static str); 5],
    pub level_limit: u32,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static TRIAL: std::sync::LazyLock<TrialContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/quests/dawnport-trials.json"
    ))
    .expect("invalid quests/dawnport-trials content")
});

#[test]
pub fn load_trial_content() {
    assert!(TRIAL.actions.windows(2).all(|p| p[0].0 < p[1].0));
}
