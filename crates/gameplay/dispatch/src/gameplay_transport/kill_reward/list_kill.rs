//! The corpse of an ordinary kill, open to its killer before it is saved (channel memory save
//! design 8.3).
//!
//! The settle of the kill plans the loot as it always did, gives the corpse and every item its
//! final id, puts them into the list and binds the corpse at once. Their MINT is saved in the
//! background. Whatever this route is not sure about keeps the route of today, where the settle
//! commits the MINT itself.
//!
//! A corpse that decays by its time alone does not even enter the list. It lies in memory, and its
//! MINT is recorded when somebody first touches it: takes from it, throws into it, moves or skins
//! it, or opens a bag in it. That MINT saves the whole corpse, atomically before what is taken.
//! One that nobody touches ends in memory and was never written. Rare loot is saved at once.
use super::super::channel_journal::ChannelJournal;
use super::{
    CreatureDeathBestiaryInput, CreatureRewardRow, DurabilityError, DurableKillSettle,
    PendingKillSettlement, bind_settled_corpse,
};
use crate::combat::{KillCorpse, LootDefinitionRef, LootTableDefinition, RecordedCorpseLoot};
use crate::durability::item_mint::ItemMintError;
use crate::durability::item_mint::queued::{
    KillCorpseFacts, KillCorpseRoom, PlannedKillCorpse, UnsavedRoots,
};

/// Loot with at most this chance asks for the early save. One in a hundred.
const RARE_LOOT_PPM: u32 = 10_000;

/// Where the corpse of a kill goes.
pub(super) enum CorpseRoute {
    /// The settle commits it, as without the list.
    Commit,
    /// Unsaved corpses take the room. They are saved first, and the kill is settled then.
    Wait,
    /// The list may take it, and this was read on the way.
    List(KillCorpseFacts),
}

impl DurableKillSettle<'_, '_, '_, '_> {
    /// Before the loot of `entry` is planned, under the spell lane. `kill` is `None` for a kill
    /// without a corpse container.
    pub(super) async fn corpse_route(
        &self,
        entry: &PendingKillSettlement,
        kill: Option<KillCorpse<'_>>,
    ) -> Result<CorpseRoute, DurabilityError> {
        let Some(journal) = self.early_journal(entry) else {
            return Ok(CorpseRoute::Commit);
        };
        let Some(request) = kill.and_then(|kill| kill.request().ok()) else {
            return Ok(CorpseRoute::Commit);
        };
        let facts = self
            .admission
            .root
            .read_kill_corpse_room(
                self.admission.character,
                self.admission.holder,
                self.fence.character_id,
                &request,
            )
            .await
            .map_err(|error| match error {
                ItemMintError::Unavailable(error) => error,
                _ => DurabilityError::CommitRejected,
            })?;
        if let Some(room) = &facts.room {
            let unsaved = unsaved_roots(journal, &request.ground.spatial_position);
            if room.from_memory(unsaved.on_cell).is_some() {
                return Ok(CorpseRoute::List(facts));
            }
            if !room.fits(unsaved) && unsaved.corpses > 0 {
                // A MINT now would take the room that the unsaved ones were promised.
                journal.save_early();
                return Ok(CorpseRoute::Wait);
            }
            if room.fits(unsaved) {
                return Ok(CorpseRoute::List(facts));
            }
        }
        Ok(CorpseRoute::List(KillCorpseFacts {
            room: None,
            ..facts
        }))
    }

