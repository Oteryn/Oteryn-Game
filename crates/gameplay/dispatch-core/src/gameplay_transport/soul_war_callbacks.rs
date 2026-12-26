//! Core part of `gameplay_transport::soul_war_callbacks`, moved unchanged from `oteryn-gameplay-dispatch`.

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoulRooms<'a> {
    pub eye: &'a str,
    pub minimum_damage: u32,
    pub damage_span: std::num::NonZeroU32,
    pub widths: [i32; 13],
    pub telegraph_effect: u16,
    pub cross_y: i32,
    pub cross_x: i32,
    pub greed: (i32, i32, i32, i32, i16),
    pub malice: (i32, i32, i32, i32, i16),
    pub spite: (i32, i32, i32, i32, i16),
    pub hatred: (i32, i32, i32, i32, i16),
    pub cruelty: (i32, i32, i32, i32, i16),
    pub brachiodemon: (i32, i32, i16, i32, i32, i16),
    pub bony_sea_devil: (i32, i32, i16, i32, i32, i16),
    pub cloak_of_terror: (i32, i32, i16, i32, i32, i16),
    pub branchy_crawler: (i32, i32, i16, i32, i32, i16),
    pub many_faces: (i32, i32, i16, i32, i32, i16),
    pub malice_center: (i32, i32, i16),
    pub mushroom: &'a str,
    pub protected_tiles: [u16; 6],
    pub white: u16,
    pub dark: u16,
    pub effect: u16,
    pub outfit: u32,
    pub duration_ms: u32,
    pub telegraph_us: u64,
    pub taint_check_us: u64,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static SOUL_ROOMS: std::sync::LazyLock<SoulRooms<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/encounters/soul-war-rooms.json"
    ))
    .expect("invalid soul-war-rooms content")
});

#[test]
fn loads_soul_rooms() {
    assert!(SOUL_ROOMS.white != SOUL_ROOMS.dark);
}

pub mod attacks;
pub mod cruelty;
pub mod entry;
pub mod entry_state;
pub mod greed;
pub mod hatred;
pub mod megalomania;
pub mod taint_five;
pub mod taint_one;
pub mod taints;
pub mod torment;
pub mod white;

use super::actor_spell::ChannelSpellStates;
use crate::content::QualifiedNativeEntryRoom;
use crate::content::native_gameplay::NativeGameplayState;
use crate::content::native_soul_war_callbacks::realm;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::MovementLocalPosition;
use crate::foundation::ThinkOccurrence;
pub use attacks::PreparedSoulWarArea;
pub use attacks::RetainedSoulWarAttack;
pub use attacks::capture_attack_proposal;
use oteryn_gameplay_encounters::bosses::goshnars_greed as greed_model;
use oteryn_gameplay_encounters::bosses::goshnars_greed::GreedEffect;
use oteryn_gameplay_encounters::bosses::goshnars_greed::GreedMinion;
use oteryn_gameplay_encounters::bosses::rotten_blood::RoomPosition;
use oteryn_gameplay_entities::carrier::soul_war::SoulWarCreatureChange as Change;
use sha2::Digest;
pub use taint_five::QualifiedFifthTaint;
pub use taints::QualifiedThirdTaintPolicy;
pub use taints::third_policy as source_third_taint_policy;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OmittedTimer {
    Malice,
    Megalomania,
    InlineCallbacks,
}

