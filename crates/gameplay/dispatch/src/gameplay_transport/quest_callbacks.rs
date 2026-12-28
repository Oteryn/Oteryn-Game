//! QUESTCB2: content callbacks on literal USE and committed step ingress.
use super::{
    ComposedFreshAdmission,
    actor_spell::ChannelSpellStates,
    connection::{UseCommand, UseOutcome},
};
mod admission;
mod amphoras;
mod annihilator;
mod callback_gates;
mod clear_area;
mod condition;
mod conditional_cells;
mod cook_quest;
mod corpse_rewards;
mod court_warlock;
mod creature_effects;
mod creature_removal;
#[cfg(test)]
pub(super) use court_warlock::{
    PRE_SOURCE_BOSS_CHARGE, SOURCE_BOSS_COMMIT_ACK_LOST, SOURCE_BOSS_PAID,
};
#[path = "daily_world_gates.rs"]
mod daily_world_gates;
mod definition_target;
mod dreamer_carrot;
mod effects;
mod encounter;
mod endurance;
mod entry_cooldowns;
pub(super) mod erayo;
mod execute;
mod fireworks;
#[cfg(test)]
mod first_pull_tests;
mod fuses;
mod gathering;
mod goblin_elevator;
mod ground_stack;
mod live_targets;
pub(super) mod maior;
mod make_believe;
mod mead;
pub(super) mod monsters;
mod nearby_credit;
#[cfg(test)]
mod owner_tests;
mod paid_projection;
mod party_transfer;
pub(super) mod personal_encounter;
mod personal_trial;
pub(super) mod phosphorus;
pub(super) mod puzzle;
mod pythius_portal;
mod rafzane_elevator;
mod refusal;
mod reward_door;
mod rotten_flame;
#[cfg(test)]
pub(super) use rotten_flame::INTERRUPT_FLAME_VISUAL;
mod scene;
mod scene_actors;
mod scene_items;
mod scheduler;
pub(super) mod script_actors;
mod script_debts;
mod script_players;
mod scripts;
mod serpentine_lever;
mod shared_gate;
#[cfg(test)]
pub(super) use shared_gate::TIMED_GATE_READ;
mod soul_war_reward;
mod source_transforms;
pub(super) mod startup_transforms;
mod target_range;
pub(super) mod temporary_portal;
pub(super) mod threatened_dreams;
mod timed_encounter;
mod timed_passages;
pub(super) mod timira;
mod timira_bonus;
pub(super) mod vitals;
mod worn_exchange;

#[cfg(test)]
use crate::durability::quest_state::QuestCause;
use crate::durability::quest_world_callback::QuestWorldContext;
#[cfg(test)]
use crate::durability::quest_world_callback::may_debit;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{
    ChannelRuntimeV1, CommandId, CommandRef, ExactActorRef, GameSessionId, MovementLocalPosition,
    MovementPositionSnapshot,
};
use crate::map::boot::BundleMap;
use crate::map::overlay::TilePos;
#[cfg(test)]
use crate::map::view::EntryFacts;
use crate::map::view::MapFacts;
#[cfg(test)]
use crate::map::view::placement_key;
#[cfg(test)]
use oteryn_gameplay_quests::quest::world_callbacks;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
#[cfg(test)]
use oteryn_gameplay_quests::quest::world_callbacks::Position;
#[cfg(test)]
use oteryn_gameplay_quests::quest::world_callbacks::Trigger;
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::callbacks;
#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::local;
#[cfg(any(test, feature = "test-support"))]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::matches;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::native;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::tile;

#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::CorpseExpiryProbe;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::Pending;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::PendingCallbacks;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::QuestToolUse;
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::changes_carried_items;
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::commit_quest_step_refusal;
pub use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::load_step_content;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::step_command;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::wave::Lures;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::{
    CallbackPortals, blocked_step_destination,
};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::{
    ROOKIE_REVISION_WAIT, ROOKIE_SNAPSHOT_WAIT, held_counterspell_step_ins,
};
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::{
    unique_eligible, unique_eligible_at,
};

