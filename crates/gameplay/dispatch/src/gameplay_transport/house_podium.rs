//! W18: house podium display query, set and viewer projection (capability 150).
use super::{ComposedFreshAdmission, capabilities::OfferedCapability, connection::AdmittedSession};
use crate::content::creature_reward::CreatureRewardTable;
use crate::content::native_gameplay::NativeCosmeticsView;
use crate::domain::appearance::{AppearanceContent, EarnedCosmetic, Sex, UnlockFact};
use crate::durability::house_podium::{
    HousePodiumDisplay, HousePodiumDisplayOptions, HousePodiumRefusal, HousePodiumSet,
};
use crate::durability::house_scope_handoff::HouseId;
use oteryn_gameplay_housing::house_podium::PodiumContent;
use oteryn_protocol_oteryn::house_podium as wire;
use std::sync::Arc;

pub(super) fn offered(base: &[OfferedCapability], available: bool) -> Vec<OfferedCapability> {
    let mut offers: Vec<_> = base
        .iter()
        .copied()
        .filter(|c| c.id != wire::CAPABILITY_HOUSE_PODIUM_V1)
        .collect();
    if available {
        let at = offers.partition_point(|c| c.id < wire::CAPABILITY_HOUSE_PODIUM_V1);
        offers.insert(
            at,
            OfferedCapability {
                id: wire::CAPABILITY_HOUSE_PODIUM_V1,
                requires: &[49],
            },
        );
    }
    offers
}

/// One decoded command of capability 150.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Preview(wire::preview::Request),
    Query([u8; 16]),
    Set(wire::SetRequest),
    /// Command 175 from a session that selected capability 489.
    FlaggedSet(wire::SetRequest, wire::DisplayFlags),
    FullSet(wire::SetRequest, wire::DisplayFlags, wire::RenownAppearance),
    Projection([u8; 16]),
}

impl Request {
    pub fn decode(command_type: u32, payload: &[u8]) -> Option<Self> {
        match command_type {
            wire::preview::COMMAND_PREVIEW => {
                wire::preview::Request::decode(payload).map(Self::Preview)
            }
            wire::COMMAND_QUERY => match wire::QueryItem::decode(payload)? {
                wire::QueryItem::Instance(item) => Some(Self::Query(item)),
                wire::QueryItem::Handle(_) => None,
            },
            wire::COMMAND_SET => wire::SetRequest::decode(payload).map(Self::Set),
            wire::COMMAND_PROJECTION => match wire::QueryItem::decode(payload)? {
                wire::QueryItem::Instance(item) => Some(Self::Projection(item)),
                wire::QueryItem::Handle(_) => None,
            },
            _ => None,
        }
    }

    /// [`Self::decode`] for a session that selected capability 489 when `flagged`: command
    /// 175 then requires the three visibility flags.
    pub fn decode_selected(command_type: u32, payload: &[u8], flagged: bool) -> Option<Self> {
        if command_type != wire::COMMAND_SET || !flagged {
            return Self::decode(command_type, payload);
        }
        match wire::SetRequest::decode_selected(true, payload)? {
            (set, Some(flags)) => Some(Self::FlaggedSet(set, flags)),
            (_, None) => None,
        }
    }
}

/// The live House route for a command 174 target.
#[derive(Debug, PartialEq, Eq)]
pub enum Approach {
    Ready,
    Walk(Vec<oteryn_protocol_oteryn::world_spatial::StepDirection>),
    NoPath,
    Unavailable,
}