#[derive(Debug)]
pub struct Observed {
    pub actor: ExactActorRef,
    pub id: u64,
    pub minion: Option<GreedMinion>,
    pub sphere: bool,
    pub death_observed: bool,
    pub death_at_ms: std::sync::Mutex<Option<u64>>,
    pub last_think: Option<ThinkOccurrence>,
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug)]
pub struct FloodProgress {
    pub intervals: u64,
    pub last: Option<ThinkOccurrence>,
    pub pending: Option<(ThinkOccurrence, &'static str)>,
    pub revert_ms: Option<u64>,
}

#[derive(Debug, Default)]
pub struct SoulWarCallbacks {
    pub malice: Option<super::soul_war_malice::MaliceCallbacks>,
    pub hatred: Option<hatred::HatredCallbacks>,
    pub cruelty: Option<cruelty::CrueltyCallbacks>,
    pub maw: cruelty::maw::MawState,
    pub sanity: megalomania::sanity::SanityState,
    pub megalomania: Option<megalomania::MegalomaniaCallbacks>,
    #[cfg(any(test, feature = "test-support"))]
    pub interrupt_flood_ack: bool,
    pub white: white::WhiteTileState,
    entry_state: entry_state::EntryState,
    pub attacks: attacks::SoulWarAttacks,
    pub taint_one: taint_one::TaintOne,
    pub fifth: taint_five::FifthCadence,
    pub taints: taints::CurrentTaints,
    pub torment: torment::TormentCallbacks,
    pub qualified_content: Option<[u8; 32]>,
    pub boss: Option<ExactActorRef>,
    pub spawn_source: Option<oteryn_gameplay_entities::carrier::soul_war::SoulWarSpawnSource>,
    pub greed: greed_model::GoshnarsGreedRoom,
    pub greed_work: greed::Retention,
    pub observed: Vec<Observed>,
    pub next_id: u64,
}

impl SoulWarCallbacks {
    /// Initialized source bosses always rematch their actual committed handoff,
    /// even after the once-only timer activation has already happened.
    pub fn requires_committed_entry(&self) -> bool {
        self.entry_state.has_ambient()
            || (self.qualified_content.is_some()
                && (self.boss.is_some()
                    || self.malice.is_some()
                    || self.hatred.is_some()
                    || self.cruelty.is_some()
                    || self.megalomania.is_some()))
    }
    /// The actual current handoff calls this after physical/state installation.
    /// One never-reused Instance owns this bit across all participants/retries.
    pub fn committed_entry(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        now_us: u64,
        elapsed_ms: u64,
    ) -> Result<bool, ()> {
        if !self.requires_committed_entry()
            || !self
                .entry_state
                .claim_with_ambient(runtime, now_us, elapsed_ms)?
        {
            return Ok(false);
        }
        if self.boss.is_some() {
            self.greed
                .lever_pulled_with_elapsed(now_us / 1_000, elapsed_ms);
        }
        if let Some(malice) = &mut self.malice {
            malice.committed_entry(now_us, elapsed_ms);
        }
        if let Some(hatred) = &mut self.hatred {
            hatred.committed_entry();
        }
        Ok(true)
    }
    pub fn pending_megalomania_flood(
        &self,
    ) -> Option<&crate::durability::creature_source_items::MegalomaniaFloodCleanup> {
        self.megalomania.as_ref()?.pending_flood()
    }

