//! The pinned hometown catalogue and temple step callbacks.
use super::*;
use crate::foundation::{MovementLocalPosition, MovementPositionSnapshot};
use crate::map::overlay::TilePos;
use crate::map::view::{MapFacts, placement_key};

oteryn_gameplay_domain::content_profile!(include_str!("../../../../../content/services/travel/premium-tiles.json"),
    adventurers_guild_return_action: u16,
    floor: i16,
    tile: (i32,i32),
    x: (i32,i32),
    y: (i32,i32),
);

/// Crystal 201189f8 `data-global/scripts/movements/teleport/adventurers_guild.lua:3-20`.
const ADVENTURERS_GUILD_RETURN_ACTION: u16 = PROFILE.adventurers_guild_return_action;
// Crystal src/utils/utils_definitions.hpp:66, CONST_ME_TELEPORT.
pub(super) const TELEPORT_EFFECT: u16 = 11;

/// A home town that was not committed. `busy` means the durability holder was not
/// available, so nothing was decided and the caller may run the same commit again.
struct HomeTownFailure {
    cause: String,
    busy: Option<super::HolderBusy>,
}

impl HomeTownFailure {
    fn durable(
        cause: &impl std::fmt::Debug,
        error: Option<&crate::durability::DurabilityError>,
    ) -> Self {
        Self {
            cause: format!("{cause:?}"),
            busy: error.and_then(|error| {
                super::checkout_outcome(error).or_else(|| {
                    matches!(
                        error,
                        crate::durability::DurabilityError::RootPassDeadlineExceeded
                    )
                    .then(super::HolderBusy::deadline)
                })
            }),
        }
    }
}

impl From<&str> for HomeTownFailure {
    fn from(cause: &str) -> Self {
        Self {
            cause: cause.into(),
            busy: None,
        }
    }
}

/// Crystal/Canary citizen.lua: these are placement unique ids, not appearance ids.
fn citizen_town(unique: u16) -> Option<u32> {
    Some(match unique {
        9056 => 6,
        9057 => 8,
        9058 => 9,
        9059 => 5,
        9060 => 7,
        9061 => 13,
        9062 => 10,
        9063 => 11,
        9064 => 14,
        9065 => 15,
        9066 => 16,
        9067 => 17,
        9068 => 12,
        9240 => 18,
        9500 => 21,
        9510 => 20,
        9515 => 22,
        _ => return None,
    })
}

/// Crystal 201189f8 `data-global/scripts/creaturescripts/others/login.lua:5-8` and
/// `data-global/lib/tables/town.lua:1-30`: the hometowns in the free-account area. Dawnport
/// Tutorial, Island of Destiny and Targuna occur in Crystal's name list but are not hometowns in
/// the pinned Oteryn catalogue, so they deliberately do not occur in this id partition. Yalahar
/// 17 is added by the accepted Premium decision (PREMIUM-ACTIVATION-0 §4.5, D70: "the six free
/// cities (Yalahar included)"), which Crystal's list predates.
const FREE_ACCOUNT_TOWNS: [u32; 8] = [2, 3, 5, 6, 7, 8, 9, 17];
/// The remaining hometowns admitted by the pinned catalogue are Premium territory. Crystal's
/// two movement-side checks agree with the boundary: `premium_bridge.lua:1-17` protects the
/// Rookgaard Premium bridge, while `oramond/teleport.lua:1-29` makes each Oramond destination's
/// Premium flag explicit. Non-hometown engine towns and unknown ids are intentionally unclassified.
const PREMIUM_ACCOUNT_TOWNS: [u32; 11] = [10, 11, 12, 13, 14, 15, 16, 18, 20, 21, 22];
/// The same file, :5 (`defaultTown = "Thais"`): where a home town in the premium area moves.
const FREE_ACCOUNT_DEFAULT_TOWN: u32 = 8;

/// P20 (the same file, :8): a home town outside the free-account area.
fn premium_area_town(town: u32) -> Option<bool> {
    FREE_ACCOUNT_TOWNS
        .contains(&town)
        .then_some(false)
        .or_else(|| PREMIUM_ACCOUNT_TOWNS.contains(&town).then_some(true))
}

