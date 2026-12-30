//! Pull the five levers through world-object USE. The fixture supplies terrain only.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    fixture::debug,
    quest_world_callbacks_fixtures as world,
    questpc7_ferumbras_fixtures::{use_at, value, walk},
    questpc7_hoist_story_fixtures::target,
};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::{UseDisposition, decode_use_result};
#[derive(serde::Deserialize)]
pub(super) struct Board {
    first: Position,
    lever: u16,
    marked: u16,
    plain: u16,
    track: String,
}
pub(super) fn board() -> TestResult<Board> {
    Ok(serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/native-facts/column-puzzle.json"
    )))?)
}
impl Board {
    fn at(&self, column: u16, row: u16) -> Position {
        Position {
            x: self.first.x + column,
            y: self.first.y + row,
            ..self.first
        }
    }
    pub(super) fn cells(&self) -> impl Iterator<Item = (Position, u16)> + '_ {
        (0..5).flat_map(move |x| {
            (0..=5).map(move |y| {
                (
                    self.at(x, y),
                    match y {
                        0 => self.lever,
                        1 => self.marked,
                        _ => self.plain,
                    },
                )
            })
        })
    }
    fn check(&self, owner: &ComposedFreshAdmission<'_, '_, '_>, rows: [u16; 5]) -> TestResult {
        for x in 0..5 {
            for y in 1..=5 {
                let id = if rows[usize::from(x)] == y {
                    self.marked
                } else {
                    self.plain
                };
                target(owner, self.at(x, y), id)?;
            }
        }
        Ok(())
    }
    pub(super) async fn play(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        a: &mut AdmittedSession,
        back: Position,
    ) -> TestResult {
        let actor = a.runtime_actor.ok_or("actor")?;
        let owner_session = a.game_session_id;
        let travel = |p| async move {
            owner
                .runtime
                .lock()
                .await
                .place_admitted_respawn(actor, owner_session, Some(world::local(p)), |_| true)
                .map_err(debug)
        };
        travel(self.at(1, 1)).await?;
        self.check(owner, [1; 5])?;
        let mut rows = [1; 5];
        for x in [1, 2, 2, 3] {
            walk(owner, a, self.at(x, 1)).await?;
            let button = self.at(x, 0);
            let command = a.continuity.next_command_id;
            let payload = target(owner, button, self.lever)?;
            assert_eq!(
                use_at(owner, a, button, self.lever).await?,
                UseDisposition::Committed
            );
            rows[usize::from(x)] += 1;
            self.check(owner, rows)?;
            let replay = world::wire(owner, a, command, 2, payload).await?;
            assert_eq!(
                decode_use_result(&replay).map_err(debug)?,
                UseDisposition::Committed
            );
            self.check(owner, rows)?;
        }
        assert_eq!(value(owner, a, &self.track).await?, 0);
        let button = self.at(4, 0);
        assert_eq!(
            use_at(owner, a, button, self.lever).await?,
            UseDisposition::Committed
        );
        self.check(owner, [1; 5])?;
        assert_eq!(value(owner, a, &self.track).await?, 1);
        assert_eq!(
            use_at(owner, a, button, self.lever).await?,
            UseDisposition::Rejected
        );
        self.check(owner, [1; 5])?;
        travel(back).await?;
        Ok(())
    }
}