    /// The list, for an ordinary kill of this session. Quests, bosses, world events and everything
    /// else that writes in or behind the transaction of the corpse keep that transaction.
    pub(super) fn early_journal(&self, entry: &PendingKillSettlement) -> Option<&ChannelJournal> {
        let journal: &ChannelJournal = self.admission.states.journal.get()?;
        let principal = &entry.facts.principal;
        // As every item action from memory.
        let channel = matches!(
            entry.facts.death.runtime_scope(),
            crate::foundation::RuntimeScopeRefV1::Channel { .. }
        );
        let own = principal.character.as_bytes() == self.fence.character_id.as_bytes()
            && principal.session == self.fence.game_session_id
            && principal.lease_generation == self.fence.character_lease_generation
            && entry.facts.top_damage_character == principal.character;
        let event = entry.world_encounter.is_some()
            || entry.seasonal_boss.is_some()
            || entry.spider_death.is_some()
            || entry.mummy_death.is_some()
            || entry.world_change.is_some()
            || entry.echo.is_some()
            || entry.facts.bank_robbery.is_some();
        let boss = entry.ground.boss_spawn.is_some()
            || entry.boss_reward.is_some()
            || entry.boss_achievements.is_some()
            || entry.bosstiary_only.is_some()
            || entry.activity_death.is_some()
            || entry.death_outfit.is_some()
            || entry.death_outfit_grant.is_some();
        // Both are captured for every death, with nothing in them when no quest asks for it.
        let quest = entry
            .objectives
            .as_ref()
            .is_some_and(|objectives| !objectives.is_empty())
            || entry
                .grizzly
                .as_ref()
                .is_some_and(|captured| captured.has_credit())
            || entry.source_death_pending
            || entry.source_completion.is_some()
            || entry.source_callback_loot.is_some()
            || entry.encounter_experience.is_some()
            || entry.soulpit_experience.is_some();
        let bound = self
            .admission
            .progression_binding(self.fence.game_session_id)
            .is_some();
        (journal.is_on() && channel && own && bound && !event && !boss && !quest).then_some(journal)
    }

    /// Put the corpse into the list and show it. `None`: nothing was shown, and the settle commits
    /// the corpse. A repeated settle finds the one that was recorded and makes no second.
    pub(super) async fn record_corpse(
        &self,
        entry: &PendingKillSettlement,
        room: Option<KillCorpseRoom>,
        kill: Option<KillCorpse<'_>>,
        table: Option<(&LootDefinitionRef, &LootTableDefinition)>,
        inflight_before: usize,
    ) -> Option<RecordedCorpseLoot> {
        if let Some(recorded) = entry.recorded_corpse.get() {
            return Some(recorded.clone());
        }
        let (room, kill, table) = (room?, kill?, table?);
        let journal = self.early_journal(entry)?;
        let new_id = || crate::operator_files::uuid_v7().ok();
        let (planned, recorded) = kill
            .plan(table, inflight_before, room.clone(), new_id)
            .ok()?;
        let unsaved = unsaved_roots(journal, &entry.ground.spatial_position);
        let is_rare = has_rare_loot(table.1, &recorded);
        let stages = room.from_memory(unsaved.on_cell).filter(|_| !is_rare);
        let queued = |planned: PlannedKillCorpse| {
            planned
                .into_queued(&self.fence.item_fence(), self.admission.spell_lane.clone())
                .ok()
        };
        let is_held = stages.is_some();
        match stages {
            Some(stages) => journal
                .hold_kill_corpse(
                    queued(planned.shown_from_memory())?,
                    stages,
                    room.stored_corpses(),
                )
                .ok()?,
            None if room.fits(unsaved) => journal.record_kill_corpse(queued(planned)?).ok()?,
            None => return None,
        }
        // No await between the record and this, so a cancelled settle cannot forget it.
        let _ = entry.recorded_corpse.set(recorded.clone());
        // The others may loot it a while after its save, so a shared kill is saved early.
        if !is_held && (entry.damage_shares.len() > 1 || is_rare) {
            journal.save_early();
        }
        // The end of the settle binds it again and reports what may be wrong.
        let bound = Ok(Some(recorded.corpse.clone()));
        let _ = bind_settled_corpse(&mut *self.admission.runtime.lock().await, entry, &bound);
        Some(recorded)
    }

