//! Core part of `gameplay_transport::character_home_town`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::BundleCollisionIndexExt;
use super::*;

/// A home town that was not committed. `busy` means the durability holder was not
/// available, so nothing was decided and the caller may run the same commit again.
pub struct HomeTownFailure {
    cause: String,
    pub busy: Option<super::HolderBusy>,
}

impl HomeTownFailure {
    pub fn durable(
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
        match self.movement_cells().index() {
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
