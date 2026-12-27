//! Default-constructed Channel session state owned by the gameplay transport.

use super::channel_journal::{CarriedWrite, CorpseWrite, Corpses, Unsaved};
use super::item_use::from_memory::SAVED_BEFORE_COMMAND;
use super::owner_copy::{Part, Whose, Writing};
use super::{
    FenceHolders, PremiumSessions, ProgressionSessions, QuestSession, actor_spell,
    appearance_change, attack, chat_intent, connection::AdmittedSession, input_gate, last_position,
    level_up_live, loop_move, map_door, newhaven_travel, npc_command, tutorial_session,
};
use crate::durability::imbuement::ImbuementElapsed;
use crate::durability::spell_items_abi::DurableInventoryConsumption;
use crate::foundation::GameSessionId;
use tokio::sync::Mutex;

/// Channel-local session state; keep fields sorted by name.
#[derive(Default)]
pub struct ChannelSessionStates {
    pub(super) admission_queue: std::sync::Mutex<super::admission_queue::AdmissionWaitQueue>,
    /// Independent mutable Map facts for one source-qualified Instance.
    pub(super) analyser: std::sync::Arc<super::analyser::AnalyserStreams>,
    /// APP-3: the appearance-change command state of each session, forgotten with the session.
    pub appearance_commands: appearance_change::AppearanceCommands,
    pub(super) arena_matches: super::arena_match::Matches,
    /// The Channel owner's attack targets, fight modes and in-fight deadlines (ATTACK-1b).
    /// Always locked after `runtime` and `spell_states`, never before.
    pub attack: Mutex<attack::ChannelAttackStates>,
    /// Leaf cursor map: scheduler positions only, never durable authority.
    pub(super) background_cursors:
        std::sync::Mutex<std::collections::BTreeMap<&'static str, usize>>,
    /// When each `step_blocked` cause last logged.
    pub(super) blocked_step_log: super::paced_movement::BlockedStepLog,
    /// Shared activity owner installed by the boss instance composition root.
    pub boss_activity_handoff: super::BossActivityHandoffSlot,
    /// Pending achievement work from a prior process was drained for this owner.
    pub(super) boss_achievement_reconciled: std::sync::atomic::AtomicBool,
    /// Shared weak browse containers live only while a connection holds a view.
    pub(super) browse_fields: super::container_view::browse_cache::BrowseFields,
    /// Optional local informational publication; never an admission authority.
    pub(super) bulletin_source: Option<std::sync::Arc<super::bulletin::BulletinSource>>,
    pub(super) cake_bonus: super::cake_event::BonusCache,
    /// Immutable Cake source geometry derived from the active bundle, never custody.
    pub(super) cake_sources: super::cake_event::SourceCache,
    pub casts: std::sync::OnceLock<super::cast::CastNode>,
    /// CHAT-WIRE-1: speaker name, spam limiter and queued lines of each chatting session.
    pub chat: chat_intent::ChatRuntime,
    /// P22d: settled kills of tracked creatures awaiting a domain 98 refresh. A leaf lock.
    pub(super) cyclopedia_tracker_refresh: super::cyclopedia_tracker::TrackerRefresh,
    pub(super) daily_rewards: super::daily_reward::DailyRewardSessions,
    pub(super) guild_stone_moves: super::adventurers_stone::GuildStoneMoves,
    pub(super) dawnport_departures: super::dawnport_departure::Departures,
    /// S16c: sessions whose Dawnport trial build commit awaits live installation; their last
    /// position capture is held like a retained NPC vocation choice. A leaf lock.
    pub(super) dawnport_trials: std::sync::Mutex<std::collections::HashSet<GameSessionId>>,
    /// Deaths whose settlement waits for the write connection, shared with the activity scopes.
    pub(super) death_handovers:
        std::sync::Arc<super::composed_admission::death_handover::DeathHandovers>,
    /// SESSION-INGRESS-1: the ordered command stream and latest terminal result per session.
    pub command_ingress: super::session_ingress::SessionCommands,
    /// The releases holding each write fence of the slot (CHARM-DESC-FENCE-LEASE step c).
    pub fence_holders: FenceHolders,
    pub(super) game_reconnect_key:
        Option<std::sync::Arc<super::game_reconnect_key::GameReconnectKey>>,
    /// IDLEKICK: operator thresholds, shared by every connection served by this owner.
    pub gameplay_idle_policy: super::connection::GameplayIdlePolicy,
    /// RAIDS-GLOBAL: copies of the idle owner's facts, removed with the session.
    pub(super) gameplay_idle_presence: super::gameplay_idle_presence::GameplayIdlePresence,
    pub(super) grizzly_boss: super::grizzly_boss::GrizzlyBossSessions,
    /// What the experience of ordinary kills depends on, read at most every three seconds for a
    /// Character that hunts. A leaf lock.
    pub(super) kill_copies: crate::durability::kill_picture::KillCopies,
    /// Held by the one connection that waits for the holder on behalf of the kill queue. The
    /// place belongs to the Channel's queue, not to one refresh, and stays until it was served.
    pub(super) kill_reward_turn: Mutex<Option<crate::durability::HolderPlace>>,
    /// OPS-SAVE-2: closed by the shutdown flush; admissions and commands run under its permits.
    pub(super) kill_source_owner: super::public_kill_statistics::ActivityKillSourceOwner,
    /// What opening a map object owes its user while the answer of the commit is not known.
    pub(super) harvest_openings: super::item_craft::OwedOpenings,
    pub input_gate: std::sync::Arc<input_gate::InputGate>,
    /// Every admission needs the peer address and a fresh ban projection, resume included.
    pub(super) ip_ban_enabled: bool,
    pub(super) inspection_permissions: super::inspection::Permissions,
    /// Invalidates item views after a source-item deadline pass changes durable items.
    pub(super) item_deadline_epoch: std::sync::atomic::AtomicU64,
    /// The unsaved play of this Channel. Empty until the owner sets it once at its start, and
    /// then every action is written at once.
    pub(super) journal: std::sync::OnceLock<std::sync::Arc<super::channel_journal::ChannelJournal>>,
    /// CHAR-POSITION-1: the sessions whose last position this owner writes, and the write
    /// sequence generator (CHAR-POSITION-0 §3.2).
    pub last_positions: last_position::LastPositions,
    /// LEVELUP-LIVE-1: Characters whose kill settlement committed a level increase that the
    /// live actor has not installed yet. A leaf lock, never held across an await.
    pub(super) level_refresh: level_up_live::LevelRefresh,
    /// ITEM-LOOP-1: the Channel's loop Ground items as a map overlay, rebuilt after each drop or
    /// pickup. A leaf lock, never held across an await.
    pub loop_ground: loop_move::LoopGroundCache,
    /// Ended admitted sessions whose loss is durably recorded and whose grace has not ended:
    /// the only sessions a `ClientResume` can name. At most one entry per admitted session.
    pub lost: std::sync::Mutex<std::collections::HashMap<GameSessionId, AdmittedSession>>,
    /// Wakes a resume that observed the durable loss before `lost` publication finished.
    pub(super) lost_changed: tokio::sync::Notify,
    /// The Market of the World, for every look. A leaf lock.
    pub(super) market: super::market::memory::MarketMemory,
    pub(super) newhaven_travel: newhaven_travel::NewhavenTravel,
    /// NPC-CMD-1a: the NPC conversation and talk limit of each session with capability 3.
    pub npc_conversations: npc_command::NpcConversations,
    /// The stored values a step needs, proven once per second. A leaf lock.
    pub(super) owner_copies: std::sync::Arc<super::owner_copy::OwnerCopies>,
    pub(super) party_icon_updates: std::sync::Arc<super::party_skull::PartyIconUpdates>,
    pub(super) player_trades: super::player_trade::TradeBook,
    /// The world bonuses of potions, for a potion that is answered from memory. A leaf lock.
    pub(super) potion_bonuses: super::item_use::from_memory::PotionBonuses,
    pub(super) primal_menace: super::primal_menace::PrimalMenace,
    pub(super) primal_pods: super::primal_pods::State,
    /// PROF-WIRE-1: durable tracks installed for each admitted session. The leaf lock is never
    /// held across a database await.
    pub(super) proficiencies: std::sync::Mutex<
        std::collections::HashMap<
            GameSessionId,
            super::weapon_proficiency::WeaponProficiencyDispatch,
        >,
    >,
    /// Frozen at listener startup; activity scopes inherit the same enforcement policy.
    pub(super) platform_enforcement_enabled: bool,
    pub(super) platform_jail_enabled: bool,
    /// The Premium scroll publisher runs on this node; without it no scroll is consumed.
    pub(super) premium_scroll_grants_enabled: bool,
    /// PREM-1b (D476): the sessions holding each account's Premium registration, so a late
    /// release of one session never cancels another's pulls.
    pub premium_sessions: std::sync::Mutex<PremiumSessions>,
    /// The progression binding of each bound admitted session (ARCH-PROGRESSION-SOURCE-0 §1.4),
    /// inserted at fresh admission and removed in `retire`, so a `ClientResume` of a lost
    /// session finds the same binding, or when the durable death writer refuses its context
    /// (`settle_session_death`), which leaves the session unbound. An unbound session has no
    /// entry. Never held across an await.
    pub progression_sessions: ProgressionSessions,
    /// The quest copy of each admitted session (QUEST-STATE-0 §7), loaded at fresh admission
    /// and resume. Never held across an await.
    pub quest_sessions: std::sync::Mutex<std::collections::HashMap<GameSessionId, QuestSession>>,
    pub(super) quest_participant_cleanup: std::sync::Mutex<
        Vec<crate::durability::reward_claim_mint::quest_creature::QuestParticipantReservation>,
    >,
    pub(super) quest_callbacks: super::quest_callbacks::PendingCallbacks,
    pub(super) reconnect_preparing: std::sync::Mutex<std::collections::HashSet<GameSessionId>>,
    pub(super) resting_areas: super::resting_area::RestingAreaSessions,
    /// Sessions with a committed rune whose kills settle once its result has left. A leaf lock.
    pub(super) rune_casts: std::sync::Mutex<std::collections::HashSet<GameSessionId>>,
    /// P1-a: only reconnect requires the successful revocation-stream read floor.
    pub(super) security_revocation_stream_enabled: bool,
    /// RAIDS-GLOBAL: the Channel and its Activity scopes share current recipients.
    pub(super) server_messages: std::sync::Arc<super::raid_notices::ServerMessageHub>,
    pub(super) server_modals: std::sync::Arc<super::server_modal::ModalHub>,
    /// PARITY-EVENT-CALLBACKS-1: the currently due server-save countdown minute.
    pub(super) server_save: std::sync::Arc<super::server_save_countdown::ServerSaveCountdownHub>,
    /// VITALS-SOUL-1: the soul hook of each settled kill, applied on the killer's cadence.
    pub(super) soul_kills: super::soul_kill_live::SoulKills,
    pub(super) source_volatile_items: super::source_volatile_items::SourceVolatileItems,
    /// Single-use Soulseal entry quotes, bound to the exact session and content pin.
    pub(super) soulseal_quotes: super::task_board::soulseals::Quotes,
    /// The Channel owner's player vitals and cooldowns (spell cast §4). Always locked after
    /// `runtime`, never before, like `door`.
    pub spell_states: Mutex<actor_spell::ChannelSpellStates>,
    /// NX-1: current-session staff flags and uncertain world-effect receipts.
    /// Already translated steps whose callbacks still need their owner turn.
    pub(super) step_publications: super::paced_movement::StepPublications,
    pub(super) staff_world: super::staff_tools::WorldTools,
    pub(super) task_board_catalogue: std::sync::Mutex<Option<super::task_board::CachedCatalogue>>,
    /// Per-owner simulation clock control for native timer scenarios, never SQL time.
    #[cfg(test)]
    pub(super) test_owner_time: std::sync::Arc<std::sync::atomic::AtomicU64>,
    /// Advance the test clock once STEP has sampled its preflight time.
    #[cfg(test)]
    pub(super) test_step_commit_time: std::sync::atomic::AtomicU64,
    #[cfg(test)]
    pub(super) test_daily_boost_parked_trade: std::sync::atomic::AtomicBool,
    /// Signals the vitals test just before its other spell writer work.
    #[cfg(test)]
    pub(super) test_vitals_momentum_checked: tokio::sync::Notify,
    pub(super) tibiadrome: super::tibiadrome::Drome,
    pub(super) timed_items: super::timed_item::TimedRuntime,
    /// PAR-P12a: Characters whose level, tracked kill or boss kill may have changed a title
    /// predicate; refreshed on the actor's cadence like `level_refresh`. A leaf lock.
    pub(super) title_refresh: level_up_live::LevelRefresh,
    pub(super) training: super::loop_training::TrainingRuntime,
    pub(super) training_checkpoint_due: tokio::sync::Notify,
    pub(super) tutorial_sessions: tutorial_session::TutorialSessions,
    /// Committed Atelier gems and grades, with the current Wheel vessel overlay.
    pub atelier_sessions: std::sync::Mutex<
        std::collections::HashMap<
            GameSessionId,
            Option<oteryn_gameplay_progression::atelier::AtelierState>,
        >,
    >,
    /// The Wheel allocation of each admitted session (WHEEL-0 §4 "Load"), after the admission
    /// Wheel reset; `None` when the load failed. The allocation only, never an eligibility
    /// result. Never held across an await.
    pub wheel_sessions: std::sync::Mutex<
        std::collections::HashMap<
            GameSessionId,
            Option<crate::durability::character_wheel::WheelAllocation>,
        >,
    >,
    /// The world-interaction admission gate (`WORLD_INTERACTION0` §3.4): a leaf lock, never held
    /// across another.
    pub world_gate: std::sync::Mutex<map_door::WorldActionGate>,
}