macro_rules! authority_methods {
    () => {
        fn house_podium_available(&self) -> bool {
            false
        }
        fn house_podium_approach(
            &self,
            _: $crate::gameplay_transport::connection::AdmittedSession,
            _: [u8; 16],
        ) -> impl std::future::Future<Output = $crate::gameplay_transport::house_podium::Approach> {
            async { $crate::gameplay_transport::house_podium::Approach::Unavailable }
        }
        fn house_podium(
            &self,
            _: $crate::gameplay_transport::connection::AdmittedSession,
            _: $crate::gameplay_transport::house_podium::Request,
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { None }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        fn house_podium_available(&self) -> bool {
            true
        }
        async fn house_podium_approach(
            &self,
            admitted: connection::AdmittedSession,
            item: [u8; 16],
        ) -> house_podium::Approach {
            self.plan_house_podium_approach(admitted, item).await
        }
        async fn house_podium(
            &self,
            admitted: connection::AdmittedSession,
            request: house_podium::Request,
        ) -> Option<Vec<u8>> {
            house_podium::execute(self, admitted, request).await
        }
    };
}
pub(super) use composed_methods;

/// The active generation's cosmetics, bosses and Bestiary, checked by the store before a
/// write (Crystal `game.cpp:4692-4699`, `game.cpp:11149`).
struct PodiumContentView {
    cosmetics: NativeCosmeticsView,
    rewards: Arc<CreatureRewardTable>,
}

impl AppearanceContent<String> for PodiumContentView {
    fn palette_size(&self) -> u16 {
        self.cosmetics.palette_size()
    }
    fn earned_grant_keys(&self) -> Vec<String> {
        self.cosmetics.earned_grant_keys()
    }
    fn earned_unlock(
        &self,
        grant_key: &str,
        provenance: &str,
        target: EarnedCosmetic<'_>,
    ) -> UnlockFact {
        self.cosmetics.earned_unlock(grant_key, provenance, target)
    }
    fn earned_unlock_for_sex(
        &self,
        grant_key: &str,
        provenance: &str,
        target: EarnedCosmetic<'_>,
        sex: Sex,
    ) -> UnlockFact {
        self.cosmetics
            .earned_unlock_for_sex(grant_key, provenance, target, sex)
    }
    fn outfit_addon_count(&self, outfit: &String) -> Option<u8> {
        self.cosmetics.outfit_addon_count(outfit)
    }
    fn outfit_is_starter(&self, outfit: &String, sex: Sex) -> bool {
        self.cosmetics.outfit_is_starter(outfit, sex)
    }
    fn addon_is_starter(&self, outfit: &String, sex: Sex, addon: u8) -> bool {
        self.cosmetics.addon_is_starter(outfit, sex, addon)
    }
    fn mount_exists(&self, mount: &String) -> bool {
        self.cosmetics.mount_exists(mount)
    }
}

impl PodiumContent for PodiumContentView {
    fn has_outfit(&self, key: &str) -> bool {
        self.cosmetics.outfit_addon_count(&key.to_owned()).is_some()
    }
    fn has_mount(&self, key: &str) -> bool {
        self.cosmetics.mount_exists(&key.to_owned())
    }
    fn creature_kill_threshold(&self, key: &str, boss: bool) -> Option<u64> {
        if boss {
            let boss = self.rewards.boss(key)?;
            let [_, expertise, _] = crate::domain::bosstiary::kill_thresholds(&boss.category)?;
            Some(expertise)
        } else {
            super::charm_progression::bestiary_race_completion_threshold(key).map(u64::from)
        }
    }
}

fn refusal(refusal: HousePodiumRefusal) -> wire::SetRefusal {
    use wire::SetRefusal as R;
    match refusal {
        HousePodiumRefusal::StaleSession => R::StaleSession,
        HousePodiumRefusal::NoAccess => R::NoAccess,
        HousePodiumRefusal::NotHouseItem => R::NotHouseItem,
        HousePodiumRefusal::WrongItem => R::WrongItem,
        HousePodiumRefusal::WrongDisplay => R::WrongDisplay,
        HousePodiumRefusal::UnknownContent => R::UnknownContent,
        HousePodiumRefusal::NotOwned => R::NotOwned,
        HousePodiumRefusal::Changed => R::Changed,
        HousePodiumRefusal::InvalidInput => R::InvalidInput,
    }
}

/// Every reply comes from a committed durable read or write; nothing is shown before its
/// commit. A missing fence or an unavailable store ends the command without a reply.
pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    request: Request,
) -> Option<Vec<u8>> {
    if !admitted
        .continuity
        .selected_capabilities
        .contains(wire::CAPABILITY_HOUSE_PODIUM_V1)
    {
        return None;
    }
    let fence = admitted.item_fence?;
    let actor = admitted.runtime_actor?;
    if let Request::Preview(query) = &request {
        let runtime = owner.runtime.lock().await;
        if !super::battle_instinct_status::actor_is_current(&runtime, admitted) {
            return None;
        }
        drop(runtime);
        let gameplay = owner.active_generation?.native_gameplay()?;
        let artwork = match query.display_kind {
            1 => gameplay.cosmetics().and_then(|cosmetics| {
                Some(wire::preview::Artwork {
                    object: false,
                    direction: query.direction,
                    looks: [
                        cosmetics.look_type(&query.key, Sex::Male)?,
                        cosmetics.look_type(&query.key, Sex::Female)?,
                    ],
                })
            }),
            2 => gameplay
                .cosmetics()
                .and_then(|cosmetics| cosmetics.mount_metadata(&query.key))
                .map(|(look, _, _)| wire::preview::Artwork {
                    object: false,
                    direction: query.direction,
                    looks: [look; 2],
                }),
            3 => gameplay
                .policies()
                .policies()
                .iter()
                .find(|policy| policy.definition_key == query.key)
                .map(|policy| wire::preview::Artwork {
                    object: policy.object_look_type.is_some(),
                    direction: query.direction,
                    looks: [policy.object_look_type.unwrap_or(policy.outfit_look_type); 2],
                }),
            _ => None,
        };
        return wire::preview::Artwork::encode(artwork.filter(|value| !value.looks.contains(&0)));
    }
    let house = {
        let runtime = owner.runtime.lock().await;
        runtime
            .house_actor_state(actor, admitted.game_session_id)
            .ok()?
            .house
    };
    let house = HouseId::new(admitted.world_id, &house)?;
    let flagged = admitted
        .continuity
        .selected_capabilities
        .contains(wire::CAPABILITY_HOUSE_PODIUM_FLAGS_V1);
    let full = admitted.continuity.selected_capabilities
        .contains(wire::CAPABILITY_HOUSE_PODIUM_PROJECTION_V2);
    let (set, options) = match request {
        Request::Preview(_) => return None,
        Request::Set(set) => (set, HousePodiumDisplayOptions::default()),
        Request::FlaggedSet(set, flags) if flagged => (set, HousePodiumDisplayOptions {
            flags: Some(flags), renown: None,
        }),
        Request::FullSet(set, flags, renown) if full && flagged => (set, HousePodiumDisplayOptions {
            flags: Some(flags), renown: Some(renown),
        }),
        Request::FlaggedSet(..) | Request::FullSet(..) => return None,
        Request::Query(item) | Request::Projection(item) => {
            let encoding = if full { ProjectionEncoding::Full } else if flagged {
                ProjectionEncoding::Flagged
            } else { ProjectionEncoding::Legacy };
            return project(owner, fence, house, item, encoding).await;
        }
    };
    let gameplay = owner.active_generation?.native_gameplay()?;
    let content = PodiumContentView {
        cosmetics: gameplay.cosmetics()?.clone(),
        rewards: gameplay.reward_table().clone(),
    };
    let request = HousePodiumSet {
        item_instance_id: set.item,
        expected_revision: set.expected_revision,
        display_kind: set.display_kind,
        display_key: set.key,
        direction: set.direction,
    };
    let result = owner
        .root
        .set_house_podium_variant(owner.holder, fence, house, request, options, content)
        .await
        .ok()?;
    Some(
        match result {
            Ok(revision) => wire::SetResult::Accepted { revision },
            Err(error) => wire::SetResult::Refused(refusal(error)),
        }
        .encode(),
    )
}