pub(super) fn claims_use(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    map: &BundleMap,
    position: TilePos,
    key: u64,
) -> bool {
    oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::claims_use(
        &owner.quests(),
        map,
        position,
        key,
    )
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn reconcile_reserved_uses_before_control_loss(
        &self,
        session: GameSessionId,
    ) -> bool {
        self.quests()
            .reconcile_reserved_uses_before_control_loss(session)
            .await
    }

    pub(super) async fn reconcile_quest_callback_receipts(&self, session: GameSessionId) -> bool {
        self.quests()
            .reconcile_quest_callback_receipts(session)
            .await
    }

    #[cfg(test)]
    pub(super) fn forget_coffin_cohort_for_test(&self) -> Result<(), &'static str> {
        self.quests().forget_coffin_cohort_for_test()
    }

    #[cfg(test)]
    pub(super) fn forget_coffin_projection_for_test(
        &self,
        session: GameSessionId,
    ) -> Result<(), &'static str> {
        self.quests().forget_coffin_projection_for_test(session)
    }

    pub(super) fn has_pending_quest_callback(&self, session: GameSessionId) -> bool {
        self.quests().has_pending_quest_callback(session)
    }

    fn callback_needs_end_path_settlement(&self, pending: &Pending) -> bool {
        self.quests().callback_needs_end_path_settlement(pending)
    }

    pub(super) fn has_pending_paid_quest_callback(&self, session: GameSessionId) -> bool {
        self.quests().has_pending_paid_quest_callback(session)
    }

    pub(super) async fn settle_paid_quest_callbacks(&self, session: GameSessionId) -> bool {
        if self.settle_session_debts(session, false).await.is_err() {
            return false;
        }
        if self.has_pending_paid_quest_callback(session) {
            Box::pin(self.reconcile_quest_callbacks(session)).await
                && !self.has_pending_paid_quest_callback(session)
        } else {
            true
        }
    }

    /// Called with the common node input gate quiesced. Enumerate the
    /// initiators directly, including those that no longer have a transport.
    pub(super) async fn drain_paid_quest_callbacks(&self) -> usize {
        let sessions = match self.states.quest_callbacks.records.lock() {
            Ok(records) => records
                .values()
                .filter_map(|pending| {
                    self.callback_needs_end_path_settlement(pending)
                        .then_some(pending.session)
                })
                .collect::<Vec<_>>(),
            Err(_) => return 1,
        };
        let mut failed = usize::from(!self.reconcile_source_boss(None).await);
        for session in sessions {
            if !self.settle_paid_quest_callbacks(session).await {
                failed += 1;
            }
        }
        failed
    }

    pub(super) fn callback_content(&self) -> &[Callback] {
        #[cfg(test)]
        if let Some(content) = self.states.quest_callbacks.fixture.get() {
            return content;
        }
        if let Some(callbacks) = self
            .quest_catalogue
            .as_deref()
            .and_then(|c| c.authored_world_callbacks())
        {
            return callbacks;
        }
        callbacks()
    }

    pub(super) async fn reconcile_quest_callbacks(&self, session: GameSessionId) -> bool {
        self.quests().reconcile_quest_callbacks(session).await
    }

    pub(super) async fn use_shared_callback_handle(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        source: Option<super::item_view::ItemKey>,
        target: Option<super::item_view::ItemKey>,
        intent: Option<&oteryn_protocol_oteryn::world_object::UseIntent>,
    ) -> Option<UseOutcome> {
        self.quests()
            .use_shared_callback_handle(actor, command, source, target, intent)
            .await
    }

    pub(super) async fn use_quest_callback(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &BundleMap,
        target: &WorldObjectTarget,
    ) -> Option<UseOutcome> {
        self.quests()
            .use_quest_callback(actor, command, map, target)
            .await
    }

    #[cfg(test)]
    pub(super) async fn use_quest_callback_with_tool(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &BundleMap,
        target: &WorldObjectTarget,
        tool_use: QuestToolUse<'_>,
    ) -> Option<UseOutcome> {
        self.quests()
            .use_quest_callback_with_tool(actor, command, map, target, tool_use)
            .await
    }

    pub(super) fn publish_quest_ground_add(
        &self,
        map: &BundleMap,
        at: TilePos,
        item: Option<&str>,
        subtype: u8,
    ) {
        self.quests()
            .publish_quest_ground_add(map, at, item, subtype);
    }

    pub(super) async fn items_saved_for_steps_near(
        &self,
        session: GameSessionId,
        spot: TilePos,
    ) -> bool {
        self.quests()
            .items_saved_for_steps_near(session, spot)
            .await
    }

    pub(super) async fn step_quest_callback(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
    ) -> MovementPositionSnapshot {
        self.quests()
            .step_quest_callback(permit, actor, session, origin, entered)
            .await
    }

    pub(super) fn is_mimar_floor_step(
        &self,
        origin: MovementLocalPosition,
        direction: crate::movement::CardinalStep,
    ) -> bool {
        self.quests().is_mimar_floor_step(origin, direction)
    }

    pub(super) async fn step_blocked_quest_callback(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
        binding: (&Callback, u64),
    ) -> MovementPositionSnapshot {
        self.quests()
            .step_blocked_quest_callback(permit, actor, session, origin, entered, binding)
            .await
    }

    pub(super) async fn rollback_blocked_quest_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        generation: u64,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
        callback: &Callback,
    ) -> MovementPositionSnapshot {
        self.quests()
            .rollback_blocked_quest_step(actor, session, generation, origin, entered, callback)
            .await
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn refuse_quest_step(
        &self,
        optional_pvp: Option<bool>,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        map: &BundleMap,
        callback: &Callback,
        entered: MovementPositionSnapshot,
        origin: MovementPositionSnapshot,
        force_return: bool,
        failure_message: Option<&str>,
    ) {
        self.quests().refuse_quest_step(
            optional_pvp,
            runtime,
            states,
            actor,
            session,
            map,
            callback,
            entered,
            origin,
            force_return,
            failure_message,
        );
    }
}

