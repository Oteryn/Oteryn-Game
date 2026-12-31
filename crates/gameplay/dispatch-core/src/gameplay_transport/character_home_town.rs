//! Core part of `gameplay_transport::character_home_town`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::BundleCollisionIndexExt;
use super::*;
use crate::foundation::MovementLocalPosition;

oteryn_gameplay_domain::content_profile!(include_str!("../../../../../content/services/travel/premium-tiles.json"),
    adventurers_guild_return_action: u16,
    floor: i16,
    tile: (i32,i32),
    x: (i32,i32),
    y: (i32,i32),
);

// Crystal src/utils/utils_definitions.hpp:66, CONST_ME_TELEPORT.
pub const TELEPORT_EFFECT: u16 = 11;

/// Crystal 201189f8 `data-global/scripts/movements/teleport/adventurers_guild.lua:3-20`.
pub const ADVENTURERS_GUILD_RETURN_ACTION: u16 = PROFILE.adventurers_guild_return_action;

/// A home town that was not committed. `busy` means the durability holder was not
/// available, so nothing was decided and the caller may run the same commit again.
pub struct HomeTownFailure {
    cause: String,
    pub busy: Option<super::HolderBusy>,
    /// The database could not answer now, so the home town is not known.
    unreadable: bool,
}

impl HomeTownFailure {
    pub fn durable(
        cause: &impl std::fmt::Debug,
        error: Option<&crate::durability::DurabilityError>,
    ) -> Self {
        Self {
            cause: format!("{cause:?}"),
            unreadable: error.is_some_and(super::command_write::database_unreadable),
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
            unreadable: false,
        }
    }
}

/// The same file, :5 (`defaultTown = "Thais"`): where a home town in the premium area moves.
pub const FREE_ACCOUNT_DEFAULT_TOWN: u32 = 8;

/// Crystal `login.lua:15`.
const PREMIUM_EXPIRED_TEXT: &str = "Your premium time has expired!";

const PREMIUM_TILE_EXPIRED_TEXT: &str =
    "Your premium has expired. You are being teleported to a free town.";

/// Crystal gamestore/init.lua `processTempleTeleportPurchase`.
const STORE_TELEPORT_TEXT: &str = "You have been teleported to your hometown.";

