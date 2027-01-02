//! What a World hears about its "A Piece of Cake" event. The stored phase is looked at now and
//! then; every step between two looks is told once. Crystal 201189f
//! data-global/scripts/lib/a_piece_of_cake_config.lua:344-372,456-483 and
//! data-global/scripts/quests/a_piece_of_cake/{actions_cake_bite,globalevents_cake_eating_window,
//! globalevents_stage_check,movements_extraction_spot}.lua.
use serde::Deserialize;

/// The texts and the steps between them. `{name}` marks a value of the event.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CakeNews {
    /// `{golems}` at each full `golem_step`.
    pub golems: String,
    pub golem_step: u16,
    /// `{substances}` and `{golems}` every `progress_every_ms` while both are still collected.
    pub progress: String,
    pub progress_every_ms: u64,
    pub bridge: String,
    /// `{round}`; one text for each of the four rounds, because each names its own layer.
    pub window: [String; 4],
    /// `{bites}` at each full `bite_step` and at `bite_goal`.
    pub bites: String,
    pub bite_step: u16,
    pub bite_goal: u16,
    /// `{bites}` taken when the window closed too early.
    pub time_up: String,
    pub eaten: [String; 4],
    pub bonus: String,
    pub ended: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CakeView {
    pub year: i32,
    /// The save day of the World lies in the event.
    pub open: bool,
    pub substances: u16,
    pub golems: u16,
    /// Absent while the substances and golems are still collected.
    pub phase: Option<CakePhase>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CakePhase {
    /// Layers of the tower that are gone, up to four.
    pub eaten: u8,
    pub window: u64,
    pub eating: bool,
    pub bites: u16,
    pub bonus: bool,
    pub ended: bool,
}

const UNTOUCHED: CakePhase = CakePhase {
    eaten: 0,
    window: 0,
    eating: false,
    bites: 0,
    bonus: false,
    ended: false,
};

/// The last full step at or below `count`; without a step nothing is ever told.
fn full_steps(count: u16, step: u16) -> u16 {
    count
        .checked_rem(step)
        .map_or(0, |rest| count.saturating_sub(rest))
}

impl CakeNews {
    pub fn valid(&self) -> bool {
        let texts = [
            &self.golems,
            &self.progress,
            &self.bridge,
            &self.bites,
            &self.time_up,
            &self.bonus,
            &self.ended,
        ];
        self.golem_step > 0
            && self.bite_step > 0
            && self.bite_goal > 0
            && self.progress_every_ms >= 60_000
            && texts
                .into_iter()
                .chain(&self.window)
                .chain(&self.eaten)
                .all(|text| {
                    !text.trim().is_empty()
                        && text.len() <= 900
                        && !text.chars().any(char::is_control)
                })
    }

    fn bites_told(&self, before: u16, after: u16) -> Option<String> {
        let told = if after >= self.bite_goal {
            self.bite_goal
        } else {
            full_steps(after, self.bite_step)
        };
        (told > before).then(|| self.bites.replace("{bites}", &told.to_string()))
    }

    fn steps(&self, before: &CakeView, after: &CakeView) -> Vec<String> {
        let mut lines = Vec::new();
        let golems = full_steps(after.golems, self.golem_step);
        if golems > before.golems {
            lines.push(self.golems.replace("{golems}", &golems.to_string()));
        }
        let Some(now) = after.phase else {
            return lines;
        };
        if before.phase.is_none() {
            lines.push(self.bridge.clone());
        }
        let old = before.phase.unwrap_or(UNTOUCHED);
        let same_window = now.window == old.window;
        if same_window {
            lines.extend(self.bites_told(old.bites, now.bites));
        }
        if now.eaten > old.eaten {
            let gone = usize::from(old.eaten)..usize::from(now.eaten);
            lines.extend(self.eaten.get(gone).unwrap_or_default().iter().cloned());
        } else if old.eating && !(same_window && now.eating) {
            // A next window has already cleared the count; the last one seen is the closest.
            let bites = if same_window { now.bites } else { old.bites };
            lines.push(self.time_up.replace("{bites}", &bites.to_string()));
        }
        if now.eating && !same_window {
            if let Some(text) = self.window.get(usize::from(now.eaten)) {
                lines.push(text.replace("{round}", &now.eaten.saturating_add(1).to_string()));
            }
            lines.extend(self.bites_told(0, now.bites));
        }
        if now.bonus && !old.bonus {
            lines.push(self.bonus.clone());
        }
        if now.ended && !old.ended {
            lines.push(self.ended.clone());
        }
        lines
    }
}

/// What the players of one Channel already know.
#[derive(Debug, Default)]
pub struct KnownCake {
    seen: Option<CakeView>,
    progress_at_ms: u64,
}

impl KnownCake {
    /// The first look at a year tells nothing old. `now_ms` is any clock that only rises.
    pub fn look(&mut self, news: &CakeNews, view: CakeView, now_ms: u64) -> Vec<String> {
        let before = self.seen.replace(view);
        let Some(before) = before.filter(|before| before.year == view.year) else {
            self.progress_at_ms = now_ms.saturating_add(news.progress_every_ms);
            return Vec::new();
        };
        let mut lines = news.steps(&before, &view);
        if now_ms >= self.progress_at_ms {
            self.progress_at_ms = now_ms.saturating_add(news.progress_every_ms);
            if view.open && view.phase.is_none() {
                lines.push(
                    news.progress
                        .replace("{substances}", &view.substances.to_string())
                        .replace("{golems}", &view.golems.to_string()),
                );
            }
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn news() -> Result<CakeNews, serde_json::Error> {
        serde_json::from_str(
            r#"{"golems":"g{golems}","golem_step":20,
                "progress":"p{substances}/{golems}","progress_every_ms":600000,
                "bridge":"bridge","window":["w{round}a","w{round}b","w{round}c","w{round}d"],
                "bites":"b{bites}","bite_step":100,"bite_goal":1116,"time_up":"late{bites}",
                "eaten":["one","two","three","all"],"bonus":"bonus","ended":"ended"}"#,
        )
    }

    fn collected(substances: u16, golems: u16) -> CakeView {
        CakeView {
            year: 2026,
            open: true,
            substances,
            golems,
            phase: None,
        }
    }

    fn tower(eaten: u8, window: u64, eating: bool, bites: u16) -> CakeView {
        CakeView {
            phase: Some(CakePhase {
                eaten,
                window,
                eating,
                bites,
                ..UNTOUCHED
            }),
            ..collected(200, 200)
        }
    }

    #[test]
    fn the_first_look_and_an_unchanged_phase_are_no_news() -> Result<(), serde_json::Error> {
        let news = news()?;
        assert!(news.valid());
        let mut known = KnownCake::default();
        assert!(known.look(&news, tower(2, 7, true, 640), 0).is_empty());
        assert!(known.look(&news, tower(2, 7, true, 640), 1).is_empty());
        // A new year starts over and does not repeat the bridge.
        let next = CakeView {
            year: 2027,
            ..tower(0, 0, false, 0)
        };
        assert!(known.look(&news, next, 2).is_empty());
        Ok(())
    }

    #[test]
    fn the_collection_tells_each_step_and_its_progress_while_open() -> Result<(), serde_json::Error>
    {
        let news = news()?;
        let mut known = KnownCake::default();
        assert!(known.look(&news, collected(3, 18), 0).is_empty());
        assert!(known.look(&news, collected(3, 19), 10).is_empty());
        assert_eq!(known.look(&news, collected(3, 41), 20), ["g40"]);
        assert_eq!(known.look(&news, collected(9, 41), 600_000), ["p9/41"]);
        assert!(known.look(&news, collected(9, 41), 1_199_999).is_empty());
        let closed = CakeView {
            open: false,
            ..collected(9, 41)
        };
        assert!(known.look(&news, closed, 1_200_000).is_empty());
        assert_eq!(
            known.look(&news, tower(0, 0, false, 0), 1_200_001),
            ["g200", "bridge"]
        );
        Ok(())
    }

    #[test]
    fn a_window_tells_its_bites_and_how_it_closed() -> Result<(), serde_json::Error> {
        let news = news()?;
        let mut known = KnownCake::default();
        let mut look = |view| known.look(&news, view, 1);
        assert!(look(tower(0, 0, false, 0)).is_empty());
        assert_eq!(look(tower(0, 1, true, 1)), ["w1a"]);
        assert_eq!(look(tower(0, 1, true, 205)), ["b200"]);
        assert!(look(tower(0, 1, true, 299)).is_empty());
        assert_eq!(look(tower(0, 1, false, 299)), ["late299"]);
        assert_eq!(look(tower(0, 2, true, 1)), ["w1a"]);
        assert_eq!(look(tower(1, 2, false, 1116)), ["b1116", "one"]);
        assert_eq!(look(tower(1, 3, true, 1)), ["w2b"]);
        // The window closed and the next one opened between two looks.
        assert_eq!(look(tower(1, 4, true, 100)), ["late1", "w2b", "b100"]);
        assert_eq!(look(tower(2, 5, true, 3)), ["two", "w3c"]);
        assert_eq!(look(tower(3, 5, false, 1116)), ["b1116", "three"]);
        assert_eq!(look(tower(3, 6, true, 1116)), ["w4d", "b1116"]);
        assert_eq!(look(tower(4, 6, false, 1116)), ["all"]);
        Ok(())
    }

    #[test]
    fn the_bonus_and_the_end_are_told_once() -> Result<(), serde_json::Error> {
        let news = news()?;
        let mut known = KnownCake::default();
        let done = tower(4, 6, false, 1116);
        assert!(known.look(&news, done, 1).is_empty());
        let after = |bonus, ended| CakeView {
            phase: done.phase.map(|phase| CakePhase {
                bonus,
                ended,
                ..phase
            }),
            ..done
        };
        assert_eq!(known.look(&news, after(true, false), 2), ["bonus"]);
        assert_eq!(known.look(&news, after(true, true), 3), ["ended"]);
        assert!(known.look(&news, after(true, true), 4).is_empty());
        Ok(())
    }
}
