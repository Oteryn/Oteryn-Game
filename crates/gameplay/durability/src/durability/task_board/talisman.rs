//! The Task Board owner's read-only talisman projection. Equipment custody, the
//! active bounty and the four existing quest tracks are read under the caller's
//! current Character root lock; a missing board never activates a weekly task.

use std::collections::BTreeMap;

use oteryn_gameplay_quests::quest::task_board::{
    self,
    full::{BountyStatus, TaskBoardData, WantedKills},
};
use sqlx::{Postgres, Row, Transaction};

use super::super::character_authority::ReconciledCharacterAuthority;
use super::super::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence, observe_gameplay_fence,
};
use super::super::runtime_scope_assignment::NodeIncarnationProof;
use super::super::{DurabilityError, DurabilityRoot};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BountyTalismanSnapshot {
    race: Option<String>,
    bonuses: [i64; 4],
    elite: bool,
    completion_dust: u32,
    selection_serial: u64,
}

// The statements, for `concat!` with their row lock.
macro_rules! board_sql {
    () => {
        "SELECT body,uuid_send(world_id) AS world FROM game_character_task_boards \
         WHERE character_id=encode($1,'hex')::uuid"
    };
}
macro_rules! levels_sql {
    () => {
        "SELECT track_key,value FROM game_character_quest_tracks \
         WHERE character_id=encode($1,'hex')::uuid AND track_key=ANY($2::text[]) \
         ORDER BY track_key LIMIT 4"
    };
}
macro_rules! item_sql {
    () => {
        "SELECT i.definition_family,i.definition_production_key,i.lifecycle, \
         uuid_send(i.world_id) AS item_world,uuid_send(s.world_id) AS slot_world \
         FROM game_character_equipment_slots s JOIN game_item_instances i USING(item_instance_id) \
         WHERE s.character_id=encode($1,'hex')::uuid AND s.slot=10"
    };
}

impl BountyTalismanSnapshot {
    #[must_use]
    pub fn from_board(
        data: &TaskBoardData,
        tracks: &BTreeMap<String, i64>,
        equipped: bool,
    ) -> Self {
        let Some(active) = data.bounty.active.as_ref().filter(|active| {
            data.bounty.state == BountyStatus::Active && active.current < active.required
        }) else {
            return Self::default();
        };
        Self {
            race: Some(active.race.clone()),
            elite: active.elite,
            selection_serial: data.bounty.selection_serial,
            completion_dust: if active.elite
                && active.current.checked_add(1) == Some(active.required)
            {
                active.dust
            } else {
                0
            },
            bonuses: data.active_talisman_bonuses(tracks, &active.race, equipped),
        }
    }

    pub fn elite_race(&self) -> Option<&str> {
        self.elite.then_some(self.race.as_deref()).flatten()
    }
    pub fn elite(&self, race: &str) -> bool {
        self.elite_race() == Some(race)
    }
    pub fn selection_serial(&self) -> u64 {
        self.selection_serial
    }
    pub fn completion_dust(&self, race: &str) -> u32 {
        if self.elite(race) {
            self.completion_dust
        } else {
            0
        }
    }

    #[must_use]
    pub fn bonuses(&self, race: &str) -> [i64; 4] {
        if self.race.as_deref() == Some(race) {
            self.bonuses
        } else {
            [0; 4]
        }
    }
}

/// The caller must already hold the current gameplay/Item authority and Character
/// root lock in this transaction. This is shared by combat and the Bestiary writer.
pub async fn read_talisman_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    fence: CurrentCharacterGameplayFence,
) -> Result<BountyTalismanSnapshot, DurabilityError> {
    read_talisman_for_character(
        tx,
        fence.character_id.as_bytes(),
        fence.runtime_scope.world_id().as_bytes(),
    )
    .await
}

/// [`read_talisman_in_transaction`] for a look: the same projection from one snapshot.
pub(in crate::durability) async fn observe_talisman(
    tx: &mut Transaction<'_, Postgres>,
    fence: CurrentCharacterGameplayFence,
) -> Result<BountyTalismanSnapshot, DurabilityError> {
    let character = fence.character_id.as_bytes();
    let world = fence.runtime_scope.world_id();
    let world = world.as_bytes();
    let Some(data) = read_board(tx, character, world, board_sql!()).await? else {
        return Ok(BountyTalismanSnapshot::default());
    };
    read_talisman(tx, character, world, &data, [levels_sql!(), item_sql!()]).await
}

