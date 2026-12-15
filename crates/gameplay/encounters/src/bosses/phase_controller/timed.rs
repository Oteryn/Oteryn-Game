//! Encounter-local rule state. Callers supply monotonic milliseconds and exact admitted actors.
use oteryn_gameplay_entities::ExactActorRef;

#[derive(Debug)]
pub struct TileWindow {
    ready_at: Vec<u64>,
    presses: usize,
    required: usize,
    cooldown_ms: u64,
    window_ms: u64,
    open_until: u64,
}

impl TileWindow {
    pub fn new(tiles: usize, required: usize, cooldown_ms: u64, window_ms: u64) -> Self {
        Self {
            ready_at: vec![0; tiles],
            presses: 0,
            required,
            cooldown_ms,
            window_ms,
            open_until: 0,
        }
    }

    pub fn close(&mut self) {
        self.presses = 0;
        self.open_until = 0;
    }

    /// Each selector has its own cooldown. Presses during an open window cannot extend it.
    pub fn press(&mut self, tile: usize, now_ms: u64) -> Option<u64> {
        if now_ms < self.open_until {
            return None;
        }
        let ready = self.ready_at.get_mut(tile)?;
        if now_ms < *ready {
            return None;
        }
        *ready = now_ms.saturating_add(self.cooldown_ms);
        self.presses += 1;
        if self.presses < self.required {
            return None;
        }
        self.presses = 0;
        self.open_until = now_ms.saturating_add(self.window_ms);
        Some(self.open_until)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CurseStage {
    First,
    Second,
    Eject,
}

#[derive(Clone, Debug)]
pub struct TransferableCurse {
    holder: Option<(ExactActorRef, u64)>,
    visited: Vec<ExactActorRef>,
    first_ms: u64,
    second_ms: u64,
}

impl TransferableCurse {
    pub fn new(first_ms: u64, second_ms: u64) -> Self {
        Self {
            holder: None,
            visited: Vec::new(),
            first_ms,
            second_ms,
        }
    }

    pub fn start(&mut self, actor: ExactActorRef, now_ms: u64) -> bool {
        if self.holder.is_some() {
            return false;
        }
        self.visited.clear();
        self.assign(actor, now_ms);
        true
    }

    fn assign(&mut self, actor: ExactActorRef, now_ms: u64) {
        self.holder = Some((actor, now_ms));
        self.visited.push(actor);
    }

    pub fn status(&self, now_ms: u64) -> Option<(ExactActorRef, CurseStage)> {
        let (holder, started) = self.holder?;
        let elapsed = now_ms.saturating_sub(started);
        let stage = if elapsed < self.first_ms {
            CurseStage::First
        } else if elapsed < self.first_ms.saturating_add(self.second_ms) {
            CurseStage::Second
        } else {
            CurseStage::Eject
        };
        Some((holder, stage))
    }

    pub fn transfer(&mut self, from: ExactActorRef, to: ExactActorRef, now_ms: u64) -> bool {
        if self.visited.contains(&to)
            || !self
                .status(now_ms)
                .is_some_and(|(holder, stage)| holder == from && stage != CurseStage::Eject)
        {
            return false;
        }
        self.assign(to, now_ms);
        true
    }

    pub fn clear(&mut self) {
        self.holder = None;
        self.visited.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn q115_timed_tiles_cool_independently_and_cannot_extend_open_window() {
        let mut window = TileWindow::new(3, 3, 10, 60);
        assert_eq!(window.press(0, 0), None);
        assert_eq!(window.press(0, 1), None);
        assert_eq!(window.press(1, 1), None);
        assert_eq!(window.press(2, 1), Some(61));
        assert_eq!(window.press(0, 60), None);
        assert_eq!(window.press(0, 61), None);
        assert_eq!(window.press(1, 61), None);
        assert_eq!(window.press(2, 61), Some(121));
    }
}