enum ProjectionEncoding {
    Legacy,
    Flagged,
    Full,
}

pub(super) fn committed_projection(display: HousePodiumDisplay) -> wire::FullProjection {
    wire::FullProjection {
        display: wire::Projection {
            podium_kind: display.podium_kind,
            display_kind: display.display_kind,
            direction: display.direction,
            revision: display.revision,
            key: display.display_key,
        },
        flags: display.flags,
        renown: display.renown,
    }
}

/// The committed display of `item` (commands 174 and 176); with capability 489 selected a
/// shown display carries its visibility flags.
async fn project(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    house: HouseId,
    item: [u8; 16],
    encoding: ProjectionEncoding,
) -> Option<Vec<u8>> {
    let displays = owner
        .root
        .load_house_podiums(owner.holder, fence, house.clone())
        .await
        .ok()?
        .ok()?;
    let projection = displays
        .into_iter()
        .find(|display| display.item_instance_id == item)
        .map(committed_projection);
    match encoding {
        ProjectionEncoding::Full => match projection {
            Some(projection) => wire::FullProjectionState::Display(projection).encode(),
            None => {
                let podium_kind = owner
                    .root
                    .house_podium_kind(owner.holder, fence, house, item)
                    .await
                    .ok()??;
                wire::FullProjectionState::Empty { podium_kind }.encode()
            }
        },
        ProjectionEncoding::Flagged => wire::Projection::encode_flagged(
            projection.as_ref().map(|view| (&view.display, view.flags)),
        ),
        ProjectionEncoding::Legacy => wire::Projection::encode(
            projection.as_ref().map(|view| &view.display),
        ),
    }
}