/// A timer continuation already holds the Item owner's current Character/root
/// proof. Its read fence has no progression-revision field, which this read does
/// not consume; never manufacture a revision just to project equipment effects.
pub async fn read_talisman_in_item_transaction(
    tx: &mut Transaction<'_, Postgres>,
    fence: super::super::item_transfer::CurrentCharacterItemFence,
) -> Result<BountyTalismanSnapshot, DurabilityError> {
    read_talisman_for_character(
        tx,
        fence.character_id.as_bytes(),
        fence.runtime_scope.world_id().as_bytes(),
    )
    .await
}

async fn read_talisman_for_character(
    tx: &mut Transaction<'_, Postgres>,
    character: &[u8; 16],
    world: &[u8; 16],
) -> Result<BountyTalismanSnapshot, DurabilityError> {
    let board = concat!(board_sql!(), " FOR UPDATE");
    let Some(data) = read_board(tx, character, world, board).await? else {
        return Ok(BountyTalismanSnapshot::default());
    };
    let statements = [
        concat!(levels_sql!(), " FOR UPDATE"),
        concat!(item_sql!(), " FOR UPDATE OF i"),
    ];
    read_talisman(tx, character, world, &data, statements).await
}

/// The same projection for a copy in memory, which writes nothing from it: no row is locked. With
/// it the kills that the board counts.
pub(in crate::durability) async fn observe_board(
    tx: &mut Transaction<'_, Postgres>,
    character: &[u8; 16],
    world: &[u8; 16],
) -> Result<(BountyTalismanSnapshot, WantedKills), DurabilityError> {
    let Some(data) = read_board(tx, character, world, board_sql!()).await? else {
        return Ok(Default::default());
    };
    let statements = [levels_sql!(), item_sql!()];
    let talisman = read_talisman(tx, character, world, &data, statements).await?;
    // The reader may be a read-only look, which cannot take the lock of `game_task_board_period`.
    let period: Option<i64> = if data.weekly.as_ref().is_some_and(|board| !board.finished) {
        sqlx::query_scalar("SELECT game_task_board_period_observed(encode($1,'hex')::uuid)")
            .bind(world.as_slice())
            .fetch_one(&mut **tx)
            .await?
    } else {
        None
    };
    Ok((talisman, data.wanted_kills(period)))
}

async fn read_board(
    tx: &mut Transaction<'_, Postgres>,
    character: &[u8; 16],
    world: &[u8; 16],
    statement: &'static str,
) -> Result<Option<TaskBoardData>, DurabilityError> {
    let row = sqlx::query(statement)
        .bind(character.as_slice())
        .fetch_optional(&mut **tx)
        .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    if row.try_get::<Vec<u8>, _>("world")? != world.as_slice() {
        return Err(DurabilityError::InvalidStoredState);
    }
    serde_json::from_value(row.try_get("body")?)
        .map(Some)
        .map_err(|_| DurabilityError::InvalidStoredState)
}