pub(super) fn weapon_roll(
    root: Option<[u8; 32]>,
    command: CommandRef,
    target: u64,
    attack: i32,
) -> bool {
    use sha2::{Digest, Sha256};
    let Some(root) = root else {
        return false;
    };
    let digest = Sha256::new()
        .chain_update(b"oteryn.world.weapon-destruction.v1")
        .chain_update(command.game_session_id().as_bytes())
        .chain_update(command.command_id().get().to_be_bytes())
        .chain_update(target.to_be_bytes())
        .finalize();
    let mut occurrence = [0; 16];
    occurrence.copy_from_slice(&digest[..16]);
    super::house_destroy::destroy_roll(root, occurrence, "world.weapon.destruction.roll")
        .is_some_and(|roll| super::house_furnishing::destroy_roll_succeeds(roll, attack))
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod native_selector_tests {
    use super::*;

    #[test]
    fn trade_guard_covers_every_callback_that_can_debit_an_item() -> Result<(), String> {
        for callback in world_callbacks::load()? {
            if may_debit(&callback) {
                assert!(changes_carried_items(&callback), "{}", callback.key);
            }
        }
        Ok(())
    }

    #[test]
    fn q5_rathleton_use_selects_the_crystal_reward_payload() -> Result<(), String> {
        let state = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = world_callbacks::load_for(state.catalogue())?;
        let candidates = callbacks.iter().filter(|callback| {
            callback.trigger == Trigger::Use
                && callback.selector.appearance == Some(1855)
                && callback.selector.matches_position(Position {
                    x: 33571,
                    y: 31952,
                    floor: -14,
                })
        });
        let mut tracks = [
            ("questpc7/hero/programme", 3),
            ("questpc7/hero/constructs", 10),
            ("questpc7/hero/maxxen", 1),
            ("hero_rathleton/access_door", 0),
        ]
        .into_iter()
        .map(|(key, value)| (format!("oteryn:quest-progress/{key}"), value))
        .collect();
        let callback =
            unique_eligible(candidates.clone(), &tracks, None).ok_or("Maxxen chest Use")?;
        let reward = callback.item_reward().as_ref().ok_or("Maxxen reward")?;
        let mut outputs = std::collections::BTreeMap::from([(reward.item.as_str(), reward.count)]);
        for output in &reward.backpack_outputs {
            *outputs.entry(output.item.as_str()).or_default() += output.count;
        }
        // The mint reserves one slot for the root and one per direct output.
        assert_eq!(1 + reward.backpack_outputs.len(), outputs.len());
        // Crystal 201189f8 actions_reward.lua:4–8.
        assert_eq!(
            outputs,
            std::collections::BTreeMap::from([
                ("oteryn:item.tibia.i21203", 5),
                ("oteryn:item.tibia.i3035", 4),
                ("oteryn:item.tibia.i21897", 1),
                ("oteryn:item.tibia.i9058", 1),
                ("oteryn:item.tibia.i836", 1),
            ])
        );
        tracks.insert("oteryn:quest-progress/questpc7/hero/programme".into(), 4);
        assert!(unique_eligible(candidates, &tracks, None).is_none());
        Ok(())
    }

    #[test]
    fn orchid_cooldown_leaves_the_staging_door_usable() -> Result<(), String> {
        let loaded = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("asura")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = world_callbacks::load_for(loaded.catalogue())?;
        let find = |suffix: &str| {
            let key = format!("oteryn:quest-callback/engenc/asura/{suffix}");
            callbacks
                .iter()
                .find(|callback| callback.key == key)
                .ok_or(key)
        };
        let door = find("s3/door")?;
        let orchid = find("orchid/entry")?;
        let encounter = orchid.effects.encounter.as_ref().ok_or("encounter")?;
        let staging = Some(local(encounter.players.first().ok_or("staging tile")?.from));
        let mut tracks: std::collections::BTreeMap<_, _> = door
            .storage
            .iter()
            .chain(&orchid.storage)
            .map(|gate| (gate.track.clone(), gate.minimum))
            .collect();
        let clock = &orchid.operations().next().ok_or("Orchid cooldown")?.track;
        let now = 1_800_000_000;
        for (last_kill, expected) in [
            (now, door),
            (now - 71_999, door),
            (now - 72_000, orchid),
            (0, orchid),
        ] {
            tracks.insert(clock.clone(), last_kill);
            for pair in [[door, orchid], [orchid, door]] {
                assert_eq!(
                    unique_eligible_at(pair, &tracks, staging, Some(now)),
                    Some(expected)
                );
            }
        }
        Ok(())
    }

    #[test]
    fn q8_unnatural_selection_selects_ordered_skull_viewpoints()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::map::boot::{BootPins, BundleCollisionIndexExt, boot, tests};
        use oteryn_world_bundle::{bundle, writer};

        let id = |tag| [1, 0, 0, 0, 0, tag, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, tag];
        let world_id = crate::foundation::WorldId::decode(&id(1))?;
        let channel = crate::foundation::ChannelId::decode(&id(2))?;
        let (bytes, mut pins) =
            tests::bundle_with_items("oteryn:item.tibia.i1629", "oteryn:item.tibia.i10205");
        let mut source = bundle::read(&bytes)?;
        let mut bones = source.sectors[0].tiles[6].clone();
        // Crystal corpse.lua:69-73, with the top-level stack retained by the shipped map.
        bones.x = 33054;
        bones.y = 31312;
        bones
            .items
            .insert(1, source.sectors[0].tiles[4].items[1].clone());
        source.manifest.world.max_x = bones.x + 1;
        source.manifest.world.max_y = bones.y + 1;
        source.manifest.world.floors.insert(0, -8);
        source.sectors.insert(
            0,
            bundle::Sector {
                floor: -8,
                sx: bones.x / 32,
                sy: bones.y / 32,
                tiles: vec![bones],
            },
        );
        let bytes = writer::write(&source.manifest, &source.sectors, &source.spawns)?;
        pins.digest = bundle::read(&bytes)?.digest;
        let digest = pins
            .digest
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        let world = boot(
            &bytes,
            &BootPins {
                map_revision: format!("sha256:{digest}"),
                bundle: pins,
                start: TilePos {
                    x: 2,
                    y: 0,
                    floor: -7,
                },
            },
            world_id,
            channel,
            |key| {
                if key == "oteryn:item.tibia.i10205" {
                    return Some(crate::map::facts::ItemDefinition {
                        reference: std::num::NonZeroU32::new(2)?,
                        solid: Some(false),
                        blocks_projectile: false,
                        pickupable: false,
                        door: false,
                    });
                }
                tests::door_items(key)
            },
        )?;
        let room = crate::content::qualify_native_entry_room(world_id)?;
        let cells = world.movement_cells(room.movement_cells())?;
        let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
            cells.index()
        else {
            return Err("bundle index".into());
        };
        let loaded = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("q8")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = world_callbacks::load_for(loaded.catalogue())?;
        let position = TilePos {
            x: 33054,
            y: 31312,
            floor: -8,
        };
        let skull = callbacks
            .iter()
            .find(|callback| {
                callback.trigger == Trigger::Use
                    && callback.key == "oteryn:quest-callback/unnatural-selection-skull"
            })
            .ok_or("skull pickup callback")?;
        assert!(matches(
            index.map(),
            skull,
            placement_key(position, 2).ok_or("pile of bones")?
        ));
        assert!(!matches(
            index.map(),
            skull,
            placement_key(position, 1).ok_or("tile below the bones")?
        ));
        let reward = skull.item_reward().as_ref().ok_or("source skull reward")?;
        assert_eq!(
            (reward.item.as_str(), reward.count),
            ("oteryn:item.tibia.i10159", 1)
        );
        let [pickup] = skull.storage.as_slice() else {
            return Err("expected one skull pickup guard".into());
        };
        assert!(pickup.track.ends_with("/mission01"));
        assert_eq!((pickup.minimum, pickup.maximum, pickup.set), (1, 1, 2));
        let views = callbacks
            .iter()
            .filter(|callback| {
                callback
                    .key
                    .starts_with("oteryn:quest-callback/unnatural-selection-view-")
            })
            .collect::<Vec<_>>();
        assert_eq!(
            views
                .iter()
                .map(|view| view.storage[0].minimum)
                .collect::<std::collections::BTreeSet<_>>(),
            (1..=11).collect()
        );
        // Crystal movements_mission2_all_around_the_world.lua:20-36 registers
        // these two edges under the same fifth stage.
        for (x, y, floor, stage) in [
            (33263, 31834, -1, 1),
            (32711, 31668, -1, 2),
            (32537, 31772, -1, 3),
            (33216, 32450, -1, 4),
            (33149, 32841, -2, 5),
            (33153, 32845, -2, 5),
            (32689, 32742, -4, 6),
            (32346, 32808, -2, 7),
            (32789, 31238, -3, 8),
            (32236, 31096, -2, 9),
            (32344, 32265, 0, 10),
            (32316, 31752, 0, 11),
        ] {
            let position = tile(Position { x, y, floor });
            let ground = placement_key(position, 0).ok_or("viewpoint ground")?;
            let above = placement_key(position, 1).ok_or("object above viewpoint")?;
            let found = views
                .iter()
                .copied()
                .filter(|callback| matches(index.map(), callback, ground))
                .collect::<Vec<_>>();
            let [callback] = found.as_slice() else {
                return Err(format!("expected one callback for stage {stage}").into());
            };
            assert_eq!(callback.trigger, Trigger::StepIn);
            let [guard] = callback.storage.as_slice() else {
                return Err("expected one stage guard".into());
            };
            assert_eq!(
                (guard.minimum, guard.maximum, guard.set),
                (stage, stage, stage + 1)
            );
            let [skull] = callback.present.as_slice() else {
                return Err("expected exactly one carried-item prerequisite".into());
            };
            assert_eq!(
                (skull.item.as_str(), skull.count),
                ("oteryn:item.tibia.i10159", 1)
            );
            let catalogue = loaded.catalogue();
            let transition = catalogue
                .transition(&callback.key)
                .ok_or("lowered viewpoint")?;
            let mut tracks = std::collections::BTreeMap::from([(guard.track.clone(), stage)]);
            let changes = catalogue
                .evaluate(transition, &tracks, 0)
                .map_err(|error| format!("{error:?}"))?;
            let [change] = changes.as_slice() else {
                return Err("expected exactly one mission change".into());
            };
            assert_eq!((change.before, change.after), (stage, stage + 1));
            tracks.insert(guard.track.clone(), stage + 1);
            assert_eq!(
                catalogue.evaluate(transition, &tracks, 0),
                Err(oteryn_gameplay_quests::quest::QuestRefusal::StageMismatch)
            );
            assert!(!matches(index.map(), callback, above));
            assert!(!callback.return_on_failure);
        }
        Ok(())
    }

    #[test]
    fn a_passage_authored_for_two_quests_still_carries_the_player() -> Result<(), String> {
        let callbacks = world_callbacks::load()?;
        for (first, second) in [
            (
                "galthen-forest-entry",
                "royal-bounacean-advisor/forest-entry",
            ),
            (
                "galthen-forest-return",
                "royal-bounacean-advisor/forest-return",
            ),
            (
                "grimvale-ancient-exit-5",
                "questpc7-grimvale-ancient-feud-exit-yirkas_blue_scales",
            ),
            (
                "secret-library/museum-trial-entry",
                "secret-library-museum-last-room",
            ),
        ] {
            let find = |name: &str| {
                let key = format!("oteryn:quest-callback/{name}");
                callbacks.iter().find(|row| row.key == key).ok_or(key)
            };
            let (first, second) = (find(first)?, find(second)?);
            assert_eq!(first.teleport, second.teleport);
            let tracks = std::collections::BTreeMap::new();
            for order in [[first, second], [second, first]] {
                assert_eq!(
                    unique_eligible(order, &tracks, None).map(|row| &row.key),
                    Some(&second.key)
                );
            }
        }
        Ok(())
    }

    #[test]
    fn unread_lion_sign_selects_one_milestone_in_either_order() -> Result<(), String> {
        let callbacks = world_callbacks::load()?;
        for animal in ["snake", "lizard", "scorpion", "hyena"] {
            let find = |prefix| {
                let key = format!("oteryn:quest-callback/{prefix}{animal}");
                callbacks.iter().find(|row| row.key == key).ok_or(key)
            };
            let native = find("authored-lions-rock-inscription-")?;
            let tales = find("tibia-tales/lion-sign-")?;
            let mut tracks = std::collections::BTreeMap::from([
                (native.storage[0].track.clone(), 0),
                (native.storage[1].track.clone(), 5),
            ]);
            for order in [[native, tales], [tales, native]] {
                assert_eq!(
                    unique_eligible(order, &tracks, None).map(|c| &c.key),
                    Some(&native.key)
                );
            }
            tracks.insert(native.storage[0].track.clone(), 1);
            assert!(unique_eligible([native, tales], &tracks, None).is_none());
        }
        Ok(())
    }

    #[test]
    fn native_selector_mismatch_never_falls_back_to_empty_legacy_selector()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::map::boot::BundleCollisionIndexExt;
        let world = crate::map::boot::tests::door_world()?;
        let mut world_bytes = [1; 16];
        world_bytes[6] = 0x70;
        world_bytes[8] = 0x80;
        let world_id = crate::foundation::WorldId::decode(&world_bytes)?;
        let room = crate::content::qualify_native_entry_room(world_id)?;
        let cells = world.movement_cells(room.movement_cells())?;
        let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
            cells.index()
        else {
            return Err("bundle index".into());
        };
        let map = index.map();
        let position = crate::map::boot::tests::DOOR_AT;
        let key = crate::map::view::placement_key(position, 1).ok_or("source key")?;
        let base = map
            .overlay
            .base()
            .tile(position.x, position.y, position.floor)
            .ok_or("source tile")?;
        let id = *base
            .ids()
            .iter()
            .zip(base.depths())
            .filter(|(_, depth)| **depth == 0)
            .nth(1)
            .ok_or("source object")?
            .0;
        let appearance = map
            .facts
            .base_entry(position, 1, id)
            .ok_or("source appearance")?
            .appearance_id;
        let mut callback = world_callbacks::load()?
            .into_iter()
            .next()
            .ok_or("callback")?;
        callback.key = "oteryn:quest-callback/native-selector-regression".into();
        callback.selector.position = None;
        callback.selector.unique = None;
        callback.selector.action = None;
        callback.selector.appearance = None;
        callback.selector.native = Some(world_callbacks::NativeSelector {
            position: Position {
                x: position.x,
                y: position.y,
                floor: position.floor,
            },
            ordinal: 1,
            appearance,
        });
        assert!(
            matches(map, &callback, key),
            "real bare source binds exactly"
        );
        callback
            .selector
            .native
            .as_mut()
            .ok_or("selector")?
            .position
            .x += 1;
        assert!(
            !matches(map, &callback, key),
            "wrong native position must not use all-None legacy fallback"
        );
        callback.selector.appearance = Some(appearance);
        assert!(
            !matches(map, &callback, key),
            "appearance alone cannot authorize native mismatch fallback"
        );
        callback.selector.position = Some(Position {
            x: position.x,
            y: position.y,
            floor: position.floor,
        });
        assert!(
            matches(map, &callback, key),
            "retained exact legacy source position and door appearance remain valid"
        );
        callback.selector.position = None;
        callback.selector.appearance = None;

        callback
            .selector
            .native
            .as_mut()
            .ok_or("selector")?
            .position
            .x -= 1;
        callback
            .selector
            .native
            .as_mut()
            .ok_or("selector")?
            .appearance = appearance.checked_add(1).ok_or("appearance")?;
        assert!(
            !matches(map, &callback, key),
            "wrong native appearance must not use legacy fallback"
        );
        callback
            .selector
            .native
            .as_mut()
            .ok_or("selector")?
            .appearance = appearance;
        callback.selector.native.as_mut().ok_or("selector")?.ordinal = 0;
        assert!(
            !matches(map, &callback, key),
            "wrong native stack ordinal must not use legacy fallback"
        );
        Ok(())
    }
}

#[cfg(test)]
mod step_in_tests;