    pub fn acknowledge_megalomania_flood(&mut self) -> Result<(), ()> {
        self.megalomania.as_mut().ok_or(())?.acknowledge_flood()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn flood_progress_for_test(&self) -> Option<FloodProgress> {
        self.megalomania
            .as_ref()
            .map(megalomania::MegalomaniaCallbacks::flood_progress_for_test)
    }

    pub fn take_megalomania_flood_wake(&mut self) -> bool {
        self.megalomania
            .as_mut()
            .is_some_and(|owner| owner.take_flood_wake())
    }

    /// Real source scheduler work; copied deaths belong to the canonical FIFO.
    pub fn next_native_due(&self) -> Option<u64> {
        self.next_native_due_except(None)
    }
    /// Runtime-born source callbacks share the same original-due arbiter.
    pub fn next_splinter_due(
        &self,
        runtime: &ChannelRuntimeV1,
        native: &NativeGameplayState,
    ) -> Result<Option<u64>, ()> {
        if self.megalomania.is_none() {
            return Ok(None);
        }
        megalomania::splinter::next_due_us(runtime, native)
    }
    pub fn next_native_due_without_malice(&self) -> Option<u64> {
        self.next_native_due_except(Some(OmittedTimer::Malice))
    }
    pub fn next_native_due_without_megalomania(&self) -> Option<u64> {
        self.next_native_due_except(Some(OmittedTimer::Megalomania))
    }
    pub fn next_native_due_without_inline_callbacks(&self) -> Option<u64> {
        self.next_native_due_except(Some(OmittedTimer::InlineCallbacks))
    }
    pub fn next_taint_one_due(&self) -> Option<u64> {
        self.taint_one.next_due()
    }
    pub fn next_attack_due(&self) -> Option<u64> {
        self.attacks.next_due()
    }
    fn next_native_due_except(&self, omitted: Option<OmittedTimer>) -> Option<u64> {
        self.greed_work
            .next_due_us(&self.greed)
            .filter(|_| omitted != Some(OmittedTimer::InlineCallbacks))
            .into_iter()
            .chain(
                self.malice
                    .as_ref()
                    .filter(|_| omitted != Some(OmittedTimer::Malice))
                    .and_then(|owner| owner.next_due_ms())
                    .and_then(|ms| ms.checked_mul(1_000)),
            )
            .chain(
                self.megalomania
                    .as_ref()
                    .filter(|_| omitted != Some(OmittedTimer::Megalomania))
                    .and_then(|owner| owner.next_due_ms())
                    .and_then(|ms| ms.checked_mul(1_000)),
            )
            .chain(
                self.attacks
                    .next_due()
                    .filter(|_| omitted != Some(OmittedTimer::InlineCallbacks)),
            )
            .chain(
                self.taint_one
                    .next_due()
                    .filter(|_| omitted != Some(OmittedTimer::InlineCallbacks)),
            )
            .min()
    }
    pub fn has_native_work(&self) -> bool {
        self.next_native_due().is_some()
    }
    pub fn has_native_due(&self, now: u64) -> bool {
        self.next_native_due().is_some_and(|due| due <= now)
    }

    /// Called at actual source boss admission, before publishing a playable room.
    /// The caller retains this owner alongside the physical Instance runtime.
    pub fn initialize_greed(
        runtime: &mut ChannelRuntimeV1,
        native: &NativeGameplayState,
        room: &QualifiedNativeEntryRoom,
        boss: ExactActorRef,
        now_us: u64,
    ) -> Result<Self, ()> {
        if room.pinned_activity_source_room()
            != Some(
                crate::content::bosses::activity_template::PinnedActivitySourceRoom::GoshnarsGreed,
            )
            || runtime.content_pin().frame_binding_digest() != room.frame_binding().digest()
            || runtime.map_revision_digest() != room.map_revision_digest()
            || !qualifies_source(runtime, native)
            || source_actor(runtime, native, boss).as_deref() != Some(greed_model::GOSHNARS_GREED)
            || !runtime
                .read_actor_position(boss)
                .is_ok_and(|p| in_greed(p.position()))
        {
            return Err(());
        }
        let mut owner = Self {
            taints: taints::CurrentTaints::for_room(runtime, room),
            taint_one: taint_one::TaintOne::at_birth(now_us),
            greed: entry_state::greed_at_birth(),
            greed_work: greed::Retention::capture(runtime)?,
            qualified_content: Some(native.source_digest()),
            boss: Some(boss),
            spawn_source: Some(
                runtime
                    .qualify_soul_war_spawn_source(boss)
                    .map_err(|_| ())?,
            ),
            ..Default::default()
        };
        for effect in owner.greed.boss_spawned() {
            match effect {
                GreedEffect::BossImmune { immune } => {
                    change(runtime, boss, Change::Immune(immune))?
                }
                _ => return Err(()),
            }
        }
        observe(&mut owner, boss, None, false)?;
        Ok(owner)
    }

    pub fn initialize_malice(
        runtime: &mut ChannelRuntimeV1,
        native: &NativeGameplayState,
        room: &QualifiedNativeEntryRoom,
        boss: ExactActorRef,
        now_us: u64,
    ) -> Result<Self, ()> {
        Ok(Self {
            qualified_content: Some(native.source_digest()),
            taints: taints::CurrentTaints::for_room(runtime, room),
            taint_one: taint_one::TaintOne::at_birth(now_us),
            white: white::WhiteTileState::for_room(room)?,
            malice: Some(super::soul_war_malice::MaliceCallbacks::initialize(
                runtime, native, room, boss, now_us,
            )?),
            ..Default::default()
        })
    }

    pub fn initialize_megalomania(
        runtime: &mut ChannelRuntimeV1,
        native: &NativeGameplayState,
        room: &QualifiedNativeEntryRoom,
        boss: ExactActorRef,
        now_us: u64,
    ) -> Result<Self, ()> {
        Ok(Self {
            qualified_content: Some(native.source_digest()),
            taints: taints::CurrentTaints::for_room(runtime, room),
            taint_one: taint_one::TaintOne::at_birth(now_us),
            white: white::WhiteTileState::for_room(room)?,
            megalomania: Some(megalomania::MegalomaniaCallbacks::initialize(
                runtime, native, room, boss,
            )?),
            ..Default::default()
        })
    }

    pub fn initialize_cruelty(
        runtime: &mut ChannelRuntimeV1,
        native: &NativeGameplayState,
        room: &QualifiedNativeEntryRoom,
        boss: ExactActorRef,
        now_us: u64,
    ) -> Result<Self, ()> {
        Ok(Self {
            qualified_content: Some(native.source_digest()),
            taints: taints::CurrentTaints::for_room(runtime, room),
            taint_one: taint_one::TaintOne::at_birth(now_us),
            cruelty: Some(cruelty::CrueltyCallbacks::initialize(
                runtime, native, room, boss,
            )?),
            ..Default::default()
        })
    }

    pub fn initialize_hatred(
        runtime: &mut ChannelRuntimeV1,
        native: &NativeGameplayState,
        room: &QualifiedNativeEntryRoom,
        boss: ExactActorRef,
        now_us: u64,
    ) -> Result<Self, ()> {
        Ok(Self {
            qualified_content: Some(native.source_digest()),
            taints: taints::CurrentTaints::for_room(runtime, room),
            taint_one: taint_one::TaintOne::at_birth(now_us),
            hatred: Some(hatred::HatredCallbacks::initialize(
                runtime, native, room, boss,
            )?),
            ..Default::default()
        })
    }

    /// The lethal owner calls before corpse projection can retire this actor.
    /// This is observation DATA only. The canonical copied SourceDeath event
    /// owns the counter and spawn schedule; this slot never orders or drains work.
    pub fn record_committed_death(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        now_ms: u64,
    ) {
        if self.qualified_content != Some(runtime.content_pin().server_artifact_digest())
            || runtime.owner_fence().is_err()
            || !runtime
                .companion_snapshot_including_dead(actor)
                .is_ok_and(|view| view.health == 0)
        {
            return;
        }
        if let Some(entry) = self
            .observed
            .iter()
            .find(|entry| entry.actor == actor && !entry.death_observed)
            && (entry.minion.is_some() || entry.sphere)
        {
            let mut notice = entry
                .death_at_ms
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            notice.get_or_insert(now_ms);
        }
    }
}

pub fn at(position: RoomPosition) -> MovementLocalPosition {
    MovementLocalPosition {
        x: position.x,
        y: position.y,
        floor: position.floor,
    }
}

pub fn in_greed(position: MovementLocalPosition) -> bool {
    taints::in_boss(
        crate::content::bosses::activity_template::PinnedActivitySourceRoom::GoshnarsGreed,
        position,
    )
}

pub fn source_actor(
    runtime: &ChannelRuntimeV1,
    native: &NativeGameplayState,
    actor: ExactActorRef,
) -> Option<String> {
    let current = runtime.companion_snapshot_including_dead(actor).ok()?;
    if current.state.master.is_some()
        || runtime.native_summon_master(actor).is_some()
        || native.source_digest() != runtime.content_pin().server_artifact_digest()
    {
        return None;
    }
    native
        .creature_record_at(
            &current.state.policy.definition_key,
            &current.state.policy.definition_revision,
        )
        .map(|record| record.profile.target.key.clone())
}

pub fn qualifies_source(runtime: &ChannelRuntimeV1, native: &NativeGameplayState) -> bool {
    native.qualifies_soul_war_callbacks(runtime.content_pin().server_artifact_digest())
}

pub fn observe(
    owner: &mut SoulWarCallbacks,
    actor: ExactActorRef,
    minion: Option<GreedMinion>,
    sphere: bool,
) -> Result<(), ()> {
    if owner.observed.iter().any(|entry| entry.actor == actor) {
        return Ok(());
    }
    owner.next_id = owner.next_id.checked_add(1).ok_or(())?;
    owner.observed.push(Observed {
        actor,
        id: owner.next_id,
        minion,
        sphere,
        death_observed: false,
        death_at_ms: std::sync::Mutex::new(None),
        last_think: None,
    });
    if let Some(minion) = minion {
        owner.greed.minion_spawned(minion);
    }
    if sphere {
        owner.greed.sphere_spawned(owner.next_id);
    }
    Ok(())
}

pub fn change(
    runtime: &mut ChannelRuntimeV1,
    boss: ExactActorRef,
    change: Change,
) -> Result<(), ()> {
    if !runtime.contains_live_creature(boss) {
        return Ok(());
    }
    let current = runtime.companion_snapshot(boss).map_err(|_| ())?;
    runtime
        .change_soul_war_creature(&current, change)
        .map_err(|_| ())
}