/// A write of the server to the items of one session. See
/// [`ChannelSessionStates::server_item_write`].
#[must_use]
pub(super) struct ServerItemWrite<'a> {
    worn: Writing<'a>,
    carried: Option<CarriedWrite<'a>>,
}

impl ServerItemWrite<'_> {
    /// The write was refused before any SQL, so every copy still states what is stored.
    pub(super) fn never_ran(self) {
        self.worn.never_ran();
        if let Some(carried) = self.carried {
            carried.left_as_known();
        }
    }

    /// See [`Writing::imbuements_debited`]. The list does not know imbuement times.
    pub(super) fn imbuements_debited(self, debits: &[ImbuementElapsed]) {
        self.worn.imbuements_debited(debits);
        if let Some(carried) = self.carried {
            carried.left_as_known();
        }
    }

    /// See [`Writing::ammunition_spent`]. The list knows a throwing weapon in the hand, but not
    /// what lies in the quiver.
    pub(super) fn ammunition_spent(self, spent: &DurableInventoryConsumption) {
        self.worn.ammunition_spent(spent);
        if let Some(carried) = self.carried {
            carried.changed_only(spent.item_instance_id);
        }
    }

    /// The write is committed and only the time that an item has left is another. The list does
    /// not know that time.
    pub(super) fn time_passed(self) {
        if let Some(carried) = self.carried {
            carried.left_as_known();
        }
    }
}