    /// Whether the body holds no loot by its item rules. It lies as an ordinary item.
    pub(super) fn is_plain_body(&self, row: Option<&CreatureRewardRow>) -> bool {
        row.and_then(|row| row.corpse_item.as_ref())
            .and_then(|body| {
                self.admission
                    .active_generation?
                    .native_gameplay()?
                    .item_policy(&body.production_key, &body.revision_ref)
            })
            .is_some_and(|policy| {
                policy.record().semantics.container
                    == crate::content::ReferenceItemField::NotApplicable
            })
    }

    /// What the corpse of an ordinary kill is made of. `None` for a body that is no container, a
    /// boss, and remains that a quest tool reads.
    pub(super) fn listed_corpse<'e>(
        &self,
        entry: &'e PendingKillSettlement,
        row: &'e CreatureRewardRow,
        bestiary: &'e CreatureDeathBestiaryInput,
    ) -> Option<KillCorpse<'e>> {
        self.early_journal(entry)?;
        let item = row.corpse_item.as_ref()?;
        (row.loot_table_ref.is_some()
            && row.boss.is_none()
            && bestiary.corpse_source.is_none()
            && !self.is_plain_body(Some(row)))
        .then_some(KillCorpse {
            facts: &entry.facts,
            ground: &entry.ground,
            item,
            bestiary,
        })
    }
}

fn unsaved_roots(journal: &ChannelJournal, cell: &[u8]) -> UnsavedRoots {
    let corpses = journal.unsaved_corpses();
    let held = journal.held_corpses();
    let drops = journal.unsaved_drops();
    UnsavedRoots {
        corpses: corpses.len(),
        // One that lies in memory alone takes no place of the scope, but one on its cell.
        on_cell: corpses
            .iter()
            .chain(&held)
            .filter(|corpse| corpse.cell == cell)
            .count()
            + drops
                .iter()
                .filter(|drop| drop.item.ground.spatial_position == cell)
                .count(),
    }
}

fn has_rare_loot(table: &LootTableDefinition, recorded: &RecordedCorpseLoot) -> bool {
    recorded.committed_loot.iter().any(|(_, item, _)| {
        table.entries.iter().any(|entry| {
            entry.item.production_key == item.production_key
                && entry
                    .probability_ppm
                    .is_some_and(|chance| chance <= RARE_LOOT_PPM)
        })
    })
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    use crate::combat::{CommittedCorpseLoot, LootSelectionAlgorithm, LootTableEntry};
    use crate::durability::item_mint::CommittedItemMint;

    fn named(key: &str) -> LootDefinitionRef {
        LootDefinitionRef {
            family: "Item".into(),
            production_key: key.into(),
            revision_ref: "r1".into(),
        }
    }

    /// What is rare is decided by the table that was rolled. A guaranteed item is not.
    #[test]
    fn only_loot_of_a_small_chance_asks_for_the_early_save() {
        let entry = |key: &str, probability_ppm| LootTableEntry {
            item: named(key),
            min_count: 1,
            max_count: 1,
            probability_ppm,
            details: Default::default(),
        };
        let table = LootTableDefinition {
            algorithm: LootSelectionAlgorithm::IndependentBernoulliPpm,
            entries: vec![
                entry("coin", Some(900_000)),
                entry("sword", Some(RARE_LOOT_PPM)),
                entry("token", None),
            ],
        };
        let mint = |seed| CommittedItemMint {
            transaction_id: [seed; 16],
            event_id: [seed; 16],
            item_instance_id: [seed; 16],
            occurred_at_unix_ms: 1,
            envelope_sha256: [seed; 32],
        };
        let holding = |keys: &[&str]| RecordedCorpseLoot {
            corpse: CommittedCorpseLoot {
                corpse: mint(1),
                entries: Vec::new(),
            },
            committed_loot: keys.iter().map(|key| (mint(2), named(key), 1)).collect(),
        };
        assert!(!has_rare_loot(&table, &holding(&[])));
        assert!(!has_rare_loot(&table, &holding(&["coin", "token"])));
        assert!(has_rare_loot(&table, &holding(&["coin", "sword"])));
    }
}
