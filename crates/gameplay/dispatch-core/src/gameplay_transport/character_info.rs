//! Core part of `gameplay_transport::character_info`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::connection::AdmittedSession;
use crate::durability::character_title::CharacterInfoReadError;
use crate::durability::character_title::TitleSelection;
use crate::gameplay_transport::AdmissionOwners;
use oteryn_protocol_oteryn::character_info::CharacterInfoOperation;
use oteryn_protocol_oteryn::character_info::CharacterInfoRefusal;
use oteryn_protocol_oteryn::character_info::CharacterTitle;
use oteryn_protocol_oteryn::character_info::PageRequest;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CharacterInfoReply {
    Payload(Vec<u8>),
    Refused(CharacterInfoRefusal),
    TitleIneligible(CharacterTitle),
    Rejected,
    Terminal(oteryn_protocol_oteryn::FoundationProtocolError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodeError;

pub fn decode(payload: &[u8]) -> Result<CharacterInfoOperation, DecodeError> {
    let (&tag, rest) = payload.split_first().ok_or(DecodeError)?;
    let page = |bytes: &[u8]| {
        let [a, b, limit] = bytes else {
            return Err(DecodeError);
        };
        PageRequest::new(u16::from_le_bytes([*a, *b]), *limit).ok_or(DecodeError)
    };
    let title = |raw| CharacterTitle::from_id(raw).ok_or(DecodeError);
    match (tag, rest) {
        (5, []) => Ok(CharacterInfoOperation::QueryPremium),
        (0, bytes) => Ok(CharacterInfoOperation::QuerySelf(page(bytes)?)),
        (1, bytes) if bytes.len() == 19 => {
            let mut character = [0; 16];
            character.copy_from_slice(&bytes[..16]);
            Ok(CharacterInfoOperation::QueryVisible {
                character,
                page: page(&bytes[16..])?,
            })
        }
        (2, [value]) => Ok(CharacterInfoOperation::Unlock(title(*value)?)),
        (3, [0]) => Ok(CharacterInfoOperation::Select(None)),
        (3, [value]) => Ok(CharacterInfoOperation::Select(Some(title(*value)?))),
        (4, id) if id.len() == 16 => {
            let mut character = [0; 16];
            character.copy_from_slice(id);
            Ok(CharacterInfoOperation::LookVisible { character })
        }
        _ => Err(DecodeError),
    }
}

pub fn unix_now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|duration| i64::try_from(duration.as_millis()).ok())
        .unwrap_or(0)
}

pub fn badge_now_ms() -> Option<i64> {
    crate::world_clock::now_utc_ms().and_then(|ms| i64::try_from(ms).ok())
}