impl ChannelSessionStates {
    /// Arm before a write of items that no command of the player started. Every such writer takes
    /// this one, for the copies of the steps and swings and for the carried items of the list.
    /// `None`: write nothing now, the player was shown something newer. See
    /// [`ChannelJournal::write_carried`].
    ///
    /// [`ChannelJournal::write_carried`]: super::channel_journal::ChannelJournal::write_carried
    pub(super) fn server_item_write(
        &self,
        session: GameSessionId,
        part: Part,
        unsaved: Unsaved<'_>,
    ) -> Option<ServerItemWrite<'_>> {
        // The rows still show the gear from before an equip. Only the clock of the imbuements
        // may write now: no equip in memory moves an imbued item, and its write moves none.
        if !matches!(unsaved, Unsaved::Overtake) && self.owes_worn(session) {
            return None;
        }
        let carried = match self.journal.get() {
            Some(journal) => Some(journal.write_carried(session, unsaved)?),
            None => None,
        };
        Some(ServerItemWrite {
            worn: self.owner_copies.writing(Whose::Session(session), part),
            carried,
        })
    }

    /// Whether the store does not have yet what `session` wears. Asks for the save.
    pub(super) fn owes_worn(&self, session: GameSessionId) -> bool {
        self.owner_copies.owes_worn(session)
            && self
                .journal
                .get()
                .is_some_and(|journal| journal.owes_items(session))
    }

    /// Whether the store does not have the newest level of `session` yet.
    pub(super) fn owes_level(&self, session: GameSessionId) -> bool {
        self.journal
            .get()
            .is_some_and(|journal| journal.owes_level(session))
    }

    /// Arm before a write of corpses that is not in the list, for the copies that players loot
    /// from. `None`: write nothing now. See [`ChannelJournal::write_corpses`].
    ///
    /// [`ChannelJournal::write_corpses`]: super::channel_journal::ChannelJournal::write_corpses
    pub(super) fn corpse_write(&self, corpses: Corpses<'_>) -> Option<CorpseWrite<'_>> {
        self.journal.get().map_or_else(
            || Some(CorpseWrite::unlisted()),
            |journal| journal.write_corpses(corpses),
        )
    }

    /// As [`Self::corpse_write`] for a command: it waits a short time for the save of loot. The
    /// caller holds no lane, lock or slot.
    pub(super) async fn corpse_write_when_saved(
        &self,
        corpses: Corpses<'_>,
    ) -> Option<CorpseWrite<'_>> {
        if let Some(write) = self.corpse_write(corpses) {
            return Some(write);
        }
        let deadline = tokio::time::Instant::now() + SAVED_BEFORE_COMMAND;
        if !self.journal.get()?.loot_saved(corpses, deadline).await {
            return None;
        }
        self.corpse_write(corpses)
    }

    /// Before a command reads the rows of `corpse`: whether the store has them as players see them.
    /// A corpse that lay in memory alone is saved now. The caller holds no lane, lock or slot.
    pub(super) async fn corpse_is_stored(&self, corpse: [u8; 16]) -> bool {
        let Some(journal) = self.journal.get() else {
            return true;
        };
        let deadline = tokio::time::Instant::now() + SAVED_BEFORE_COMMAND;
        journal
            .loot_saved(Corpses::These(&[corpse]), deadline)
            .await
    }

    pub(super) fn note_rune_cast(&self, session: GameSessionId) {
        if let Ok(mut casts) = self.rune_casts.lock() {
            casts.insert(session);
        }
    }

    /// True once for each noted rune.
    pub(super) fn take_rune_cast(&self, session: GameSessionId) -> bool {
        self.rune_casts
            .lock()
            .is_ok_and(|mut casts| casts.remove(&session))
    }

    pub(super) fn insert_lost(&self, session: AdmittedSession) -> Result<(), ()> {
        self.lost
            .lock()
            .map_err(|_| ())?
            .insert(session.game_session_id, session);
        self.lost_changed.notify_waiters();
        Ok(())
    }

    pub(super) fn remove_lost_if(
        &self,
        session: GameSessionId,
        predicate: impl FnOnce(&AdmittedSession) -> bool,
    ) {
        let removed = self
            .lost
            .lock()
            .ok()
            .and_then(|mut lost| predicate(lost.get(&session)?).then(|| lost.remove(&session)))
            .flatten()
            .is_some();
        if removed {
            self.lost_changed.notify_waiters();
        }
    }

    pub(super) fn transfer_lost_to(
        &self,
        destination: &Self,
        old: GameSessionId,
        next: AdmittedSession,
    ) -> Result<(), ()> {
        let mut from = self.lost.lock().map_err(|_| ())?;
        let mut to = destination.lost.lock().map_err(|_| ())?;
        to.try_reserve(1).map_err(|_| ())?;
        from.remove(&old);
        to.insert(next.game_session_id, next);
        drop(to);
        drop(from);
        self.lost_changed.notify_waiters();
        destination.lost_changed.notify_waiters();
        Ok(())
    }

    /// Activity owners retain independent gameplay state, the origin Channel's
    /// connection recipients, and its existing node shutdown/input gate.
    pub(super) fn for_activity(&self) -> Self {
        Self {
            platform_enforcement_enabled: self.platform_enforcement_enabled,
            platform_jail_enabled: self.platform_jail_enabled,
            premium_scroll_grants_enabled: self.premium_scroll_grants_enabled,
            security_revocation_stream_enabled: self.security_revocation_stream_enabled,
            ip_ban_enabled: self.ip_ban_enabled,
            casts: self.casts.clone(),
            analyser: std::sync::Arc::clone(&self.analyser),
            boss_activity_handoff: self.boss_activity_handoff.clone(),
            game_reconnect_key: self.game_reconnect_key.clone(),
            gameplay_idle_policy: self.gameplay_idle_policy,
            death_handovers: std::sync::Arc::clone(&self.death_handovers),
            input_gate: std::sync::Arc::clone(&self.input_gate),
            party_icon_updates: std::sync::Arc::clone(&self.party_icon_updates),
            server_messages: std::sync::Arc::clone(&self.server_messages),
            server_modals: std::sync::Arc::clone(&self.server_modals),
            server_save: std::sync::Arc::clone(&self.server_save),
            ..Default::default()
        }
    }

    /// Forget exactly the state retired after the runtime removes a terminal session.
    pub(super) fn forget_session(&self, session: GameSessionId) {
        self.staff_world.forget(session);
        self.dawnport_departures.forget(session);
        self.guild_stone_moves.forget(session);
        self.guild_stone_moves.exit_is_over(session);
        self.analyser.forget(session);
        self.fence_holders.forget(session);
        self.step_publications.forget_session(session);
        self.appearance_commands.forget(session);
        self.chat.forget(session);
        self.command_ingress.forget(session);
        self.harvest_openings.forget(session);
        self.quest_callbacks.forget_ground_use(session);
        self.gameplay_idle_presence.forget(session);
        self.player_trades.forget(session);
        self.inspection_permissions.forget(session);
        self.npc_conversations.forget(session);
        self.death_handovers.forget(session);
        self.owner_copies.forget(session);
        // It may have stood in the hunting group of others.
        self.kill_copies.forget_all();
        self.take_rune_cast(session);
        self.grizzly_boss.forget(session);
        self.quest_callbacks.forget(session);
        if let Ok(mut sessions) = self.quest_sessions.lock() {
            sessions.remove(&session);
        }
        if let Ok(mut sessions) = self.atelier_sessions.lock() {
            sessions.remove(&session);
        }
        if let Ok(mut sessions) = self.wheel_sessions.lock() {
            sessions.remove(&session);
        }
        if let Ok(mut sessions) = self.progression_sessions.lock() {
            sessions.remove(&session);
        }
        if let Ok(mut sessions) = self.proficiencies.lock() {
            sessions.remove(&session);
        }
        self.last_positions.forget(session);
        self.tutorial_sessions.forget(session);
        self.server_messages.forget(session);
        self.newhaven_travel.forget(session);
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::foundation::{ChannelId, WorldId};

    #[tokio::test]
    async fn transferring_lost_session_wakes_both_registered_waiters() {
        fn uuid_v7(tag: u8) -> [u8; 16] {
            let mut bytes = [tag; 16];
            bytes[6] = 0x70 | (tag & 0x0f);
            bytes[8] = 0x80 | (tag & 0x3f);
            bytes
        }
        let source = ChannelSessionStates::default();
        let destination = ChannelSessionStates::default();
        let world = WorldId::decode(&uuid_v7(1)).expect("world");
        let channel = ChannelId::decode(&uuid_v7(2)).expect("channel");
        let old = GameSessionId::decode(&uuid_v7(3)).expect("old session");
        let session = |game_session_id| AdmittedSession {
            game_session_id,
            world_id: world,
            channel_id: channel,
            runtime_actor: None,
            first_entry: super::super::connection::FirstEntryOutcome::Positioned,
            controller: None,
            continuity: super::super::connection::SessionContinuity::FRESH,
            item_fence: None,
        };
        source
            .insert_lost(session(old))
            .expect("insert lost session");
        let mut source_notified = std::pin::pin!(source.lost_changed.notified());
        source_notified.as_mut().enable();
        let mut destination_notified = std::pin::pin!(destination.lost_changed.notified());
        destination_notified.as_mut().enable();
        destination
            .lost
            .lock()
            .expect("destination lost map")
            .reserve(1);
        source
            .transfer_lost_to(
                &destination,
                old,
                session(GameSessionId::decode(&uuid_v7(4)).expect("new session")),
            )
            .expect("transfer lost session");
        for notified in [source_notified, destination_notified] {
            tokio::time::timeout(std::time::Duration::from_millis(50), notified)
                .await
                .expect("lost transfer notification");
        }
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod revocation_policy_tests {
    use super::ChannelSessionStates;

    #[test]
    fn revocation_freshness_policy_survives_activity_scope() {
        assert!(
            !ChannelSessionStates::default()
                .for_activity()
                .security_revocation_stream_enabled
        );
        let states = ChannelSessionStates {
            security_revocation_stream_enabled: true,
            ..Default::default()
        };
        assert!(states.for_activity().security_revocation_stream_enabled);
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod enforcement_policy_tests {
    use super::ChannelSessionStates;
    #[test]
    fn enforcement_flag_defaults_off_and_survives_activity_scope() {
        assert!(
            !ChannelSessionStates::default()
                .for_activity()
                .platform_enforcement_enabled
        );
        let states = ChannelSessionStates {
            platform_enforcement_enabled: true,
            ..Default::default()
        };
        assert!(states.for_activity().platform_enforcement_enabled);
    }
}