/// Crystal `login.lua:15`.
const PREMIUM_EXPIRED_TEXT: &str = "Your premium time has expired!";
const PREMIUM_TILE_EXPIRED_TEXT: &str =
    "Your premium has expired. You are being teleported to a free town.";

/// Crystal gamestore/init.lua `processTempleTeleportPurchase`.
const STORE_TELEPORT_TEXT: &str = "You have been teleported to your hometown.";

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Crystal 201189f8, `data/XML/specialtiles.xml`: one tile and an inclusive rectangle.
    /// Interpret them only in the saved row's admitted World.
    pub(super) async fn saved_premium_tile(
        &self,
        decided: &last_position::AdmissionPosition,
    ) -> bool {
        let last_position::AdmissionPosition::Stored(stored) = decided else {
            return false;
        };
        let cell = stored.record.cell;
        if stored.record.world_id != self.world_id
            || cell.floor != PROFILE.floor
            || !((cell.x, cell.y) == PROFILE.tile
                || ((PROFILE.x.0..=PROFILE.x.1).contains(&cell.x)
                    && (PROFILE.y.0..=PROFILE.y.1).contains(&cell.y)))
        {
            return false;
        }
        let Some(map) = self.bundle_map() else {
            return false;
        };
        use crate::map::view::MapFacts;
        let tile = crate::map::overlay::TilePos {
            x: cell.x as u16,
            y: cell.y as u16,
            floor: -7,
        };
        if map.facts.house_tile(tile) {
            return false;
        }
        let pinned_digest = self
            .runtime
            .lock()
            .await
            .content_pin()
            .server_artifact_digest();
        let door = self.door.lock().await;
        respawn_cell_admissible(
            self.movement_cells().index(),
            self.movement_cells().scope(),
            self.world_id,
            pinned_digest,
            door.blocking_cells(),
            MovementLocalPosition {
                x: cell.x,
                y: cell.y,
                floor: cell.floor,
            },
        )
    }

    #[cfg(test)]
    pub(super) async fn premium_ended_temple(
        &self,
        account: [u8; 16],
        session: GameSessionId,
    ) -> Option<MovementLocalPosition> {
        self.premium_ended_entry_temple(account, session, false)
            .await
    }

    /// P20 selects Thais for an ended entitlement on a special tile or with a Premium hometown.
    pub(super) async fn premium_ended_entry_temple(
        &self,
        account: [u8; 16],
        session: GameSessionId,
        on_premium_tile: bool,
    ) -> Option<MovementLocalPosition> {
        let coordinator = self.premium_coordinator?;
        let table = &self.bundle_map()?.overlay.base().subareas;
        let temple = table.town(FREE_ACCOUNT_DEFAULT_TOWN)?.temple?;
        if !on_premium_tile && premium_area_town(self.home_town(session, None).await?) != Some(true)
        {
            return None;
        }
        // Settle delivery, then load the durable fence: this account's pulls start only after
        // admission, and an ended entitlement is a restrictive durable fact.
        let _ = coordinator.premium_gate(account).await;
        let _ = coordinator.consumer().load(self.root, account).await;
        if !coordinator.premium_entitlement_ended(account) {
            return None;
        }
        Some(MovementLocalPosition {
            x: i32::from(temple.x),
            y: i32::from(temple.y),
            floor: i16::from(-temple.floor),
        })
    }

    /// Persist the actual P20 placement and consume its obligation before changing citizenship.
    pub(super) async fn commit_premium_ended_relocation(
        &self,
        session: GameSessionId,
        actor: ExactActorRef,
        decided: &last_position::AdmissionPosition,
        placed: crate::durability::character_last_position::FinalLastPosition,
        on_premium_tile: bool,
    ) -> Result<(), String> {
        use last_position::AdmissionPosition;
        let relocation = crate::durability::character_home_town::HomeTownRelocation {
            placed,
            respawn: match decided {
                AdmissionPosition::Respawn(pending) => Some(pending.occurrence),
                _ => None,
            },
            arrival: match decided {
                AdmissionPosition::Arrival(pending, _, _) => Some(pending.occurrence),
                _ => None,
            },
            temple_teleport: None,
        };
        let town = self
            .commit_home_town(
                session,
                Some(actor),
                Some(FREE_ACCOUNT_DEFAULT_TOWN),
                Some(relocation),
                self,
            )
            .await
            .map_err(|failure| failure.cause)?;
        if town != FREE_ACCOUNT_DEFAULT_TOWN {
            return Err("premium_relocation_town_mismatch".into());
        }
        let text = if on_premium_tile {
            PREMIUM_TILE_EXPIRED_TEXT
        } else {
            PREMIUM_EXPIRED_TEXT
        };
        self.states.chat.stage_relocation_notice(session, text);
        Ok(())
    }

    /// The temple a waiting Store Temple Teleport enters at, with the unchanged home town.
    /// Only a login that would return to its saved cell uses one; a respawn or an arrival
    /// already decides the cell and leaves the purchase for the next login.
    pub(super) async fn store_teleport_temple(
        &self,
        session: GameSessionId,
        decided: &last_position::AdmissionPosition,
    ) -> Option<(u32, MovementLocalPosition)> {
        if !matches!(decided, last_position::AdmissionPosition::Stored(row)
            if row.record.world_id == self.world_id)
        {
            return None;
        }
        self.bundle_map()?.overlay.base().subareas.default_town?;
        let town = self.home_town(session, None).await?;
        let temple = self.home_temple_in_world(session, self).await?;
        Some((town, temple))
    }

    /// Save the temple as the position and burn the purchase that led there.
    pub(super) async fn commit_store_teleport(
        &self,
        session: GameSessionId,
        actor: ExactActorRef,
        placed: crate::durability::character_last_position::FinalLastPosition,
        town: u32,
        purchase: [u8; 16],
    ) -> Result<(), String> {
        let relocation = crate::durability::character_home_town::HomeTownRelocation {
            placed,
            respawn: None,
            arrival: None,
            temple_teleport: Some(purchase),
        };
        self.commit_home_town(session, Some(actor), Some(town), Some(relocation), self)
            .await
            .map_err(|failure| failure.cause)?;
        self.states
            .chat
            .stage_relocation_notice(session, STORE_TELEPORT_TEXT);
        Ok(())
    }

    pub(super) async fn home_temple(
        &self,
        session: GameSessionId,
    ) -> Option<MovementLocalPosition> {
        let scope = self.runtime.lock().await.binding().runtime_scope();
        if matches!(scope, crate::foundation::RuntimeScopeRefV1::Instance { .. }) {
            return self.activity_home_temple(session).await;
        }
        self.home_temple_in_world(session, self).await
    }

    /// The current Instance supplies authority to read citizenship; the retained
    /// origin Channel supplies the authored temple catalogue and physical pin.
    async fn activity_home_temple(&self, session: GameSessionId) -> Option<MovementLocalPosition> {
        let fence = self.current_quest_fence(session).await.ok()??;
        let placement =
            crate::durability::activity_handoff::ActivityHandoffOwner::new(self.root.clone())
                .read_return_placement(self.character, self.holder, fence.item_fence())
                .await
                .ok()??;
        let origin = self.activity_runtimes.get(
            placement.destination_scope,
            placement.destination_generation.get(),
        )?;
        let origin_view = self.runtime_view(&origin);
        let pin = placement.exit_position;
        {
            let runtime = origin.runtime.lock().await;
            runtime.owner_fence().ok()?;
            if runtime.binding().runtime_scope() != placement.destination_scope
                || runtime.binding().scope_generation() != placement.destination_generation
                || runtime.content_pin().frame_binding_digest() != pin.coordinate_frame_digest
                || runtime.map_revision_digest() != pin.map_revision_digest
                || runtime.content_pin().server_artifact_digest() != pin.server_artifact_digest
            {
                return None;
            }
        }
        let temple = self.home_temple_in_world(session, &origin_view).await?;
        let doors = origin.door.lock().await;
        super::respawn_cell_admissible(
            origin_view.movement_cells().index(),
            origin_view.movement_cells().scope(),
            placement.destination_scope.world_id(),
            pin.server_artifact_digest,
            doors.blocking_cells(),
            temple,
        )
        .then_some(temple)
    }

    async fn home_temple_in_world(
        &self,
        session: GameSessionId,
        world: &Self,
    ) -> Option<MovementLocalPosition> {
        let Some(map) = world.bundle_map() else {
            return Some(world.runtime.lock().await.respawn_position());
        };
        let table = &map.overlay.base().subareas;
        // Synthetic fixture Worlds without a hometown catalogue keep their fixture start.
        if table == &Default::default() {
            return Some(world.runtime.lock().await.respawn_position());
        }
        let town = self.home_town_in_world(session, None, world).await?;
        // TUTORIAL-1 retains its accepted islet exception. Read the durable step now;
        // the death transaction resets that same step when it records the islet cell.
        if self.tutorial_enabled().await {
            let fence = self.current_quest_fence(session).await.ok()??;
            if let Some(stored) = self.tutorial_progress(fence).await.ok()?
                && stored.progress.step != oteryn_gameplay_quests::tutorial::TutorialStep::Departed
            {
                let build = self
                    .root
                    .read_character_build_state(self.character, fence.character_id)
                    .await
                    .ok()?;
                let group = self
                    .root
                    .read_familiar_group(self.character, self.holder, fence)
                    .await
                    .ok()??;
                if oteryn_gameplay_quests::tutorial::tutorial_transition(
                    true,
                    Some(stored.progress),
                    oteryn_gameplay_quests::tutorial::TutorialEvent::Death,
                    build.vocation(),
                    group.access(),
                )
                .is_some_and(|next| next.place_islet)
                {
                    let (x, y, floor) = oteryn_gameplay_quests::tutorial::ISLET_TEMPLE;
                    return Some(MovementLocalPosition { x, y, floor });
                }
            }
        }
        let temple = table.town(town)?.temple?;
        Some(MovementLocalPosition {
            x: i32::from(temple.x),
            y: i32::from(temple.y),
            floor: i16::from(-temple.floor),
        })
    }

    pub(super) async fn home_town(
        &self,
        session: GameSessionId,
        citizenship: Option<(ExactActorRef, u32)>,
    ) -> Option<u32> {
        self.home_town_in_world(session, citizenship, self).await
    }

    async fn home_town_in_world(
        &self,
        session: GameSessionId,
        citizenship: Option<(ExactActorRef, u32)>,
        world: &Self,
    ) -> Option<u32> {
        self.commit_home_town(
            session,
            citizenship.map(|(actor, _)| actor),
            citizenship.map(|(_, town)| town),
            None,
            world,
        )
        .await
        .ok()
    }

    pub(super) async fn initialize_entry_home_town(
        &self,
        session: GameSessionId,
    ) -> Result<(), String> {
        self.commit_home_town(session, None, None, None, self)
            .await
            .map(|_| ())
            .map_err(|failure| failure.cause)
    }

    /// [`Self::home_town`]; a citizenship chosen by an actor's step also proves that actor's
    /// bound lease. P20 commits only after the first-entry step binds the lease and places it.
    async fn commit_home_town(
        &self,
        session: GameSessionId,
        actor: Option<ExactActorRef>,
        citizenship: Option<u32>,
        relocation: Option<crate::durability::character_home_town::HomeTownRelocation>,
        world: &Self,
    ) -> Result<u32, HomeTownFailure> {
        let map = world.bundle_map().ok_or("home_town_map_missing")?;
        let table = &map.overlay.base().subareas;
        let default = table.default_town.ok_or("default_town_missing")?;
        if citizenship.is_some_and(|id| table.town(id).is_none()) {
            return Err("citizenship_town_missing".into());
        }
        let fence = if citizenship.is_some() {
            // The step's own unused field pass may still be returning here; a busy
            // holder must not throw the new citizen back to the origin tile.
            super::AdmissionRetryBudget::for_command(self.root)
                .retry_command_guard(async || self.current_quest_fence_durable(session).await)
                .await
        } else {
            self.current_quest_fence_durable(session).await
        };
        let mut fence = fence
            .map_err(|error| HomeTownFailure::durable(&error, Some(&error)))?
            .ok_or("home_town_fence_missing")?;
        // A Channel must match this composed owner. An activity may read its
        // existing World citizenship, but cannot claim a private citizen tile.
        if fence.runtime_scope.world_id() != self.world_id
            || match fence.runtime_scope {
                crate::foundation::RuntimeScopeRefV1::Channel { channel_id, .. } => {
                    channel_id != self.channel_id
                }
                crate::foundation::RuntimeScopeRefV1::Instance { .. } => citizenship.is_some(),
            }
        {
            return Err("home_town_scope_mismatch".into());
        }
        {
            let runtime = self.runtime.lock().await;
            if runtime.binding().runtime_scope() != fence.runtime_scope
                || runtime.binding().scope_generation() != fence.scope_ownership_generation
                || runtime.owner_fence().is_err()
            {
                return Err("home_town_runtime_fence_mismatch".into());
            }
            if let Some(actor) = actor {
                let lease = runtime
                    .bound_attacker_lease(actor, session)
                    .map_err(|_| "home_town_lease_missing")?;
                if lease.character_id().as_bytes() != fence.character_id.as_bytes()
                    || lease.generation() != fence.character_lease_generation
                {
                    return Err("home_town_lease_mismatch".into());
                }
            }
        }
        let mut slot = self.revision_sequencer.acquire(fence.character_id).await;
        fence.expected_character_revision = slot
            .write_cursor(self.root, self.character)
            .await
            .map_err(|error| {
                use crate::durability::character_authority::CharacterAuthorityError;
                let durable = match &error {
                    CharacterAuthorityError::Unavailable(durable) => Some(durable),
                    _ => None,
                };
                HomeTownFailure::durable(&error, durable)
            })?;
        let outcome = self
            .root
            .character_home_town(
                self.character,
                self.holder,
                fence,
                default,
                citizenship,
                relocation,
            )
            .await;
        slot.observe_home_town();
        outcome.map_err(|error| {
            use crate::durability::character_progression::CharacterProgressionError;
            let durable = match &error {
                CharacterProgressionError::Unavailable(durable) => Some(durable),
                _ => None,
            };
            HomeTownFailure::durable(&error, durable)
        })
    }

    /// Inspect the stepped-on tile even if a map teleport has already moved the actor.
    /// `Err` leaves the actor where it is: a busy holder refused nothing, so the step
    /// callback runs again instead of returning the new citizen to the origin tile.
    pub(super) async fn citizen_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        direction: StepDirection,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
    ) -> Result<MovementPositionSnapshot, super::HolderBusy> {
        let Some(map) = self.bundle_map() else {
            return Ok(entered);
        };
        let p = origin.position();
        let (dx, dy) = direction.delta();
        let (Ok(x), Ok(y), Ok(floor)) = (
            u16::try_from(p.x + dx),
            u16::try_from(p.y + dy),
            i8::try_from(-p.floor),
        ) else {
            return Ok(entered);
        };
        let Some(tile) = map.overlay.base().tile(x, y, floor) else {
            return Ok(entered);
        };
        let ordinals = (0..tile.depths().iter().filter(|d| **d == 0).count())
            .filter_map(|ordinal| u8::try_from(ordinal).ok());
        let source = TilePos { x, y, floor };
        if ordinals
            .clone()
            .filter_map(|ordinal| placement_key(source, ordinal))
            .any(|key| {
                map.facts.action_at(key) == Some(ADVENTURERS_GUILD_RETURN_ACTION)
                    && !map.facts.base_hidden(key)
            })
        {
            return Ok(self
                .adventurers_guild_return(actor, session, entered, map, source)
                .await?
                .unwrap_or(entered));
        }
        let mut citizens = ordinals
            .filter_map(|ordinal| tile.unique(ordinal))
            .filter_map(|entry| citizen_town(entry.unique));
        let Some(town) = citizens.next() else {
            return Ok(entered);
        };
        if citizens.next().is_some() {
            return Ok(entered);
        }
        let Some(temple) = map
            .overlay
            .base()
            .subareas
            .town(town)
            .and_then(|a| a.temple)
        else {
            return Ok(entered);
        };
        let current = {
            let runtime = self.runtime.lock().await;
            runtime.read_actor_position(actor) == Ok(entered)
                && runtime.player_control_facts(actor, session).is_ok()
        };
        if !current {
            return Ok(entered);
        }
        let committed = match self
            .commit_home_town(session, Some(actor), Some(town), None, self)
            .await
        {
            Ok(committed) => Some(committed),
            Err(HomeTownFailure {
                busy: Some(busy), ..
            }) => return Err(busy),
            Err(HomeTownFailure { busy: None, .. }) => None,
        };
        if town == 16 && committed.is_some_and(|id| id != town) {
            self.states.chat.push_quest_feedback(
                session,
                "You first need to absolve the Barbarian Test Quest to become citizen!",
            );
        }
        let target = if committed.is_some() {
            MovementLocalPosition {
                x: i32::from(temple.x),
                y: i32::from(temple.y),
                floor: i16::from(-temple.floor),
            }
        } else {
            origin.position()
        };
        let mut runtime = self.runtime.lock().await;
        if runtime.read_actor_position(actor) != Ok(entered) {
            return Ok(entered);
        }
        let states = self.states.spell_states.lock().await;
        let closed = crate::map::floor::BundleDoors(&map.facts);
        let blocked = super::pvp_live::pz_blocked(&states, actor, session, self.owner_now());
        // Another creature on the temple tile does not refuse the landing (`FLAG_NOLIMIT`).
        if let Ok(proof) = crate::map::floor::prepare_quest_step_refusal(
            &runtime,
            self.movement_cells(),
            actor,
            session,
            entered,
            target,
            blocked,
            &closed,
        ) {
            // Crystal 201189f8 data-global/scripts/movements/teleport/citizen.lua:46-49:
            // successful citizenship is confirmed after the temple teleport.
            if runtime.commit_source_step(proof).is_ok()
                && committed == Some(town)
                && let Some(area) = map.overlay.base().subareas.town(town)
            {
                self.states.chat.push_quest_feedback(
                    session,
                    &format!("You are now a citizen of {}.", area.name),
                );
            }
        }
        Ok(runtime.read_actor_position(actor).unwrap_or(entered))
    }

    /// No arrival: nothing but this exit moves a player who stands still, so it runs again,
    /// for a bounded time. A dead player's respawn owns the placement.
    async fn unfinished_guild_return(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<Option<MovementPositionSnapshot>, super::HolderBusy> {
        let moves = &self.states.guild_stone_moves;
        if self.states.spell_states.lock().await.is_dead(actor) {
            moves.exit_is_over(session);
            return Ok(None);
        }
        if moves.exit_may_run_again(session) {
            return Err(super::HolderBusy::deadline());
        }
        super::adventurers_stone::report_stone_move("exit", "gave_up");
        Ok(None)
    }

    /// The Guild exit consumes the Stone's attunement or uses the citizen temple.
    /// `Err` is a busy holder that decided nothing, or a travel that is started and not
    /// finished: the exit runs again. `None` leaves the actor on the exit tile.
    async fn adventurers_guild_return(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        entered: MovementPositionSnapshot,
        map: &crate::map::boot::BundleMap,
        source: TilePos,
    ) -> Result<Option<MovementPositionSnapshot>, super::HolderBusy> {
        let unmoved = |failure: HomeTownFailure| failure.busy.map_or(Ok(None), Err);
        let scope = crate::foundation::RuntimeScopeRefV1::channel(self.world_id, self.channel_id);
        if map.overlay.runtime_scope() != scope {
            return Ok(None);
        }
        // A step cut by its deadline runs this callback again. A travel it already started keeps
        // its record: finish that one, because a second travel never starts beside it.
        if self.states.guild_stone_moves.held(session) {
            if !self.resume_guild_stone_move(actor, session).await {
                return self.unfinished_guild_return(actor, session).await;
            }
            self.states.guild_stone_moves.exit_is_over(session);
            return Ok(self.runtime.lock().await.read_actor_position(actor).ok());
        }
        let budget = super::AdmissionRetryBudget::for_command(self.root);
        let fence = match budget
            .retry_command_guard(async || self.current_quest_fence_durable(session).await)
            .await
        {
            Ok(Some(fence)) => fence.item_fence(),
            Ok(None) => return Ok(None),
            Err(error) => return unmoved(HomeTownFailure::durable(&error, Some(&error))),
        };
        let origin = match budget
            .retry_command_guard(async || {
                self.root
                    .read_guild_stone_origin(self.character, self.holder, fence)
                    .await
            })
            .await
        {
            Ok(origin) => origin,
            Err(error) => return unmoved(HomeTownFailure::durable(&error, Some(&error))),
        };
        let town = match origin {
            Some(town) => town,
            None => match self.commit_home_town(session, None, None, None, self).await {
                Ok(town) => town,
                Err(failure) => return unmoved(failure),
            },
        };
        let Some(temple) = map
            .overlay
            .base()
            .subareas
            .town(town)
            .and_then(|area| area.temple)
        else {
            return Ok(None);
        };
        let target = MovementLocalPosition {
            x: i32::from(temple.x),
            y: i32::from(temple.y),
            floor: -i16::from(temple.floor),
        };
        if origin.is_some() {
            let _permit = match self.spell_lane_permit().await {
                Ok(permit) => permit,
                Err(error) => return unmoved(HomeTownFailure::durable(&error, Some(&error))),
            };
            let Ok(id) = crate::foundation::CommandId::new(entered.revision()) else {
                return Ok(None);
            };
            // The travel parks only a checkout that issued nothing.
            let travelled = super::holder_attempt(super::holder_wait_guarded(), self.commit_stone_move(map, super::adventurers_stone::StoneMove {
                actor, fence,
                command: crate::foundation::CommandRef::new(session, id),
                expected: entered, destination: target,
                travel: crate::durability::quest_state::adventurers_stone::GuildStoneTravel::Return { town },
            })).await?;
            return match travelled {
                Some(arrival) => {
                    self.states.guild_stone_moves.exit_is_over(session);
                    Ok(Some(arrival))
                }
                None => self.unfinished_guild_return(actor, session).await,
            };
        }
        let mut runtime = self.runtime.lock().await;
        if runtime.binding().runtime_scope() != scope || runtime.owner_fence().is_err() {
            return Ok(None);
        }
        let states = self.states.spell_states.lock().await;
        if states.is_dead(actor) {
            return Ok(None);
        }
        let closed = crate::map::floor::BundleDoors(&map.facts);
        let blocked = super::pvp_live::pz_blocked(&states, actor, session, self.owner_now());
        let Ok(proof) = crate::map::floor::prepare_quest_step_refusal(
            &runtime,
            self.movement_cells(),
            actor,
            session,
            entered,
            target,
            blocked,
            &closed,
        ) else {
            super::adventurers_stone::report_stone_move("home_landing", "refused");
            return Ok(None);
        };
        let Ok(arrival) = runtime.commit_source_step(proof) else {
            return Ok(None);
        };
        let _ = map.facts.emit_movement_effect(source, TELEPORT_EFFECT);
        let _ = map.facts.emit_movement_effect(
            TilePos {
                x: temple.x,
                y: temple.y,
                floor: temple.floor,
            },
            TELEPORT_EFFECT,
        );
        Ok(Some(arrival))
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    /// P20: Crystal 201189f8 `data-global/lib/tables/town.lua:1-30` supplies the ids and
    /// `login.lua:6` the free names; the hometown subset is pinned in area-report.json.
    #[test]
    fn p20_pinned_hometowns_have_a_complete_premium_partition() {
        let free = [2, 3, 5, 6, 7, 8, 9, 17];
        let premium = [10, 11, 12, 13, 14, 15, 16, 18, 20, 21, 22];
        for town in free {
            assert_eq!(super::premium_area_town(town), Some(false), "town {town}");
        }
        for town in premium {
            assert_eq!(super::premium_area_town(town), Some(true), "town {town}");
        }
        for non_hometown in [1, 4, 19, 23, 24, 25, 26, 32, 33, 34] {
            assert_eq!(super::premium_area_town(non_hometown), None);
        }
    }
}