impl AdmissionOwners<'_, '_, '_> {
    /// The bounded login attempt leaves either failed grant pending for the actor cadence.
    pub async fn refresh_login_titles(
        &self,
        character: crate::domain::CharacterId,
        item_fence: Option<crate::durability::item_transfer::CurrentCharacterItemFence>,
    ) {
        // A cancelled SQL future can leave the server waiting on a lock while
        // the join needs the same holder to publish its reconnect proof.
        let refreshed =
            super::connection::join_optional_stage(self.root.with_periodic_lock_budget(async {
                match item_fence {
                    Some(fence) => self.refresh_titles_for_fence(fence).await,
                    None => false,
                }
            }))
            .await;
        if refreshed != Some(true) {
            self.states.title_refresh.mark([character]);
        }
    }

    async fn refresh_titles_for_fence(
        &self,
        item_fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    ) -> bool {
        let now = unix_now_ms();
        let titles = self
            .root
            .refresh_character_titles(
                self.character,
                self.holder,
                item_fence,
                now,
                self.appearance_context().map(|(_, content)| content),
                self.bundle_map().map(super::cyclopedia::discovery_roster),
            )
            .await;
        // PAR-P12b: badges share the title refresh triggers and use the World clock.
        let Some(badge_now) = badge_now_ms() else {
            return false;
        };
        let badges = self
            .root
            .refresh_account_badges(self.character, self.holder, item_fence, badge_now)
            .await;
        titles.is_ok() && badges.is_ok()
    }

    /// Retry failed login grants and refresh after a kill settlement or Task Board point change.
    pub async fn refresh_marked_titles(
        &self,
        actor: crate::foundation::ExactActorRef,
        session: crate::foundation::GameSessionId,
    ) {
        let character = {
            let runtime = self.runtime.lock().await;
            let Ok(lease) = runtime.bound_attacker_lease(actor, session) else {
                return;
            };
            let Ok(character) =
                crate::domain::CharacterId::from_bytes(*lease.character_id().as_bytes())
            else {
                return;
            };
            character
        };
        if !self.states.title_refresh.is_marked(character) || self.states.owes_level(session) {
            return;
        }
        self.states.title_refresh.unmark(character);
        if let Ok(Some(fence)) = self.current_quest_fence(session).await
            && fence.character_id == character
            && self.refresh_titles_for_fence(fence.item_fence()).await
        {
            return;
        }
        self.states.title_refresh.mark([character]);
    }

    pub async fn retry_house_login_awards(&self, admitted: AdmittedSession) {
        let (Some(fence), Some(actor)) = (admitted.item_fence, admitted.runtime_actor) else {
            return;
        };
        let session = admitted.game_session_id;
        let generation = admitted.continuity.connection_generation;
        let character = fence.character_id;
        if !self.states.title_refresh.is_marked(character)
            || fence.game_session_id != session
            || self.states.owes_level(session)
            || fence.connection_generation.get() != generation
            || !self
                .states
                .spell_states
                .lock()
                .await
                .current_cooldown_transport(actor, session, generation)
        {
            return;
        }
        self.states.title_refresh.unmark(character);
        if !self.refresh_titles_for_fence(fence).await {
            self.states.title_refresh.mark([character]);
        }
    }

    pub async fn character_info_command(
        &self,
        admitted: AdmittedSession,
        operation: CharacterInfoOperation,
    ) -> CharacterInfoReply {
        use oteryn_protocol_oteryn::character_info::CAPABILITY_CHARACTER_INFO_V1;
        if !admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_CHARACTER_INFO_V1)
        {
            return CharacterInfoReply::Rejected;
        }
        let Some(fence) = admitted.item_fence else {
            return CharacterInfoReply::Rejected;
        };
        if fence.game_session_id != admitted.game_session_id
            || fence.connection_generation.get() != admitted.continuity.connection_generation
        {
            return CharacterInfoReply::Rejected;
        }
        let character = fence.character_id;
        let now = unix_now_ms();
        match operation {
            CharacterInfoOperation::QueryPremium => {
                super::premium_overview::query(self, admitted).await
            }
            CharacterInfoOperation::Unlock(title) => {
                // Read native qualification and persist the title under one session fence.
                // A client can name a title, never supply its proof or expiry.
                match self
                    .root
                    .qualify_and_unlock_character_title(
                        self.character,
                        self.holder,
                        fence,
                        title,
                        now,
                        self.appearance_context().map(|(_, content)| content),
                        self.bundle_map().map(super::cyclopedia::discovery_roster),
                    )
                    .await
                {
                    Ok(_) => CharacterInfoReply::Payload(vec![2, title.id()]),
                    Err(_) => CharacterInfoReply::Rejected,
                }
            }
            CharacterInfoOperation::Select(title) => match self
                .root
                .select_character_title_outcome_at(
                    self.character,
                    self.holder,
                    fence,
                    title,
                    now,
                    self.bundle_map().map(super::cyclopedia::discovery_roster),
                )
                .await
            {
                Ok(TitleSelection::Selected(revision)) => {
                    let mut bytes = vec![3];
                    bytes.extend_from_slice(&revision.to_le_bytes());
                    CharacterInfoReply::Payload(bytes)
                }
                Ok(TitleSelection::Ineligible(title)) => CharacterInfoReply::TitleIneligible(title),
                Err(_) => CharacterInfoReply::Rejected,
            },
            CharacterInfoOperation::QuerySelf(page) => {
                self.character_info_read(fence, character, page, now).await
            }
            CharacterInfoOperation::QueryVisible {
                character: target,
                page,
            } => {
                let Ok(target) = crate::domain::CharacterId::from_bytes(target) else {
                    return CharacterInfoReply::Rejected;
                };
                self.character_info_read(fence, target, page, now).await
            }
            CharacterInfoOperation::LookVisible { character: target } => {
                let Ok(target) = crate::domain::CharacterId::from_bytes(target) else {
                    return CharacterInfoReply::Rejected;
                };
                self.character_info_read(
                    fence,
                    target,
                    PageRequest {
                        offset: 0,
                        limit: 1,
                    },
                    now,
                )
                .await
            }
        }
    }

    async fn character_info_read(
        &self,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        target: crate::domain::CharacterId,
        page: PageRequest,
        now: i64,
    ) -> CharacterInfoReply {
        // The self view runs the automatic unlock first, so it never shows a stale catalogue.
        if target == fence.character_id
            && self
                .root
                .refresh_character_titles(
                    self.character,
                    self.holder,
                    fence,
                    now,
                    self.appearance_context().map(|(_, content)| content),
                    self.bundle_map().map(super::cyclopedia::discovery_roster),
                )
                .await
                .is_err()
        {
            return CharacterInfoReply::Rejected;
        }
        let refuse = |error| match error {
            CharacterInfoReadError::AuthorizationDenied => {
                CharacterInfoReply::Refused(CharacterInfoRefusal::AuthorizationDenied)
            }
            CharacterInfoReadError::Authority(_) => CharacterInfoReply::Rejected,
        };
        let mut bytes = match self
            .root
            .read_character_info(self.character, fence.character_id, target, page, now)
            .await
        {
            Ok(bytes) => bytes,
            Err(error) => return refuse(error),
        };
        let mut titles = match self
            .root
            .read_and_requalify_character_titles(
                self.character,
                self.holder,
                fence,
                target,
                now,
                self.appearance_context().map(|(_, content)| content),
                self.bundle_map().map(super::cyclopedia::discovery_roster),
            )
            .await
        {
            Ok(titles) => titles,
            Err(error) => return refuse(error),
        };
        // Capability 97 peers can still have the catalogue that ends at Big Boss.
        // Project both fields to that catalogue without changing durable ownership.
        let v1_title = |title: &CharacterTitle| title.id() <= CharacterTitle::BigBoss.id();
        titles.earned.retain(|(title, _)| v1_title(title));
        bytes.push(u8::try_from(titles.earned.len()).unwrap_or(u8::MAX));
        bytes.extend(titles.earned.into_iter().map(|(title, _)| title.id()));
        bytes.push(
            titles
                .selected
                .filter(v1_title)
                .map_or(0, CharacterTitle::id),
        );
        CharacterInfoReply::Payload(bytes)
    }
}