async fn read_talisman(
    tx: &mut Transaction<'_, Postgres>,
    character: &[u8; 16],
    world: &[u8; 16],
    data: &TaskBoardData,
    [tracks_of, extra_slot]: [&'static str; 2],
) -> Result<BountyTalismanSnapshot, DurabilityError> {
    let character = character.as_slice();
    if data.bounty.state != BountyStatus::Active {
        return Ok(BountyTalismanSnapshot::default());
    }
    let levels = sqlx::query(tracks_of)
        .bind(character)
        .bind(task_board::TALISMAN_PATHS.as_slice())
        .fetch_all(&mut **tx)
        .await?;
    let mut tracks = BTreeMap::new();
    for level in levels {
        let value: i64 = level.try_get("value")?;
        if !(0..=task_board::TALISMAN_MAX_LEVEL).contains(&value) {
            return Err(DurabilityError::InvalidStoredState);
        }
        tracks.insert(level.try_get("track_key")?, value);
    }
    // Crystal player.cpp:9913-9916: item 51978 must occupy the extra/ammo slot.
    // Slot custody can only change while its Character root is held. Lock the
    // item itself as the existing equipment reader does, without changing custody.
    let item = sqlx::query(extra_slot)
        .bind(character)
        .fetch_optional(&mut **tx)
        .await?;
    let equipped = if let Some(item) = item {
        item.try_get::<i16, _>("lifecycle")? == 1
            && item.try_get::<String, _>("definition_family")? == "Item"
            && item.try_get::<String, _>("definition_production_key")? == task_board::TALISMAN_ITEM
            && item.try_get::<Vec<u8>, _>("item_world")? == world.as_slice()
            && item.try_get::<Vec<u8>, _>("slot_world")? == world.as_slice()
    } else {
        false
    };
    Ok(BountyTalismanSnapshot::from_board(data, &tracks, equipped))
}

impl DurabilityRoot {
    pub async fn read_bounty_talisman(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
    ) -> Result<BountyTalismanSnapshot, CharacterProgressionError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        let node = node.clone();
        self.run_look_in_turn(recovery, move |tx| {
            Box::pin(async move {
                if let Err(error) = observe_gameplay_fence(tx, &fence, &node).await? {
                    return Ok(Err(error));
                }
                let snapshot = observe_talisman(tx, fence).await?;
                Ok(Ok(snapshot))
            })
        })
        .await?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_gameplay_quests::quest::task_board::full::BountyTask;

    #[test]
    fn task_board_preserves_pre_winter_dust_from_a_saved_offer() -> Result<(), serde_json::Error> {
        let mut board = TaskBoardData::default();
        board.bounty.state = BountyStatus::Active;
        board.bounty.active = Some(BountyTask {
            content_generation: None,
            rarity_bonus_raised_grade: None,
            elite: true,
            dust: 40,
            race: "oteryn:creature.rat".to_owned(),
            required: 3,
            current: 2,
            experience: 48_000,
            points: 24,
            grade: 3,
            difficulty: 0,
            slot: 0,
        });
        let reloaded = serde_json::from_slice(&serde_json::to_vec(&board)?)?;
        let snapshot = BountyTalismanSnapshot::from_board(&reloaded, &BTreeMap::new(), false);
        assert_eq!(snapshot.completion_dust("oteryn:creature.rat"), 40);
        Ok(())
    }

    #[test]
    fn talisman_requires_equipped_extra_slot_and_active_matching_bounty() -> Result<(), &'static str>
    {
        let mut board = TaskBoardData::default();
        let tracks = [
            (task_board::TALISMAN_DAMAGE.to_owned(), 1),
            (task_board::TALISMAN_BESTIARY.to_owned(), 355),
            (task_board::SELECTED.to_owned(), 1),
        ]
        .into();
        assert_eq!(
            BountyTalismanSnapshot::from_board(&board, &tracks, true)
                .bonuses("oteryn:creature.rat"),
            [0; 4]
        );
        board.bounty.state = BountyStatus::Active;
        board.bounty.active = Some(BountyTask {
            content_generation: None,
            rarity_bonus_raised_grade: None,
            elite: false,
            dust: 0,
            race: "oteryn:creature.rat".to_owned(),
            required: 25,
            current: 24,
            experience: 1850,
            points: 25,
            grade: 0,
            difficulty: 0,
            slot: 0,
        });
        assert_eq!(
            BountyTalismanSnapshot::from_board(&board, &tracks, false)
                .bonuses("oteryn:creature.rat"),
            [0; 4]
        );
        let snapshot = BountyTalismanSnapshot::from_board(&board, &tracks, true);
        assert_eq!(snapshot.bonuses("oteryn:creature.rat"), [300, 0, 0, 10_000]);
        assert_eq!(snapshot.bonuses("oteryn:creature.cave_rat"), [0; 4]);
        board.bounty.state = BountyStatus::Completed;
        assert_eq!(
            BountyTalismanSnapshot::from_board(&board, &tracks, true)
                .bonuses("oteryn:creature.rat"),
            [0; 4]
        );
        // A frozen lethal-hit snapshot survives the task's completing credit.
        assert_eq!(snapshot.bonuses("oteryn:creature.rat"), [300, 0, 0, 10_000]);
        board.bounty.state = BountyStatus::Active;
        let active = board.bounty.active.as_mut().ok_or("active bounty")?;
        active.elite = true;
        active.dust = 8;
        let elite = BountyTalismanSnapshot::from_board(&board, &tracks, false);
        assert!(elite.elite("oteryn:creature.rat"));
        assert!(!elite.elite("oteryn:creature.cave_rat"));
        assert_eq!(elite.completion_dust("oteryn:creature.rat"), 8);
        assert_eq!(elite.bonuses("oteryn:creature.rat"), [0; 4]);
        board.bounty.state = BountyStatus::Completed;
        assert!(
            !BountyTalismanSnapshot::from_board(&board, &tracks, false)
                .elite("oteryn:creature.rat")
        );
        Ok(())
    }
}
