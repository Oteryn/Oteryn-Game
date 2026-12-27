//! The monster turn itself, over one source of current rows: the fenced
//! transaction of a semantic pass, or the Channel's facts in memory. With facts
//! in memory the turn awaits no database and holds no connection.

use crate::content::QualifiedNativeEntryRoom;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::monster_turn_facts::MonsterTurnFacts;
use crate::durability::spell_item_transaction::SpellItemScopeAuthority;
use crate::durability::{DurabilityError, DurabilityRoot};
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::monster_profile_cycle::{
    ProfileProgress, ProfileSqlResult, commit_prepared_monster_push,
};
use crate::movement::monster_map::{CurrentMonsterMap, PlannedMonsterPush};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use sqlx::pool::PoolConnection;
use sqlx::{Postgres, Transaction};
use std::sync::Arc;

/// The holder of a semantic pass and its deadline.
pub type TurnConnection<'h> = (&'h mut PoolConnection<Postgres>, tokio::time::Instant);

/// Where this turn reads current rows.
pub enum TurnReads<'db> {
    Database {
        tx: Transaction<'db, Postgres>,
        authority: SpellItemScopeAuthority,
    },
    Memory(Arc<MonsterTurnFacts>),
}

impl<'db> TurnReads<'db> {
    pub fn map<'a>(
        &'a mut self,
        runtime: &ChannelRuntimeV1,
        room: &'a QualifiedNativeEntryRoom,
        objects: &'a crate::world_runtime::LocalObjectRuntime,
        native: &'a NativeGameplayState,
    ) -> CurrentMonsterMap<'a, 'db> {
        match self {
            Self::Database { tx, authority } => {
                CurrentMonsterMap::new(tx, authority, runtime, room, objects, native)
            }
            Self::Memory(facts) => {
                CurrentMonsterMap::from_facts(facts, runtime, room, objects, native)
            }
        }
    }

    pub async fn parties(
        &mut self,
        root: &DurabilityRoot,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        required: bool,
    ) -> oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::physical_spell::ReferenceParties{
        match self {
            Self::Database { tx, authority } => {
                crate::gameplay_transport::monster_profile_cycle::physical_spell::read_reference_parties(
                    tx, authority, root, runtime, states, required,
                )
                .await
            }
            Self::Memory(facts) => {
                crate::gameplay_transport::monster_profile_cycle::physical_spell::reference_parties_from_facts(facts, runtime, states, required)
            }
        }
    }

    /// The transaction, for a rule the facts do not cover. The next turn then
    /// runs on the database.
    pub fn database(
        &mut self,
    ) -> Result<(&mut Transaction<'db, Postgres>, &SpellItemScopeAuthority), DurabilityError> {
        match self {
            Self::Database { tx, authority } => Ok((tx, authority)),
            Self::Memory(facts) => {
                facts.require_database();
                Err(DurabilityError::Unavailable)
            }
        }
    }

    pub fn into_transaction(self) -> Result<Transaction<'db, Postgres>, DurabilityError> {
        match self {
            Self::Database { tx, .. } => Ok(tx),
            Self::Memory(facts) => {
                facts.require_database();
                Err(DurabilityError::Unavailable)
            }
        }
    }

    /// A turn only reads: nothing of its transaction is kept.
    pub async fn finish(self) -> Result<(), DurabilityError> {
        match self {
            Self::Database { tx, .. } => tx
                .rollback()
                .await
                .map_err(|_| DurabilityError::Unavailable),
            Self::Memory(_) => Ok(()),
        }
    }

    /// A database turn commits the push it wrote. A memory turn hands its plan
    /// to the caller, which writes it after the guards are released.
    pub async fn finish_push(
        self,
        planned: Option<Box<PlannedMonsterPush>>,
        ground: &oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::LoopGroundCache,
    ) -> Result<Option<ProfileSqlResult>, DurabilityError> {
        let progress = match self {
            Self::Database { tx, .. } => {
                commit_prepared_monster_push(tx, ground).await?;
                ProfileProgress::MonsterPushCommitted
            }
            Self::Memory(_) => {
                ProfileProgress::MonsterPushPlanned(planned.ok_or(DurabilityError::Unavailable)?)
            }
        };
        Ok(Some((None, Vec::new(), Vec::new(), progress)))
    }
}