impl AdmissionOwners<'_, '_, '_> {
    /// The map view of a bundle World, which its movement cells carry; `None` on a fixture
    /// World.
    pub fn bundle_map(&self) -> Option<&crate::map::boot::BundleMap> {
        match self.movement_cells.index() {
            crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) => {
                Some(index.map())
            }
            _ => None,
        }
    }

    /// Persist the actual P20 placement and consume its obligation before changing citizenship.
    pub async fn commit_premium_ended_relocation(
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

    /// Save the temple as the position and burn the purchase that led there.
    pub async fn commit_store_teleport(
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

    pub async fn home_town(
        &self,
        session: GameSessionId,
        citizenship: Option<(ExactActorRef, u32)>,
    ) -> Option<u32> {
        self.home_town_in_world(session, citizenship, self).await
    }

    pub async fn home_town_in_world(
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

    /// The home town of `session`, `None` when it has none here. A read that the database could
    /// not serve now is an error, because it proves nothing about the town.
    async fn read_home_town(
        &self,
        session: GameSessionId,
        world: &Self,
    ) -> Result<Option<u32>, String> {
        match self
            .commit_home_town(session, None, None, None, world)
            .await
        {
            Ok(town) => Ok(Some(town)),
            Err(failure) if failure.unreadable => Err(failure.cause),
            Err(_) => Ok(None),
        }
    }

    pub async fn initialize_entry_home_town(&self, session: GameSessionId) -> Result<(), String> {
        self.commit_home_town(session, None, None, None, self)
            .await
            .map(|_| ())
            .map_err(|failure| failure.cause)
    }

    /// [`Self::home_town`]; a citizenship chosen by an actor's step also proves that actor's
    /// bound lease. P20 commits only after the first-entry step binds the lease and places it.
    pub async fn commit_home_town(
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

/// P20 (the same file, :8): a home town outside the free-account area.
pub fn premium_area_town(town: u32) -> Option<bool> {
    FREE_ACCOUNT_TOWNS
        .contains(&town)
        .then_some(false)
        .or_else(|| PREMIUM_ACCOUNT_TOWNS.contains(&town).then_some(true))
}

impl AdmissionOwners<'_, '_, '_> {
    /// Crystal 201189f8, `data/XML/specialtiles.xml`: one tile and an inclusive rectangle.
    /// Interpret them only in the saved row's admitted World.
    pub async fn saved_premium_tile(&self, decided: &last_position::AdmissionPosition) -> bool {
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

    /// P20 selects Thais for an ended entitlement on a special tile or with a Premium hometown.
    /// An unavailable read is an error: the entry is tried again instead of placed unchecked.
    pub async fn premium_ended_entry_temple(
        &self,
        account: [u8; 16],
        session: GameSessionId,
        on_premium_tile: bool,
    ) -> Result<Option<MovementLocalPosition>, String> {
        let Some(coordinator) = self.premium_coordinator else {
            return Ok(None);
        };
        let Some(temple) = self.bundle_map().and_then(|map| {
            let table = &map.overlay.base().subareas;
            table.town(FREE_ACCOUNT_DEFAULT_TOWN)?.temple
        }) else {
            return Ok(None);
        };
        if !on_premium_tile
            && self
                .read_home_town(session, self)
                .await?
                .and_then(premium_area_town)
                != Some(true)
        {
            return Ok(None);
        }
        // Settle delivery, then load the durable fence: this account's pulls start only after
        // admission, and an ended entitlement is a restrictive durable fact.
        let _ = coordinator.premium_gate(account).await;
        if let Err(error) = coordinator.consumer().load(self.root, account).await
            && super::command_write::database_unreadable(&error)
        {
            return Err(format!("{error:?}"));
        }
        if !coordinator.premium_entitlement_ended(account) {
            return Ok(None);
        }
        Ok(Some(MovementLocalPosition {
            x: i32::from(temple.x),
            y: i32::from(temple.y),
            floor: i16::from(-temple.floor),
        }))
    }
}

impl AdmissionOwners<'_, '_, '_> {
    /// The temple a waiting Store Temple Teleport enters at, with the unchanged home town.
    /// Only a login that would return to its saved cell uses one; a respawn or an arrival
    /// already decides the cell and leaves the purchase for the next login.
    pub async fn store_teleport_temple(
        &self,
        session: GameSessionId,
        decided: &last_position::AdmissionPosition,
    ) -> Result<Option<(u32, MovementLocalPosition)>, String> {
        if !matches!(decided, last_position::AdmissionPosition::Stored(row)
            if row.record.world_id == self.world_id)
            || self
                .bundle_map()
                .and_then(|map| map.overlay.base().subareas.default_town)
                .is_none()
        {
            return Ok(None);
        }
        let Some(town) = self.read_home_town(session, self).await? else {
            return Ok(None);
        };
        let temple = self.read_home_temple_in_world(session, self).await?;
        Ok(temple.map(|temple| (town, temple)))
    }

    pub async fn home_temple_in_world(
        &self,
        session: GameSessionId,
        world: &Self,
    ) -> Option<MovementLocalPosition> {
        self.read_home_temple_in_world(session, world)
            .await
            .ok()
            .flatten()
    }

    /// [`Self::home_temple_in_world`] that keeps an unavailable read apart from no temple.
    async fn read_home_temple_in_world(
        &self,
        session: GameSessionId,
        world: &Self,
    ) -> Result<Option<MovementLocalPosition>, String> {
        let Some(map) = world.bundle_map() else {
            return Ok(Some(world.runtime.lock().await.respawn_position()));
        };
        let table = &map.overlay.base().subareas;
        // Synthetic fixture Worlds without a hometown catalogue keep their fixture start.
        if table == &Default::default() {
            return Ok(Some(world.runtime.lock().await.respawn_position()));
        }
        let Some(town) = self.read_home_town(session, world).await? else {
            return Ok(None);
        };
        // TUTORIAL-1 retains its accepted islet exception. Read the durable step now;
        // the death transaction resets that same step when it records the islet cell.
        if self.tutorial_enabled().await {
            let unavailable = "tutorial_position_unavailable";
            let Some(fence) = self
                .current_quest_fence(session)
                .await
                .map_err(|_| unavailable)?
            else {
                return Ok(None);
            };
            if let Some(stored) = self
                .tutorial_progress(fence)
                .await
                .map_err(|_| unavailable)?
                && stored.progress.step != oteryn_gameplay_quests::tutorial::TutorialStep::Departed
            {
                let build = self
                    .root
                    .read_character_build_state(self.character, fence.character_id)
                    .await
                    .map_err(|_| unavailable)?;
                let Some(group) = self
                    .root
                    .read_familiar_group(self.character, self.holder, fence)
                    .await
                    .map_err(|_| unavailable)?
                else {
                    return Ok(None);
                };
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
                    return Ok(Some(MovementLocalPosition { x, y, floor }));
                }
            }
        }
        Ok(table
            .town(town)
            .and_then(|town| town.temple)
            .map(|temple| MovementLocalPosition {
                x: i32::from(temple.x),
                y: i32::from(temple.y),
                floor: i16::from(-temple.floor),
            }))
    }
}
