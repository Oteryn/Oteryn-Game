//! A row of switches, each moving one marked tile in its own column.
//! The confirmation pull tests the whole board before moving anything.
use super::world_callbacks::{Callback, Position};
use std::sync::LazyLock;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Board {
    quest: String,
    prefix: String,
    track: String,
    stage: Stage,
    first: Position,
    lever: u16,
    pub plain: u16,
    pub marked: u16,
    goal: Vec<usize>,
    message: String,
    sources: Vec<String>,
}

/// The quest stage in which the switches answer. A save that passed the earlier
/// survey before this puzzle existed has the stage and no row for the puzzle.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Stage {
    track: String,
    value: i64,
}

// Invalid embedded content is a build defect, as with the other movement profiles.
#[allow(clippy::expect_used)]
pub static BOARD: LazyLock<Board> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/quests/native-facts/column-puzzle.json"
    ))
    .expect("invalid column puzzle")
});

impl Board {
    pub fn width(&self) -> usize {
        self.goal.len()
    }

    pub fn binding(&self, key: &str) -> Option<(usize, bool)> {
        let (which, branch) = key.strip_prefix(&self.prefix)?.split_once('/')?;
        let index = which.parse::<usize>().ok()?;
        let solved = match branch {
            "pull" => false,
            "confirm" => true,
            _ => return None,
        };
        (index < self.width()).then_some((index, solved))
    }

    pub fn cell(&self, column: usize, row: usize) -> Option<Position> {
        Some(Position {
            x: self.first.x.checked_add(column.try_into().ok()?)?,
            y: self.first.y.checked_add(row.try_into().ok()?)?,
            ..self.first
        })
    }

    pub fn pull(&self, column: usize, rows: &mut [usize]) -> Option<bool> {
        if rows.len() != self.width()
            || column >= rows.len()
            || rows.iter().any(|y| *y >= rows.len())
        {
            return None;
        }
        let solved = rows == self.goal.as_slice();
        if solved {
            rows.fill(0);
        } else {
            rows[column] = (rows[column] + 1) % self.width();
        }
        Some(solved)
    }

    pub(super) fn callbacks(&self) -> Result<Vec<Callback>, String> {
        if !(2..=5).contains(&self.width())
            || self.goal.iter().any(|y| *y >= self.width())
            || self.plain == self.marked
            || self.cell(self.width() - 1, self.width()).is_none()
        {
            return Err("invalid column puzzle geometry".into());
        }
        let mut rows = Vec::new();
        for column in 0..self.width() {
            for branch in ["pull", "confirm"] {
                let solved = branch == "confirm";
                let mut row: Callback = serde_json::from_value(serde_json::json!({
                    "key": format!("{}{column}/{branch}", self.prefix),
                    "quest": self.quest,
                    "trigger": "use",
                    "selector": {"position": self.cell(column, 0), "appearance": self.lever},
                    "reversible": false,
                    "passages": [],
                    "offerings": [],
                    "storage": [{
                        "track": self.stage.track,
                        "minimum": self.stage.value,
                        "maximum": self.stage.value,
                        "set": self.stage.value,
                        "preserve": true
                    }, {
                        "track": self.track,
                        "minimum": -1,
                        "maximum": 0,
                        "set": i64::from(solved)
                    }],
                    "return_on_failure": false,
                    "sources": self.sources
                }))
                .map_err(|e| e.to_string())?;
                if solved {
                    row.effects.player_speech = Some(self.message.clone());
                }
                rows.push(row);
            }
        }
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn column_puzzle_confirms_before_advancing_and_resets_every_column() -> Result<(), String> {
        let mut rows = vec![0; BOARD.width()];
        for (x, y) in BOARD.goal.iter().enumerate() {
            for _ in 0..*y {
                assert_eq!(BOARD.pull(x, &mut rows), Some(false));
            }
        }
        for x in 0..BOARD.width() {
            let mut solved = rows.clone();
            assert_eq!(BOARD.pull(x, &mut solved), Some(true));
            assert_eq!(solved, vec![0; BOARD.width()]);
        }
        assert_eq!(BOARD.pull(BOARD.width(), &mut rows), None);
        let state = crate::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        for row in BOARD.callbacks()? {
            assert!(
                state.catalogue().transition(&row.key).is_some(),
                "{}",
                row.key
            );
        }
        Ok(())
    }
}
