//! W18: house podium display query, set and viewer projection (capability 150).
use super::house_query::host::{AdmittedSession, ComposedFreshAdmission, OfferedCapability};
use crate::content::creature_reward::CreatureRewardTable;
use crate::content::native_gameplay::NativeCosmeticsView;
use crate::domain::appearance::{AppearanceContent, EarnedCosmetic, Sex, UnlockFact};
use crate::durability::command_replay::ReceiptKey;
use crate::durability::house_podium::{HousePodiumDisplayOptions, HousePodiumRefusal, HousePodiumSet};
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
            wire::COMMAND_QUERY => wire::decode_item(payload).map(Self::Query),
            wire::COMMAND_SET => wire::SetRequest::decode(payload).map(Self::Set),
            wire::COMMAND_PROJECTION => wire::decode_item(payload).map(Self::Projection),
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
            _: $crate::durability::command_replay::ReceiptKey<'_>,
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
            receipt: $crate::durability::command_replay::ReceiptKey<'_>,
        ) -> Option<Vec<u8>> {
            house_podium::execute(self, admitted, request, receipt).await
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
            super::house_query::host::bestiary_race_completion_threshold(key).map(u64::from)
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
    receipt: ReceiptKey<'_>,
) -> Option<Vec<u8>> {
    if !admitted
        .continuity
        .selected_capabilities
        .contains(wire::CAPABILITY_HOUSE_PODIUM_V1)
    {
        return None;
    }
    let Some(fence) = admitted.item_fence else {
        return (receipt.command_type == wire::COMMAND_SET)
            .then(|| wire::SetResult::Refused(wire::SetRefusal::StaleSession).encode());
    };
    if receipt.command_type == wire::COMMAND_SET {
        let ingress = &owner.states.command_ingress;
        ingress.remember_use_wire(receipt.command, receipt.payload)?;
        ingress.set_use_receipt(
            receipt.command,
            Some(super::house_query::host::UseReceipt::HousePodiumSet(fence)),
        );
        // Historical SET results take precedence over the live item/content
        // checks. The receipted writer still serializes its final check and insert.
        match owner
            .root
            .read_house_podium_set_receipt(owner.character, receipt, fence)
            .await
        {
            Ok(Some(revision)) => {
                super::house_query::host::record_committed();
                return Some(wire::SetResult::Accepted { revision }.encode());
            }
            Ok(None) => {}
            Err(error) => {
                super::house_query::host::flag_checkout(error);
                return None;
            }
        }
    }
    let actor = admitted.runtime_actor?;
    if let Request::Preview(query) = &request {
        let runtime = owner.runtime.lock().await;
        if fence.connection_generation.get() != admitted.continuity.connection_generation
            || fence.runtime_scope.world_id() != admitted.world_id
            || !(super::house_query::host::actor_is_current(&runtime, admitted)
                || super::house_transfer::current_house_actor(
                    &runtime, actor, admitted.game_session_id, fence,
                ))
        {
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
    let writing = owner
        .root
        .set_house_podium_command(owner.holder, fence, house, (request, options), content, Some(receipt));
    #[cfg(test)]
    let writing = async {
        if let Ok(reached) = PODIUM_SET_LOST_RESPONSE.try_with(Clone::clone) {
            let (result, stalled) = crate::durability::with_stalled_commit_response(writing).await;
            reached.store(stalled, std::sync::atomic::Ordering::Release);
            result
        } else {
            writing.await
        }
    };
    let result = match writing.await {
        Ok(result) => result,
        Err(error) => {
            if matches!(error, crate::durability::DurabilityError::CommitOutcomeUnknown) {
                super::house_query::host::record_unresolved();
            }
            super::house_query::host::flag_checkout(error);
            return None;
        }
    };
    Some(
        match result {
            Ok(revision) => {
                super::house_query::host::record_committed();
                wire::SetResult::Accepted { revision }
            }
            Err(error) => wire::SetResult::Refused(refusal(error)),
        }
        .encode(),
    )
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static PODIUM_SET_LOST_RESPONSE: Arc<std::sync::atomic::AtomicBool>;
}

enum ProjectionEncoding {
    Legacy,
    Flagged,
    Full,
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
        .load_house_podiums(owner.holder, fence, house)
        .await
        .ok()?
        .ok()?;
    let projection = displays
        .into_iter()
        .find(|display| display.item_instance_id == item)
        .map(|display| wire::FullProjection {
            display: wire::Projection {
                podium_kind: display.podium_kind,
                display_kind: display.display_kind,
                direction: display.direction,
                revision: display.revision,
                key: display.display_key,
            },
            flags: display.flags,
            renown: display.renown,
        });
    match encoding {
        ProjectionEncoding::Full => wire::FullProjection::encode(projection),
        ProjectionEncoding::Flagged => wire::Projection::encode_flagged(
            projection.as_ref().map(|view| (&view.display, view.flags)),
        ),
        ProjectionEncoding::Legacy => wire::Projection::encode(
            projection.as_ref().map(|view| &view.display),
        ),
    }
}
