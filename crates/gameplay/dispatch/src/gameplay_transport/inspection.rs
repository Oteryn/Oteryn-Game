//! INSPECT-1 read-only composition. Handles, current custody and the content pin are
//! revalidated after metadata I/O; instance identities never leave the server.
use super::item_look::{ItemObservationError, observe_item};
use super::item_ref_admission::{definition_ref, pinned_index};
use super::{
    ComposedFreshAdmission,
    connection::AdmittedSession,
    item_view::{ItemKey, SessionItemView},
};
use crate::content::{ReferenceItemField::Known, native_gameplay::ItemProfileRecord};
use crate::durability::{inspection::ItemMetadata, item_mint::TypedDefinitionRef};
use crate::durability::spell_owner_commit::{SpellLaneObservation, SpellLaneReadFence};
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use oteryn_gameplay_items::imbuement::imbuement_scroll;
use oteryn_protocol_oteryn::inspection::{InspectedItem, Reply, Request};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::{collections::HashMap, sync::Mutex};
#[path = "inspection/catalogue.rs"]
mod catalogue;
#[path = "inspection_imbuements.rs"]
mod imbuement_text;
#[cfg(test)]
#[path = "inspection_imbuements_loader.rs"]
mod imbuement_text_json;
#[path = "inspection/sources.rs"]
mod sources;

#[cfg(test)]
tokio::task_local! {
    pub(super) static TRADE_BEFORE_METADATA:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

macro_rules! authority_methods {
    () => {
        fn inspection_command(
            &self,
            _admitted: AdmittedSession,
            _id: u64,
            _request: oteryn_protocol_oteryn::inspection::Request,
            _views: Option<&$crate::gameplay_transport::item_view::SessionItemView>,
        ) -> impl std::future::Future<Output = oteryn_protocol_oteryn::inspection::Reply> {
            async { oteryn_protocol_oteryn::inspection::Reply::refused(2) }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn inspection_command(
            &self,
            admitted: AdmittedSession,
            id: u64,
            request: oteryn_protocol_oteryn::inspection::Request,
            views: Option<&$crate::gameplay_transport::item_view::SessionItemView>,
        ) -> oteryn_protocol_oteryn::inspection::Reply {
            inspection::inspect(self, admitted, id, request, views)
                .await
                .unwrap_or_else(|| oteryn_protocol_oteryn::inspection::Reply::refused(2))
        }
    };
}
pub(super) use composed_methods;

pub(super) async fn inspect(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    id: u64,
    request: Request,
    views: Option<&SessionItemView>,
) -> Option<Reply> {
    inspect_with_retry(
        request,
        || super::AdmissionRetryBudget::for_command(owner.root),
        async |retry| inspect_once(owner, admitted, id, request, views, retry).await,
    )
    .await
}

async fn inspect_with_retry<'r>(
    request: Request,
    budget: impl FnOnce() -> super::AdmissionRetryBudget<'r>,
    mut attempt: impl AsyncFnMut(&mut InspectionRetry) -> Option<Reply>,
) -> Option<Reply> {
    if matches!(
        request,
        Request::Item(_) | Request::Player(_) | Request::Trade { .. }
    ) {
        let budget = budget();
        super::within_operation(
            budget.deadline,
            Box::pin(retry_inspection(&budget, attempt)),
        )
        .await
        .inspect_err(|_| {
            super::operator_event("event=inspection_unavailable cause=deadline");
        })
        .ok()
        .flatten()
    } else {
        attempt(&mut InspectionRetry::None).await
    }
}

#[derive(Debug, PartialEq, Eq)]
enum InspectionRetry {
    None,
    Holder,
    Changed,
    LaneBusy,
}

async fn retry_inspection<T>(
    budget: &super::AdmissionRetryBudget<'_>,
    mut attempt: impl AsyncFnMut(&mut InspectionRetry) -> Option<T>,
) -> Option<T> {
    loop {
        let mut retry = InspectionRetry::None;
        let reply = attempt(&mut retry).await;
        let repeat = match retry {
            InspectionRetry::None => {
                if reply.is_none() {
                    super::operator_event("event=inspection_unavailable cause=not_observed");
                }
                return reply;
            }
            InspectionRetry::Holder => budget
                .retries_unavailable(super::connection::AdmissionRefusal::Unavailable)
                .await,
            InspectionRetry::Changed => budget.retries_changed_snapshot().await,
            InspectionRetry::LaneBusy => budget.retries_observation().await,
        };
        if !repeat {
            super::operator_event(&format!("event=inspection_unavailable cause={retry:?}"));
            return None;
        }
    }
}

fn item_observation<T>(
    result: Result<T, ItemObservationError>,
    retry: &mut InspectionRetry,
) -> Option<T> {
    if matches!(result, Err(ItemObservationError::HolderBusy)) {
        *retry = InspectionRetry::Holder;
    }
    result.ok()
}

fn trade_item_observation<T>(
    result: Result<T, super::player_trade::CheckError>,
    retry: &mut InspectionRetry,
) -> Option<T> {
    if matches!(result, Err(super::player_trade::CheckError::Unavailable)) {
        *retry = InspectionRetry::Holder;
    }
    result.ok()
}

async fn inspect_once(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    id: u64,
    request: Request,
    views: Option<&SessionItemView>,
    retry: &mut InspectionRetry,
) -> Option<Reply> {
    let actor = admitted.runtime_actor?;
    {
        let runtime = owner
            .root
            .without_holder_reservation(owner.runtime.lock())
            .await;
        runtime.owner_fence().ok()?;
        if runtime
            .player_control_facts(actor, admitted.game_session_id)
            .ok()?
            .control_loss
            .is_some()
        {
            return None;
        }
        pinned_index(&runtime, owner.active_generation)?;
    }
    match request {
        Request::CatalogueQuery(query) => catalogue::inspect(owner, admitted, query).await,
        Request::Item(handle) => {
            let read = InspectionRead::begin(&owner.spell_lane, retry)?;
            let views = views?;
            #[cfg(test)]
            pause_item_lookup(false).await;
            let (definition, count, _) = item_observation(
                observe_item(owner, actor, admitted.game_session_id, admitted.item_fence, views, handle)
                    .await,
                retry,
            )?;
            let key = views.resolve(handle)?;
            let metadata = metadata(owner, admitted, key, &definition, count, retry).await?;
            // Unmaterialized map entries have no durable instance attributes. Their
            // first MINT has tier zero and no applied imbuements; this is an actual
            // object inspection rather than a catalogue template. Corpse entities
            // retain their separate owner and are not assigned synthetic contents.
            let metadata = metadata.or_else(|| {
                matches!(key, ItemKey::MapBase { .. } | ItemKey::MapAdded(_)).then(|| {
                    ItemMetadata {
                        definition: definition.clone(),
                        quantity: count,
                        tier: 0,
                        imbuements: Vec::new(),
                        contents: vec![(definition.clone(), count)],
                        charges: None,
                        remaining_ms: None,
                    }
                })
            });

            #[cfg(test)]
            pause_item_lookup(true).await;
            let (after, after_count, _) = item_observation(
                observe_item(owner, actor, admitted.game_session_id, admitted.item_fence, views, handle)
                    .await,
                retry,
            )?;
            if after != definition || after_count != count {
                return None;
            }
            let item = project(owner, 0, &definition, count, metadata.as_ref()).await?;
            read.prove_session(owner, admitted, retry).await?;
            let (runtime, _observation) = read.lock_current(owner, retry).await?;
            if views.resolve(handle) != Some(key)
                || !current_inspector(owner, &runtime, admitted, actor)
            {
                return None;
            }
            Some(Reply {
                status: 1,
                requests: Vec::new(),
                catalogue: None,
                items: vec![item],
            })
        }
        Request::CataloguePage(query) => catalogue::query(owner, query).await,
        Request::CatalogueSources { definition, after } => {
            sources::query(owner, definition, after).await
        }
        Request::Catalogue(reference) => {
            let definition = {
                let runtime = owner
                    .root
                    .without_holder_reservation(owner.runtime.lock())
                    .await;
                super::item_look::typed_definition(
                    pinned_index(&runtime, owner.active_generation)?,
                    std::num::NonZeroU32::new(reference)?,
                )?
            };
            Some(Reply {
                status: 1,
                requests: Vec::new(),
                catalogue: None,
                items: vec![project(owner, 0, &definition, 1, None).await?],
            })
        }
        Request::Trade { counter, index } => {
            // The trade authority only admits Channel assignments.
            owner.spell_lane.runtime_scope().channel_id()?;
            let (instance, definition, count) = trade_item_observation(
                owner
                    .inspection_trade_item_once(admitted, id, counter, index)
                    .await,
                retry,
            )?;
            #[cfg(test)]
            if let Ok(barrier) = TRADE_BEFORE_METADATA.try_with(std::sync::Arc::clone) {
                barrier.0.notify_one();
                barrier.1.notified().await;
            }
            let metadata = metadata(
                owner,
                admitted,
                ItemKey::Instance(instance),
                &definition,
                count,
                retry,
            )
            .await??;
            let after = trade_item_observation(
                owner
                    .inspection_trade_item_once(admitted, id, counter, index)
                    .await,
                retry,
            )?;
            if after != (instance, definition.clone(), count) {
                return None;
            }
            Some(Reply {
                status: 1,
                requests: Vec::new(),
                catalogue: None,
                items: vec![project(owner, 0, &definition, count, Some(&metadata)).await?],
            })
        }
        Request::Permission { action, target } => permission(owner, admitted, action, target).await,
        Request::Player(target) => {
            let (target_actor, session) = player(owner, actor, target).await?;
            if target_actor != actor
                && !owner.states.inspection_permissions.allowed(
                    session,
                    admitted.game_session_id,
                    own_entity(owner, actor).await?,
                    target,
                )
            {
                return Some(Reply::refused(6));
            }
            let read = InspectionRead::begin(&owner.spell_lane, retry)?;
            let equipment = owner.worn_equipment(target_actor, session).await?;
            let character = crate::domain::CharacterId::from_bytes(equipment.character).ok()?;
            let backpack = item_observation(
                owner.root.read_character_backpack(owner.character, character).await
                    .map_err(ItemObservationError::corpse_read),
                retry,
            )?;
            let mut items = Vec::new();
            if let Some(backpack) = &backpack {
                let item = &backpack.backpack;
                let metadata = metadata(
                    owner,
                    admitted,
                    ItemKey::Instance(item.item_instance_id),
                    &item.definition,
                    item.quantity,
                    retry,
                )
                .await??;
                items.push(
                    project(owner, 10, &item.definition, item.quantity, Some(&metadata)).await?,
                );
            }
            for item in &equipment.items {
                let slot = oteryn_protocol_oteryn::item_view::wire_slot(item.slot)? as u8;
                let metadata = metadata(
                    owner,
                    admitted,
                    ItemKey::Instance(item.item_instance_id),
                    &item.definition,
                    item.quantity,
                    retry,
                )
                .await??;
                items.push(
                    project(
                        owner,
                        slot,
                        &item.definition,
                        item.quantity,
                        Some(&metadata),
                    )
                    .await?,
                );
            }
            items.sort_by_key(|item| item.slot);
            if item_observation(
                owner.root.read_character_backpack(owner.character, character).await
                    .map_err(ItemObservationError::corpse_read),
                retry,
            )?
                != backpack
                || owner.worn_equipment(target_actor, session).await? != equipment
            {
                return None;
            }
            read.prove_session(owner, admitted, retry).await?;
            let (mut runtime, _observation) = read.lock_current(owner, retry).await?;
            if !current_inspector(owner, &runtime, admitted, actor)
                || player_for(owner, &mut runtime, actor, target)? != (target_actor, session)
            {
                return None;
            }
            if target_actor != actor
                && !owner.states.inspection_permissions.allowed(
                    session,
                    admitted.game_session_id,
                    own_entity_for(&runtime, actor)?,
                    target,
                )
            {
                return Some(Reply::refused(6));
            }
            Some(Reply {
                status: 1,
                items,
                requests: Vec::new(),
                catalogue: None,
            })
        }
    }
}

struct InspectionRead(SpellLaneReadFence);

#[cfg(test)]
type InspectionPause = (
    std::sync::Arc<tokio::sync::Notify>,
    std::sync::Arc<tokio::sync::Notify>,
);

#[cfg(test)]
tokio::task_local! {
    pub(super) static PAUSE_ITEM_LOOKUP: std::cell::Cell<Option<(bool, InspectionPause)>>;
    pub(super) static PAUSE_PUBLICATION: std::cell::Cell<Option<InspectionPause>>;
}

#[cfg(test)]
async fn pause_item_lookup(verification: bool) {
    let pause = PAUSE_ITEM_LOOKUP.try_with(|slot| match slot.take() {
        Some((after, pause)) if after == verification => Some(pause),
        other => {
            slot.set(other);
            None
        }
    });
    if let Ok(Some((entered, resume))) = pause {
        entered.notify_one();
        resume.notified().await;
    }
}

impl InspectionRead {
    fn begin(lane: &crate::durability::spell_owner_commit::SpellLane, retry: &mut InspectionRetry) -> Option<Self> {
        let fence = lane.try_observe_read_fence();
        if fence.is_none() {
            *retry = InspectionRetry::LaneBusy;
        }
        fence.map(Self)
    }

    async fn prove_session(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        admitted: AdmittedSession,
        retry: &mut InspectionRetry,
    ) -> Option<()> {
        use crate::durability::{DurabilityError, SqlxFailureClass};

        let Some(fence) = admitted.item_fence else {
            return owner.spell_lane.channel_id().is_some().then_some(());
        };
        let store = super::FreshAdmissionStore::from_root(owner.root.clone());
        let (current, _) = match store.current_session_at(admitted.game_session_id).await {
            Ok(current) => current,
            Err(error) => {
                *retry = match error {
                    error if error.is_holder_unavailable() => InspectionRetry::Holder,
                    DurabilityError::Database(SqlxFailureClass::RetryableStatement) => InspectionRetry::Changed,
                    _ => InspectionRetry::None,
                };
                return None;
            }
        };
        (current.session_state() == super::GameSessionState::Active
            && current.current_connection_generation().get()
                == admitted.continuity.connection_generation
            && super::item_fence_of(current) == Some(fence))
        .then_some(())
    }

    async fn lock_current<'owner>(
        &self,
        owner: &'owner ComposedFreshAdmission<'_, '_, '_>,
        retry: &mut InspectionRetry,
    ) -> Option<(
        tokio::sync::MutexGuard<'owner, ChannelRuntimeV1>,
        Option<SpellLaneObservation>,
    )> {
        let guards = owner
            .root
            .without_holder_reservation(async {
                #[cfg(test)]
                if let Ok(Some((entered, resume))) =
                    PAUSE_PUBLICATION.try_with(std::cell::Cell::take)
                {
                    entered.notify_one();
                    resume.notified().await;
                }
                owner
                    .spell_lane
                    .try_observe_unchanged(&self.0)
                    .and_then(|observation| {
                        Some((owner.runtime.try_lock().ok()?, Some(observation)))
                    })
            })
            .await;
        if guards.is_none() {
            *retry = InspectionRetry::Changed;
        }
        guards
    }
}

fn current_inspector(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &ChannelRuntimeV1,
    admitted: AdmittedSession,
    actor: ExactActorRef,
) -> bool {
    runtime.owner_fence().is_ok()
        && pinned_index(runtime, owner.active_generation).is_some()
        && runtime
            .player_control_facts(actor, admitted.game_session_id)
            .is_ok_and(|facts| facts.control_loss.is_none())
        && admitted.item_fence.is_none_or(|fence| {
            let binding = runtime.binding();
            fence.game_session_id == admitted.game_session_id
                && fence.runtime_scope == binding.runtime_scope()
                && fence.scope_ownership_generation == binding.scope_generation()
                && runtime
                    .bound_attacker_lease(actor, admitted.game_session_id)
                    .is_ok_and(|lease| {
                        lease.character_id().as_bytes() == fence.character_id.as_bytes()
                            && lease.generation() == fence.character_lease_generation
                    })
        })
}

async fn player(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    target: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
) -> Option<(
    crate::foundation::ExactActorRef,
    crate::foundation::GameSessionId,
)> {
    let mut runtime = owner
        .root
        .without_holder_reservation(owner.runtime.lock())
        .await;
    player_for(owner, &mut runtime, actor, target)
}

fn player_for(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &mut ChannelRuntimeV1,
    actor: ExactActorRef,
    target: EntityRef,
) -> Option<(ExactActorRef, GameSessionId)> {
    match super::item_look::runtime_look_creature(
        runtime,
        owner.states.chat.npc_talk(),
        actor,
        target,
    )
    .ok()?
    {
        super::item_look::RuntimeLook::Player { actor, session, .. } => Some((actor, session)),
        _ => None,
    }
}
async fn metadata(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    key: ItemKey,
    definition: &TypedDefinitionRef,
    count: u32,
    retry: &mut InspectionRetry,
) -> Option<Option<ItemMetadata>> {
    let ItemKey::Instance(instance) = key else {
        return Some(None);
    };
    let metadata = item_observation(
        owner
            .root
            .read_inspection_metadata(owner.character, admitted.world_id, instance)
            .await
            .map_err(ItemObservationError::carried_read),
        retry,
    )??;
    if &metadata.definition != definition || metadata.quantity != count {
        return None;
    }
    Some(Some(metadata))
}
async fn project(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    slot: u8,
    definition: &TypedDefinitionRef,
    count: u32,
    metadata: Option<&ItemMetadata>,
) -> Option<InspectedItem> {
    let runtime = owner
        .root
        .without_holder_reservation(owner.runtime.lock())
        .await;
    runtime.owner_fence().ok()?;
    let reference = definition_ref(pinned_index(&runtime, owner.active_generation)?, definition)?;
    let policy = owner
        .active_generation?
        .native_gameplay()?
        .item_policy(&definition.production_key, &definition.revision_ref)?;
    if policy.source_digest() != runtime.content_pin().server_artifact_digest()
        || policy.record().production_definition.family != definition.family
    {
        return None;
    }
    let weight = if let Some(metadata) = metadata {
        let mut total = 0u64;
        for (definition, count) in &metadata.contents {
            let policy = owner
                .active_generation?
                .native_gameplay()?
                .item_policy(&definition.production_key, &definition.revision_ref)?;
            let Known(physical) = &policy.record().semantics.physical else {
                return None;
            };
            let Known(weight) = physical.weight else {
                return None;
            };
            total = total.checked_add(u64::from(weight).checked_mul(u64::from(*count))?)?;
        }
        Some(total)
    } else {
        None
    };
    details(
        policy.record(),
        slot,
        reference.get(),
        count,
        metadata,
        weight,
    )
}
fn details(
    record: &ItemProfileRecord,
    slot: u8,
    reference: u32,
    count: u32,
    metadata: Option<&ItemMetadata>,
    total_weight: Option<u64>,
) -> Option<InspectedItem> {
    let s = &record.semantics;
    let Known(presentation) = &s.presentation else {
        return None;
    };
    let Known(name) = &presentation.name else {
        return None;
    };
    let two_handed = matches!(&s.equipment,Known(equipment) if matches!(&equipment.patterns,Known(patterns) if !patterns.is_empty() && patterns.iter().all(|pattern| pattern.primary_slot==Known(crate::content::ReferenceEquipmentSlot::Weapon) && matches!(&pattern.additional_reserved_slots,Known(slots) if slots.contains(&crate::content::ReferenceEquipmentSlot::Shield)))));
    let mut attributes = Vec::new();
    let mut add = |label: &str, value: String| {
        if !value.is_empty() {
            attributes.push((label.to_owned(), value));
        }
    };
    if let Some(category) = catalogue::category(record) {
        add("category", category);
    }
    if let Known(value) = &presentation.description {
        add("Description", value.clone());
    }
    if let Known(value) = &s.container
        && let Known(capacity) = value.capacity
    {
        add("Capacity", capacity.to_string());
    }
    if let Known(weapon) = &s.weapon {
        let elemental = match &weapon.elemental {
            Known(elements) => elements
                .iter()
                .filter_map(|e| match e.points {
                    Known(points) if points.0 != 0 => Some(format!(
                        "{} {}",
                        points.0,
                        format!("{:?}", e.element).to_lowercase()
                    )),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join(" + "),
            _ => String::new(),
        };
        let attack = match weapon.attack {
            Known(v) => v.0,
            _ => 0,
        };
        let ranged = matches!(
            weapon.weapon_type,
            Known(
                crate::content::ReferenceWeaponType::Distance
                    | crate::content::ReferenceWeaponType::Ammunition
            )
        );
        if ranged {
            let mut parts = Vec::new();
            if attack != 0 {
                parts.push(format!("attack +{attack}"));
            }
            if let Known(hit) = weapon.hit_chance
                && hit.numerator != 0
            {
                parts.push(format!(
                    "chance to hit +{}%",
                    ratio(hit.numerator, hit.denominator)
                ));
            }
            if let Known(range) = weapon.range
                && range.0 != 0
            {
                parts.push(format!("{} fields", range.0));
            }
            add("Attack", parts.join(", "));
        } else if attack != 0 || !elemental.is_empty() {
            add(
                "Attack",
                if elemental.is_empty() {
                    attack.to_string()
                } else if attack == 0 {
                    elemental
                } else {
                    format!("{attack} physical + {elemental}")
                },
            );
        }
        if let Known(kind) = weapon.weapon_type {
            add(
                "Weapon Type",
                format!(
                    "{}{}",
                    match kind {
                        crate::content::ReferenceWeaponType::Ammunition => "ammunition",
                        crate::content::ReferenceWeaponType::Axe => "axe",
                        crate::content::ReferenceWeaponType::Club => "club",
                        crate::content::ReferenceWeaponType::Distance => "distance",
                        crate::content::ReferenceWeaponType::Fist => "fist",
                        crate::content::ReferenceWeaponType::Shield => "shield",
                        crate::content::ReferenceWeaponType::Spellbook => "shield",
                        crate::content::ReferenceWeaponType::Sword => "sword",
                        crate::content::ReferenceWeaponType::Wand => "wand",
                    },
                    if two_handed { ", two-handed" } else { "" }
                ),
            );
        }
        if let Known(defense) = weapon.defense {
            let extra = match weapon.extra_defense {
                Known(v) => v.0,
                _ => 0,
            };
            if defense.0 != 0 || extra != 0 {
                add(
                    "Defence",
                    if extra == 0 {
                        defense.0.to_string()
                    } else {
                        format!("{} {extra:+}", defense.0)
                    },
                );
            }
        }
        if let Known(hit) = weapon.hit_chance
            && hit.numerator != 0
        {
            add("HitChance", ratio(hit.numerator, hit.denominator));
        }
    }
    if let Known(protection) = &s.protection {
        if let Known(armor) = protection.armor
            && armor.0 != 0
        {
            add("Armor", armor.0.to_string());
        }
        if let Known(resistances) = &protection.resistances {
            let values: Vec<_> = resistances
                .iter()
                .filter_map(|r| {
                    if r.kind == crate::content::ReferenceResistanceKind::FireField {
                        return None;
                    }
                    let Known(p) = r.percent else {
                        return None;
                    };
                    (p.numerator != 0).then(|| {
                        format!(
                            "{} {}%",
                            format!("{:?}", r.kind).to_lowercase(),
                            signed_ratio(p.numerator, p.denominator)
                        )
                    })
                })
                .collect();
            if !values.is_empty() {
                add("Protection", values.join(", "));
            }
            for resistance in resistances {
                if resistance.kind == crate::content::ReferenceResistanceKind::FireField
                    && let Known(p) = resistance.percent
                    && p.numerator != 0
                {
                    add(
                        "Field Protection",
                        format!("fire {}%", signed_ratio(p.numerator, p.denominator)),
                    );
                }
            }
        }
    }
    if let Known(modifiers) = &s.skill_modifiers
        && let Known(modifiers) = &modifiers.modifiers
    {
        use crate::content::{
            ReferenceModifierParameter as Parameter, ReferenceSkillModifierKind as Kind,
        };
        let mut boosts = Vec::new();
        for modifier in modifiers {
            let Known(parameter) = &modifier.parameter else {
                continue;
            };
            if modifier.kind == Kind::Mantra {
                if let Parameter::SignedPoints(points) = parameter {
                    add("Mantra", points.0.to_string());
                }
                continue;
            }
            let value = match parameter {
                Parameter::SignedPoints(p) => format!("{:+}", p.0),
                Parameter::RationalPercent(p) => {
                    format!("{}%", signed_ratio(p.numerator, p.denominator))
                }
                Parameter::Cells(v) => v.0.to_string(),
                Parameter::Milliseconds(v) => v.0.to_string(),
                Parameter::Boolean(_) => String::new(),
                Parameter::Element(e) => format!("{e:?}"),
            };
            let label = match modifier.kind {
                Kind::MagicLevelPoints => "Magic Level",
                Kind::DeathMagicLevelPoints => "Death Magic Level",
                Kind::EarthMagicLevelPoints => "Earth Magic Level",
                Kind::EnergyMagicLevelPoints => "Energy Magic Level",
                Kind::FireMagicLevelPoints => "Fire Magic Level",
                Kind::HolyMagicLevelPoints => "Holy Magic Level",
                Kind::IceMagicLevelPoints => "Ice Magic Level",
                Kind::HealingMagicLevelPoints => "Healing Magic Level",
                Kind::Speed => "Speed",
                Kind::CleavePercent => "Cleave",
                Kind::ReflectDamage => "Damage Reflection",
                Kind::PerfectShotDamage | Kind::PerfectShotRange => continue,
                Kind::ElementalBond => "Elemental Bond",
                Kind::Invisibility if matches!(parameter, Parameter::Boolean(true)) => {
                    "Invisibility"
                }
                Kind::ManaShield if matches!(parameter, Parameter::Boolean(true)) => "Mana Shield",
                Kind::SuppressDrunk if matches!(parameter, Parameter::Boolean(true)) => {
                    "Hard Drinking"
                }
                Kind::SkillAxe
                | Kind::SkillClub
                | Kind::SkillDistance
                | Kind::SkillFist
                | Kind::SkillShield
                | Kind::SkillSword
                | Kind::CriticalHitChance
                | Kind::CriticalHitDamage
                | Kind::LifeLeechAmount
                | Kind::ManaLeechAmount => {
                    let name = match modifier.kind {
                        Kind::SkillAxe => "axe fighting",
                        Kind::SkillClub => "club fighting",
                        Kind::SkillDistance => "distance fighting",
                        Kind::SkillFist => "fist fighting",
                        Kind::SkillShield => "shielding",
                        Kind::SkillSword => "sword fighting",
                        Kind::CriticalHitChance => "critical hit chance",
                        Kind::CriticalHitDamage => "critical extra damage",
                        Kind::LifeLeechAmount => "life leech",
                        Kind::ManaLeechAmount => "mana leech",
                        _ => return None,
                    };
                    boosts.push(format!("{name} {value}"));
                    continue;
                }
                _ => continue,
            };
            if modifier.kind == Kind::MagicLevelPoints {
                boosts.push(format!("magic level {value}"));
            }
            if modifier.kind == Kind::Speed
                && let Parameter::SignedPoints(points) = parameter
            {
                boosts.push(format!("speed {:+}", points.0 >> 1));
            }
            if value.is_empty() {
                add("Effect", label.to_owned());
            } else {
                add(label, value);
            }
        }
        let parameter = |kind| {
            modifiers
                .iter()
                .find(|m| m.kind == kind)
                .and_then(|m| match &m.parameter {
                    Known(p) => Some(p),
                    _ => None,
                })
        };
        if let (Some(Parameter::SignedPoints(damage)), Some(Parameter::Cells(range))) = (
            parameter(Kind::PerfectShotDamage),
            parameter(Kind::PerfectShotRange),
        ) && range.0 != 0
        {
            add(
                "Perfect Shot",
                format!("{:+} at range {}", damage.0, range.0),
            );
        }
        let flat = match parameter(Kind::MagicShieldCapacityFlat) {
            Some(Parameter::SignedPoints(p)) => Some(p.0),
            _ => None,
        };
        let percent = match parameter(Kind::MagicShieldCapacityPercent) {
            Some(Parameter::RationalPercent(p)) => Some(*p),
            _ => None,
        };
        if flat.is_some_and(|p| p != 0) || percent.is_some_and(|p| p.numerator != 0) {
            add(
                "Magic Shield Capacity",
                format!(
                    "{:+} and {}%",
                    flat.unwrap_or(0),
                    percent.map_or_else(|| "0".into(), |p| ratio(p.numerator, p.denominator))
                ),
            );
        }
        let regenerates = |(gain, ticks)| matches!((parameter(gain),parameter(ticks)),(Some(Parameter::SignedPoints(gain)),Some(Parameter::Milliseconds(ticks))) if gain.0>0 && ticks.0>0);
        if regenerates((Kind::HealthGain, Kind::HealthTicks))
            || regenerates((Kind::ManaGain, Kind::ManaTicks))
        {
            add("Effect", "Faster Regeneration".into());
            boosts.push("faster regeneration".into());
        }
        if !boosts.is_empty() {
            add("Skill Boost", boosts.join(", "));
        }
    }
    if let Some(forge) = &record.authoring.forge {
        add("Classification", forge.classification.to_string());
        if let Some(metadata) = metadata {
            add("Tier", tier_description(record, metadata.tier));
        }
    }
    if let Known(imbuement) = &s.imbuement
        && let Known(slots) = imbuement.slot_count
    {
        if let Some(metadata) = metadata {
            for slot in 0..slots {
                let value = if let Some(i) = metadata
                    .imbuements
                    .iter()
                    .find(|i| i.slot == slot && i.remaining_ms != 0)
                {
                    let tier = match i.tier {
                        1 => "Basic",
                        2 => "Intricate",
                        3 => "Powerful",
                        _ => return None,
                    };
                    let minutes = i.remaining_ms / 60_000;
                    let (name, description) = imbuement_description(i.category + 1, i.tier)?;
                    format!(
                        "{tier} {name} ({description}), lasts {:02}:{:02}h while fighting.",
                        minutes / 60,
                        minutes % 60
                    )
                } else {
                    "empty".to_owned()
                };
                add(&format!("Imbuement Slot {}", slot + 1), value);
            }
        } else if slots != 0 {
            add("Imbuement Slots", slots.to_string());
        }
    }
    if let Some(scroll) = record
        .production_definition
        .production_key
        .strip_prefix("oteryn:item.tibia.i")
        .and_then(|id| id.parse().ok())
        .and_then(imbuement_scroll)
        && let Some((_, description)) = imbuement_description(scroll.family, scroll.tier)
    {
        add("Imbuement Effect", description.to_owned());
    }
    if let Known(physical) = &s.physical
        && let Known(weight) = physical.weight
    {
        let total = total_weight.unwrap_or(u64::from(weight).checked_mul(u64::from(count))?);
        add(
            if metadata.is_some() && matches!(s.container, Known(_)) {
                "Total Weight"
            } else {
                "Weight"
            },
            format!("{}.{:02} oz", total / 100, total % 100),
        );
    }
    if let Some(metadata) = metadata {
        let charges = metadata.charges.or(match &s.charges {
            Known(charges) => match charges.count {
                Known(count) => Some(count),
                _ => None,
            },
            _ => None,
        });
        if let Some(charges) = charges {
            add("Charges", format!("{charges}/{charges}"));
        }
        if let Some(remaining) = metadata.remaining_ms {
            add("Expires", format!("{} seconds", remaining / 1000));
        }
    } else {
        if let Known(charges) = &s.charges
            && let Known(count) = charges.count
            && count != 0
        {
            add("Charges", format!("{count}/{count}"));
        }
        if let Known(temporal) = &s.temporal
            && let Known(duration) = temporal.duration
        {
            add(
                "Total Expire Time",
                format!("{} seconds", duration.0 / 1000),
            );
        }
    }
    if let Known(trade) = &s.trade_restrictions {
        let tradeable = if metadata.is_some() {
            &trade.tradeable
        } else {
            &trade.marketable
        };
        if tradeable == &Known(true)
            && !metadata.is_some_and(|m| m.imbuements.iter().any(|i| i.remaining_ms != 0))
        {
            add(
                if metadata.is_some() {
                    "Tradeable"
                } else {
                    "Tradeable In Market"
                },
                "yes".into(),
            );
        }
    }
    if let Some(level) = record.authoring.required_magic_level
        && level != 0
    {
        add("Required Magic Level", level.to_string());
    }
    if let Known(equipment) = &s.equipment
        && let Known(patterns) = &equipment.patterns
        && let Some(first) = patterns.first()
    {
        if patterns.iter().all(|p| p.vocations == first.vocations)
            && let Known(vocations) = &first.vocations
            && !vocations.is_empty()
        {
            add(
                "Professions",
                vocations
                    .iter()
                    .map(|v| format!("{v:?}").to_lowercase())
                    .collect::<Vec<_>>()
                    .join(", "),
            );
        }
        if patterns
            .iter()
            .all(|p| p.primary_slot == first.primary_slot)
            && let Known(slot) = first.primary_slot
        {
            add(
                "Body Position",
                if two_handed {
                    "both hands"
                } else {
                    match slot {
                        crate::content::ReferenceEquipmentSlot::Head => "head",
                        crate::content::ReferenceEquipmentSlot::Torso => "body",
                        crate::content::ReferenceEquipmentSlot::Legs => "legs",
                        crate::content::ReferenceEquipmentSlot::Feet => "feet",
                        crate::content::ReferenceEquipmentSlot::Weapon => "weapon hand",
                        crate::content::ReferenceEquipmentSlot::Shield => "shield hand",
                        crate::content::ReferenceEquipmentSlot::Amulet => "neck",
                        crate::content::ReferenceEquipmentSlot::Ring => "finger",
                        crate::content::ReferenceEquipmentSlot::Container => "container",
                        crate::content::ReferenceEquipmentSlot::Extra => "extra slot",
                    }
                }
                .to_owned(),
            );
        }
        if patterns.iter().all(|p| p.level == first.level)
            && let Known(level) = first.level
            && level != 0
        {
            add("Required Level", level.to_string());
        }
    }
    if let Known(requirements) = &s.use_requirements {
        if record.authoring.required_magic_level.is_none()
            && let Known(level) = requirements.min_magic_level
            && level != 0
        {
            add("Required Magic Level", level.to_string());
        }
        let patterns = match &s.equipment {
            Known(e) => match &e.patterns {
                Known(p) => Some(p),
                _ => None,
            },
            _ => None,
        };
        let has_level = patterns.is_some_and(|p| {
            p.first().is_some_and(|first| {
                matches!(first.level, Known(_)) && p.iter().all(|p| p.level == first.level)
            })
        });
        if !has_level
            && let Known(level) = requirements.min_level
            && level != 0
        {
            add("Required Level", level.to_string());
        }
        let has_vocations = patterns.is_some_and(|p| {
            p.first().is_some_and(|first| {
                matches!(&first.vocations,Known(v) if !v.is_empty())
                    && p.iter().all(|p| p.vocations == first.vocations)
            })
        });
        if !has_vocations
            && let Known(vocations) = &requirements.vocations
            && !vocations.is_empty()
        {
            add(
                "Professions",
                vocations
                    .iter()
                    .map(|v| format!("{v:?}").to_lowercase())
                    .collect::<Vec<_>>()
                    .join(", "),
            );
        }
    }
    let augment_text: Vec<_> = record
        .authoring
        .augments
        .iter()
        .filter_map(|a| a.inspection.as_deref())
        .collect();
    if !augment_text.is_empty() {
        add("Augments", augment_text.join(", "));
    }
    Some(InspectedItem {
        slot,
        definition_ref: reference,
        count,
        tier: metadata.map_or(0, |m| m.tier),
        name: name.clone(),
        attributes,
    })
}
/// Canary 47dfd51 item.cpp/config.lua.dist defaults; owner decision 22:
/// not verified against Global. These are display values, never combat authority.
pub(super) fn tier_description(record: &ItemProfileRecord, tier: u8) -> String {
    use crate::content::{ReferenceEquipmentSlot as Slot, ReferenceItemField::Known};
    if tier == 0 {
        return "0".into();
    }
    let t = u64::from(tier);
    let effect = if matches!(&record.semantics.weapon,Known(w) if matches!(w.weapon_type,Known(_)))
    {
        Some((5 * t * t + 40 * t + 5, "Onslaught"))
    } else {
        let slot = match &record.semantics.equipment {
            Known(e) => match &e.patterns {
                Known(p) => p.first().and_then(|p| match p.primary_slot {
                    Known(s) => Some(s),
                    _ => None,
                }),
                _ => None,
            },
            _ => None,
        };
        match slot {
            Some(Slot::Head) => Some((
                oteryn_gameplay_combat_rules::resolution::equipped_offence::helmet_momentum_bps(tier),
                "Momentum",
            )),
            Some(Slot::Torso) => Some((
                (307576 * t * t + 4406970 * t + 260000 + 50000) / 100000,
                "Ruse",
            )),
            Some(Slot::Legs) => Some(((127 * t * t + 1070 * t + 73 + 50) / 100, "Transcendence")),
            Some(Slot::Feet) => Some((40 * t * t + 170 * t + 40, "Amplification")),
            _ => None,
        }
    };
    match effect {
        Some((chance, name)) => format!("{tier} ({}.{:02}% {name})", chance / 100, chance % 100),
        None => tier.to_string(),
    }
}

#[cfg(test)]
#[test]
fn the_embedded_descriptions_equal_the_generated_table() {
    assert_eq!(
        imbuement_text_json::DESCRIPTIONS,
        imbuement_text::DESCRIPTIONS
    );
}

fn imbuement_description(family: u8, tier: u8) -> Option<(&'static str, &'static str)> {
    let index = imbuement_text::DESCRIPTIONS
        .binary_search_by_key(&(family, tier), |&(family, tier, _, _)| (family, tier))
        .ok()?;
    let (_, _, name, description) = imbuement_text::DESCRIPTIONS[index];
    Some((name, description))
}

fn ratio(n: i64, d: u64) -> String {
    if d == 1 {
        n.to_string()
    } else {
        format!("{n}/{d}")
    }
}
fn signed_ratio(n: i64, d: u64) -> String {
    if n >= 0 {
        format!("+{}", ratio(n, d))
    } else {
        ratio(n, d)
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    use crate::content::native_gameplay::test_support::activated_with_loot_tables;
    use crate::content::{ReferenceItemField, ReferenceItemImbuement};
    use crate::durability::imbuement::StoredImbuement;

    fn inspection_profile_attributes<const N: usize>(
        source_ids: [u32; N],
        label: &str,
    ) -> Result<Vec<Option<String>>, Box<dyn std::error::Error>> {
        use crate::content::native_gameplay::ItemProfilesDocument;
        let profiles: ItemProfilesDocument = serde_json::from_slice(include_bytes!(
            "../../../../../content/items/definitions/spell-native-profiles.json"
        ))?;
        source_ids
            .into_iter()
            .map(|id| {
                let key = format!("oteryn:item.tibia.i{id}");
                let record = profiles
                    .records
                    .iter()
                    .find(|row| row.production_definition.production_key == key)
                    .ok_or_else(|| format!("missing profile {key}"))?;
                let item = details(record, 0, 1, 1, None, None)
                    .ok_or_else(|| format!("missing details for {key}"))?;
                Ok(item
                    .attributes
                    .into_iter()
                    .find(|(attribute, _)| attribute == label)
                    .map(|(_, value)| value))
            })
            .collect()
    }

    #[test]
    fn inspection_projects_elemental_bond_from_current_profiles()
    -> Result<(), Box<dyn std::error::Error>> {
        let world = crate::content::native_gameplay_test_world_id()?;
        let (controller, _) = activated_with_loot_tables(world, None);
        let native = controller
            .active()
            .and_then(|active| active.native_gameplay())
            .ok_or("active native gameplay")?;
        for (id, element) in [(3289, "Earth"), (50166, "Energy")] {
            let key = format!("oteryn:item.tibia.i{id}");
            let item = native.item_policy(&key, "definition-r1").ok_or("active item")?;
            let response = details(item.record(), 0, 1, 1, None, None).ok_or("item details")?;
            assert!(response.attributes.iter().any(|(label, value)| {
                label == "Elemental Bond" && value == element
            }), "{key} inspection attributes: {:?}", response.attributes);
        }
        Ok(())
    }

    #[test]
    fn inspection_projects_source_weights_for_reviewed_items_and_retains_real_zero()
    -> Result<(), Box<dyn std::error::Error>> {
        let source_ids = [
            43501, 43502, 43503, 43504, 43899, 43900, 43946, 43947, 44048, 44727, 44728, 23398,
        ];
        let expected = [
            "1.50 oz", "1.50 oz", "1.50 oz", "1.50 oz", "4.50 oz", "4.50 oz", "1.20 oz", "1.20 oz",
            "1.20 oz", "2.50 oz", "1.00 oz", "0.00 oz",
        ];
        assert_eq!(
            inspection_profile_attributes(source_ids, "Weight")?,
            expected.map(|value| Some(value.to_owned())),
            "in source ID order {source_ids:?}"
        );
        Ok(())
    }

    #[test]
    fn inspection_shows_filled_scroll_effects_for_all_three_tiers()
    -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(
            inspection_profile_attributes([53_754, 51_727, 51_447], "Imbuement Effect")?,
            vec![
                Some("Reduces energy damage by 3%.".into()),
                Some("Reduces energy damage by 8%.".into()),
                Some("Reduces energy damage by 15%.".into()),
            ]
        );
        assert_eq!(
            inspection_profile_attributes([53_769, 51_742, 51_462], "Imbuement Effect")?,
            [
                "+5% critical extra damage, +5% critical hit chance",
                "+15% critical extra damage, +5% critical hit chance",
                "+40% critical extra damage, +5% critical hit chance",
            ].map(|value| Some(value.to_owned()))
        );
        assert_eq!(
            inspection_profile_attributes([53_759, 51_732, 51_452], "Imbuement Effect")?,
            ["+3% capacity", "+8% capacity", "+15% capacity"].map(|value| Some(value.to_owned()))
        );
        Ok(())
    }

    #[test]
    fn inspection_projects_mantra_for_reviewed_equipment() -> Result<(), Box<dyn std::error::Error>> {
        let source_ids = [50146, 50188, 50254, 50269];
        assert_eq!(
            inspection_profile_attributes(source_ids, "Mantra")?,
            ["10", "12", "19", "3"].map(|value| Some(value.to_owned())),
            "in source ID order {source_ids:?}"
        );
        Ok(())
    }

    #[test]
    fn inspection_current_profiles_project_literal_mantra_and_preserve_other_details()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::content::native_gameplay::ItemProfilesDocument;
        let profiles: ItemProfilesDocument = serde_json::from_slice(include_bytes!(
            "../../../../../content/items/definitions/spell-native-profiles.json"
        ))?;
        for (key, expected) in [
            ("oteryn:item.tibia.i50195", "2"),
            ("oteryn:item.tibia.i50263", "13"),
            ("oteryn:item.tibia.i50268", "15"),
            ("oteryn:item.tibia.i50274", "4"),
        ] {
            let record = profiles
                .records
                .iter()
                .find(|r| r.production_definition.production_key == key)
                .ok_or("current Mantra profile")?;
            assert!(record.admission.materializable);
            let original = record.clone();
            let template = details(record, 0, 1, 1, None, None).ok_or("type details")?;
            let mantra = |item: &InspectedItem| {
                item.attributes
                    .iter()
                    .filter(|(k, _)| k == "Mantra")
                    .map(|(_, v)| v.clone())
                    .collect::<Vec<_>>()
            };
            assert_eq!(mantra(&template), vec![expected.to_owned()], "{key}");
            let metadata = ItemMetadata {
                definition: TypedDefinitionRef {
                    family: record.production_definition.family.clone(),
                    production_key: key.into(),
                    revision_ref: record.production_definition.revision_ref.clone(),
                },
                quantity: 1,
                tier: 3,
                imbuements: Vec::new(),
                contents: Vec::new(),
                charges: None,
                remaining_ms: None,
            };
            let instance =
                details(record, 0, 1, 1, Some(&metadata), None).ok_or("instance details")?;
            assert_eq!(mantra(&instance), vec![expected.to_owned()]);
            assert_eq!(instance.tier, 3);
            let reply = Reply {
                status: 1,
                items: vec![template.clone(), instance],
                requests: Vec::new(),
                catalogue: None,
            };
            let bytes = oteryn_protocol_oteryn::inspection::encode_reply(&reply)
                .map_err(|e| format!("{e:?}"))?;
            assert_eq!(
                oteryn_protocol_oteryn::inspection::decode_reply(&bytes)
                    .map_err(|e| format!("{e:?}"))?,
                reply
            );
            let mut without = record.clone();
            if let Known(group) = &mut without.semantics.skill_modifiers
                && let Known(modifiers) = &mut group.modifiers
            {
                modifiers.retain(|m| m.kind != crate::content::ReferenceSkillModifierKind::Mantra);
            }
            let baseline = details(&without, 0, 1, 1, None, None).ok_or("other details")?;
            let retained = template
                .attributes
                .iter()
                .filter(|(k, _)| k != "Mantra")
                .cloned()
                .collect::<Vec<_>>();
            assert_eq!(retained, baseline.attributes, "unrelated fields for {key}");
            assert_eq!(*record, original, "projection must not mutate source");
        }
        Ok(())
    }

    #[test]
    fn inspection_mantra_keeps_zero_and_signed_points_distinct_from_unknown()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::content::{
            ReferenceItemField as F, ReferenceModifierParameter as P, ReferenceSignedPoints,
            ReferenceSkillModifierKind as K,
        };
        let profiles: crate::content::native_gameplay::ItemProfilesDocument =
            serde_json::from_slice(include_bytes!(
                "../../../../../content/items/definitions/spell-native-profiles.json"
            ))?;
        let source = profiles
            .records
            .iter()
            .find(|r| r.production_definition.production_key == "oteryn:item.tibia.i50195")
            .ok_or("current profile")?;
        for (parameter, expected) in [
            (
                Known(P::SignedPoints(ReferenceSignedPoints(16))),
                Some("16"),
            ),
            (Known(P::SignedPoints(ReferenceSignedPoints(0))), Some("0")),
            (
                Known(P::SignedPoints(ReferenceSignedPoints(-2))),
                Some("-2"),
            ),
            (F::Unknown, None),
            (F::NotApplicable, None),
            (Known(P::Boolean(true)), None),
        ] {
            let mut record = source.clone();
            let Known(group) = &mut record.semantics.skill_modifiers else {
                return Err("known group".into());
            };
            let Known(modifiers) = &mut group.modifiers else {
                return Err("known modifiers".into());
            };
            modifiers
                .iter_mut()
                .find(|m| m.kind == K::Mantra)
                .ok_or("Mantra")?
                .parameter = parameter;
            let item = details(&record, 0, 1, 1, None, None).ok_or("details")?;
            assert_eq!(
                item.attributes
                    .iter()
                    .find(|(k, _)| k == "Mantra")
                    .map(|(_, v)| v.as_str()),
                expected
            );
        }
        for absent in [F::Unknown, F::NotApplicable] {
            let mut record = source.clone();
            record.semantics.skill_modifiers = absent;
            let item = details(&record, 0, 1, 1, None, None).ok_or("details")?;
            assert!(!item.attributes.iter().any(|(k, _)| k == "Mantra"));
        }
        Ok(())
    }

    #[test]
    fn inspection_permissions_bind_both_actor_generations_and_forget() -> Result<(), &'static str> {
        let permissions = Permissions::default();
        let id = |tag| {
            let mut b = [tag; 16];
            b[6] = 0x70;
            b[8] = 0x80;
            GameSessionId::decode(&b).map_err(|_| "session")
        };
        let owner = id(1)?;
        let observer = id(2)?;
        let target = EntityRef {
            identity: [1; 16],
            generation: 1,
        };
        let entity = EntityRef {
            identity: [2; 16],
            generation: 1,
        };
        permissions
            .with(owner, target, |p| {
                p.grants.insert(observer, entity);
                Some(())
            })
            .ok_or("grant")?;
        assert!(permissions.allowed(owner, observer, entity, target));
        assert!(!permissions.allowed(
            owner,
            observer,
            EntityRef {
                generation: 2,
                ..entity
            },
            target
        ));
        assert!(!permissions.allowed(
            owner,
            observer,
            entity,
            EntityRef {
                generation: 2,
                ..target
            }
        ));
        permissions.forget(observer);
        assert!(!permissions.allowed(owner, observer, entity, target));
        permissions
            .with(owner, target, |p| {
                p.all = true;
                Some(())
            })
            .ok_or("all")?;
        assert!(permissions.allowed(owner, observer, entity, target));
        permissions.forget(owner);
        assert!(!permissions.allowed(owner, observer, entity, target));
        Ok(())
    }
    #[test]
    fn inspection_instance_details_include_weight_tier_and_live_imbuement()
    -> Result<(), Box<dyn std::error::Error>> {
        let world = crate::foundation::WorldId::decode(&[
            1, 1, 1, 1, 1, 1, 0x70, 1, 0x80, 1, 1, 1, 1, 1, 1, 1,
        ])
        .map_err(|e| format!("{e:?}"))?;
        let (controller, _) = activated_with_loot_tables(world, None);
        let active = controller.active().ok_or("active")?;
        let mut record = active
            .native_gameplay()
            .ok_or("native")?
            .item_policy("oteryn:item.tibia.i2854", "definition-r1")
            .ok_or("backpack")?
            .record()
            .clone();
        record.authoring.forge = Some(crate::content::ProjectV2ItemForgeProfile {
            classification: 4,
            max_tier: 10,
        });
        record.semantics.imbuement = Known(ReferenceItemImbuement {
            slot_count: Known(2),
            allowed_family_tiers: ReferenceItemField::Unknown,
            excluded_families: ReferenceItemField::Unknown,
        });
        record
            .authoring
            .augments
            .push(crate::content::ProjectV2AugmentBinding {
                key: "oteryn:augment.inspection.fixture".into(),
                inspection: Some("Auto Attack -> +5% Base Damage".into()),
                target: crate::content::ProjectV2AugmentTarget::AutoAttack,
                effect: None,
                rank_values: Vec::new(),
                fields: Vec::new(),
            });
        use crate::content::{
            ReferenceCells, ReferenceItemSkillModifiers, ReferenceModifierBinding,
            ReferenceModifierParameter as Parameter, ReferenceRationalPercent,
            ReferenceSignedPoints, ReferenceSkillModifierKind as Kind,
        };
        let binding = |kind, parameter| ReferenceModifierBinding {
            kind,
            target_domain: ReferenceItemField::Unknown,
            evaluation_phase: ReferenceItemField::Unknown,
            priority: ReferenceItemField::Unknown,
            parameter: Known(parameter),
        };
        record.semantics.skill_modifiers = Known(ReferenceItemSkillModifiers {
            modifiers: Known(vec![
                binding(
                    Kind::PerfectShotDamage,
                    Parameter::SignedPoints(ReferenceSignedPoints(5)),
                ),
                binding(Kind::PerfectShotRange, Parameter::Cells(ReferenceCells(2))),
                binding(
                    Kind::MagicShieldCapacityFlat,
                    Parameter::SignedPoints(ReferenceSignedPoints(10)),
                ),
                binding(
                    Kind::MagicShieldCapacityPercent,
                    Parameter::RationalPercent(ReferenceRationalPercent {
                        numerator: 20,
                        denominator: 1,
                    }),
                ),
                binding(
                    Kind::Speed,
                    Parameter::SignedPoints(ReferenceSignedPoints(4)),
                ),
            ]),
        });
        let metadata = ItemMetadata {
            definition: TypedDefinitionRef {
                family: "Item".into(),
                production_key: record.production_definition.production_key.clone(),
                revision_ref: "definition-r1".into(),
            },
            quantity: 1,
            tier: 3,
            imbuements: vec![StoredImbuement {
                slot: 0,
                category: 0,
                tier: 3,
                remaining_ms: 72_000_000,
            }],
            contents: vec![],
            charges: Some(7),
            remaining_ms: Some(5000),
        };
        let item = details(&record, 0, 1, 1, Some(&metadata), Some(12345)).ok_or("details")?;
        let field = |name| {
            item.attributes
                .iter()
                .find(|(label, _)| label == name)
                .map(|(_, v)| v.as_str())
        };
        assert_eq!(field("Total Weight"), Some("123.45 oz"));
        assert_eq!(field("Tier"), Some("3"));
        assert_eq!(field("Classification"), Some("4"));
        assert_eq!(field("Augments"), Some("Auto Attack -> +5% Base Damage"));
        assert_eq!(field("Charges"), Some("7/7"));
        assert_eq!(field("Expires"), Some("5 seconds"));
        assert_eq!(field("Perfect Shot"), Some("+5 at range 2"));
        assert_eq!(field("Magic Shield Capacity"), Some("+10 and 20%"));
        assert_eq!(field("Speed"), Some("+4"));
        assert_eq!(field("Skill Boost"), Some("speed +2"));
        assert!(
            field("Imbuement Slot 1")
                .is_some_and(|text| text.contains("Powerful Strike") && text.contains("20:00h"))
        );
        assert_eq!(field("Imbuement Slot 2"), Some("empty"));
        let sword = active
            .native_gameplay()
            .ok_or("native")?
            .item_policy("oteryn:item.tibia.i3264", "definition-r1")
            .ok_or("sword")?;
        assert_eq!(tier_description(sword.record(), 1), "1 (0.50% Onslaught)");
        assert_eq!(tier_description(sword.record(), 0), "0");
        let mut two_handed = sword.record().clone();
        if let Known(equipment) = &mut two_handed.semantics.equipment
            && let Known(patterns) = &mut equipment.patterns
        {
            for pattern in patterns {
                pattern.primary_slot = Known(crate::content::ReferenceEquipmentSlot::Weapon);
                pattern.additional_reserved_slots =
                    Known(vec![crate::content::ReferenceEquipmentSlot::Shield]);
            }
        }
        let described = details(&two_handed, 0, 1, 1, None, None).ok_or("two handed")?;
        assert!(
            described
                .attributes
                .contains(&("Body Position".into(), "both hands".into()))
        );
        assert!(
            described
                .attributes
                .contains(&("Weapon Type".into(), "sword, two-handed".into()))
        );

        let catalogue = details(&record, 0, 1, 1, None, None).ok_or("catalogue")?;
        assert!(
            catalogue
                .attributes
                .contains(&("Imbuement Slots".into(), "2".into()))
        );
        assert!(
            !catalogue
                .attributes
                .iter()
                .any(|(label, _)| label == "Tier" || label.starts_with("Imbuement Slot "))
        );
        Ok(())
    }
    #[test]
    fn inspection_retains_real_known_zero_weight_and_omits_unknown_weight()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::content::{ReferenceItemField as F, native_gameplay::ItemProfilesDocument};
        let profiles: ItemProfilesDocument = serde_json::from_slice(include_bytes!(
            "../../../../../content/items/definitions/spell-native-profiles.json"
        ))?;
        let source = profiles
            .records
            .iter()
            .find(|record| record.production_definition.production_key == "oteryn:item.tibia.i23398")
            .ok_or("selected decoration kit profile")?;
        assert!(source.admission.materializable);
        let Known(physical) = &source.semantics.physical else {
            return Err("known physical group".into());
        };
        assert_eq!(physical.weight, Known(0));
        let zero = details(source, 0, 1, 1, None, None).ok_or("zero-weight catalogue details")?;
        assert!(zero.attributes.contains(&("Weight".into(), "0.00 oz".into())));
        assert!(!zero.attributes.iter().any(|(label, _)| label == "Total Weight"));
        let reply = Reply {
            status: 1,
            items: vec![zero],
            requests: Vec::new(),
            catalogue: None,
        };
        let encoded = oteryn_protocol_oteryn::inspection::encode_reply(&reply)
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(
            oteryn_protocol_oteryn::inspection::decode_reply(&encoded)
                .map_err(|error| format!("{error:?}"))?,
            reply
        );
        for state in [F::Unknown, F::NotApplicable, F::Conflict] {
            let mut record = source.clone();
            let Known(physical) = &mut record.semantics.physical else {
                return Err("known physical group".into());
            };
            physical.weight = state;
            let item = details(&record, 0, 1, 1, None, None).ok_or("unqualified weight details")?;
            assert!(!item
                .attributes
                .iter()
                .any(|(label, _)| label == "Weight" || label == "Total Weight"));
        }
        assert_eq!(physical.weight, Known(0), "projection must retain the source state");
        Ok(())
    }

    #[test]
    fn inspection_weight_labels_preserve_zero_totals_contents_and_positive_counts()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::content::native_gameplay::ItemProfilesDocument;
        let profiles: ItemProfilesDocument = serde_json::from_slice(include_bytes!(
            "../../../../../content/items/definitions/spell-native-profiles.json"
        ))?;
        let find = |key| {
            profiles
                .records
                .iter()
                .find(|record| record.production_definition.production_key == key)
                .ok_or("selected profile")
        };
        let container = find("oteryn:item.tibia.i2429")?;
        let sword = find("oteryn:item.tibia.i3264")?;
        let Known(physical) = &container.semantics.physical else {
            return Err("known container physical group".into());
        };
        assert_eq!(physical.weight, Known(0));
        assert!(matches!(container.semantics.container, Known(_)));
        let Known(physical) = &sword.semantics.physical else {
            return Err("known sword physical group".into());
        };
        assert_eq!(physical.weight, Known(3500));
        let positive = details(sword, 0, 1, 3, None, None).ok_or("positive stacked weight")?;
        assert!(positive.attributes.contains(&("Weight".into(), "105.00 oz".into())));
        let template = details(container, 0, 1, 1, None, None).ok_or("zero container template")?;
        assert!(template.attributes.contains(&("Weight".into(), "0.00 oz".into())));
        let definition = |record: &ItemProfileRecord| TypedDefinitionRef {
            family: record.production_definition.family.clone(),
            production_key: record.production_definition.production_key.clone(),
            revision_ref: record.production_definition.revision_ref.clone(),
        };
        let mut metadata = ItemMetadata {
            definition: definition(container),
            quantity: 1,
            tier: 0,
            imbuements: Vec::new(),
            contents: vec![(definition(container), 1)],
            charges: None,
            remaining_ms: None,
        };
        let empty = details(container, 0, 1, 1, Some(&metadata), Some(0))
            .ok_or("known zero aggregate")?;
        assert!(empty.attributes.contains(&("Total Weight".into(), "0.00 oz".into())));
        assert!(!empty.attributes.iter().any(|(label, _)| label == "Weight"));
        metadata.contents.push((definition(sword), 1));
        let loaded = details(container, 0, 1, 1, Some(&metadata), Some(3500))
            .ok_or("known nonzero contents aggregate")?;
        assert!(loaded.attributes.contains(&("Total Weight".into(), "35.00 oz".into())));
        assert!(!loaded.attributes.iter().any(|(label, _)| label == "Weight"));
        Ok(())
    }
}

const MAX_PERMISSION_SESSIONS: usize = 1024;
#[derive(Default)]
pub(super) struct Permissions(Mutex<HashMap<GameSessionId, Permission>>);
struct Permission {
    entity: EntityRef,
    all: bool,
    requests: HashMap<GameSessionId, (EntityRef, tokio::time::Instant)>,
    grants: HashMap<GameSessionId, EntityRef>,
}
impl Permissions {
    fn with<T>(
        &self,
        session: GameSessionId,
        entity: EntityRef,
        f: impl FnOnce(&mut Permission) -> Option<T>,
    ) -> Option<T> {
        let mut book = self.0.lock().ok()?;
        if book.len() >= MAX_PERMISSION_SESSIONS && !book.contains_key(&session) {
            return None;
        }
        let entry = book.entry(session).or_insert_with(|| Permission {
            entity,
            all: false,
            requests: HashMap::new(),
            grants: HashMap::new(),
        });
        if entry.entity != entity {
            *entry = Permission {
                entity,
                all: false,
                requests: HashMap::new(),
                grants: HashMap::new(),
            };
        }
        entry
            .requests
            .retain(|_, (_, at)| at.elapsed() < std::time::Duration::from_secs(60));
        f(entry)
    }
    fn allowed(
        &self,
        owner: GameSessionId,
        observer: GameSessionId,
        entity: EntityRef,
        target: EntityRef,
    ) -> bool {
        self.0.lock().ok().is_some_and(|book| {
            book.get(&owner).is_some_and(|p| {
                p.entity == target && (p.all || p.grants.get(&observer) == Some(&entity))
            })
        })
    }
    pub(super) fn forget(&self, session: GameSessionId) {
        if let Ok(mut book) = self.0.lock() {
            book.remove(&session);
            for entry in book.values_mut() {
                entry.requests.remove(&session);
                entry.grants.remove(&session);
            }
        }
    }
}
async fn own_entity(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
) -> Option<EntityRef> {
    let runtime = owner
        .root
        .without_holder_reservation(owner.runtime.lock())
        .await;
    own_entity_for(&runtime, actor)
}
fn own_entity_for(
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
) -> Option<EntityRef> {
    let visible = runtime.visible_players_and_npcs();
    let player = visible.players.iter().find(|p| p.actor == actor)?;
    Some(EntityRef {
        identity: actor.placement_identity(),
        generation: player.generation,
    })
}
async fn permission(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    action: u8,
    target: Option<EntityRef>,
) -> Option<Reply> {
    let actor = admitted.runtime_actor?;
    let own = own_entity(owner, actor).await?;
    let permissions = &owner.states.inspection_permissions;
    let peers = oteryn_protocol_oteryn::inspection::MAX_PERMISSION_PEERS;
    if action == 6 {
        let pending =
            permissions.with(admitted.game_session_id, own, |p| Some(p.requests.clone()))?;
        let mut requests = Vec::new();
        for (session, (entity, _)) in pending {
            if player(owner, actor, entity)
                .await
                .is_some_and(|(_, current)| session == current)
            {
                requests.push(entity);
            }
        }
        requests.sort_by_key(|p| (p.identity, p.generation));
        let mut reply = Reply::refused(8);
        reply.requests = requests;
        return Some(reply);
    }
    if action == 4 || action == 5 {
        permissions.with(admitted.game_session_id, own, |p| {
            p.all = action == 4;
            Some(())
        })?;
        return Some(Reply::refused(8));
    }
    let target = target?;
    let (_, session) = player(owner, actor, target).await?;
    match action {
        1 => {
            permissions.with(session, target, |p| {
                if p.requests.len() >= peers && !p.requests.contains_key(&admitted.game_session_id)
                {
                    return None;
                }
                p.requests
                    .insert(admitted.game_session_id, (own, tokio::time::Instant::now()));
                Some(())
            })?;
            Some(Reply::refused(7))
        }
        2 => {
            permissions.with(admitted.game_session_id, own, |p| {
                if p.grants.len() >= peers && !p.grants.contains_key(&session) {
                    return None;
                }
                p.grants.insert(session, target);
                p.requests.remove(&session);
                Some(())
            })?;
            Some(Reply::refused(8))
        }
        3 => {
            permissions.with(admitted.game_session_id, own, |p| {
                p.grants.remove(&session);
                p.requests.remove(&session);
                Some(())
            })?;
            Some(Reply::refused(8))
        }
        _ => None,
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "inspection/catalogue_tests.rs"]
mod catalogue_tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "inspection/sources_tests.rs"]
mod sources_tests;

#[cfg(test)]
mod item_lookup_tests {
    use super::*;
    use crate::durability::{DurabilityError, item_transfer::ItemTransferError};

    #[test]
    fn busy_inspection_lane_does_not_reserve_the_holder() -> Result<(), Box<dyn std::error::Error>> {
        use crate::durability::{DurabilityRoot, spell_owner_commit::SpellLane};
        use crate::foundation::{ChannelId, WorldId};
        use std::{future::{Future, poll_fn}, task::Poll};

        tokio::runtime::Builder::new_current_thread().enable_time().start_paused(true).build()?
            .block_on(async {
                let root = DurabilityRoot::connect_test_runtime("postgres://oteryn@127.0.0.1:1/oteryn")?;
                let id = [1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 1];
                let lane = SpellLane::new(
                    WorldId::decode(&id).map_err(|error| format!("{error:?}"))?,
                    ChannelId::decode(&id).map_err(|error| format!("{error:?}"))?,
                );
                // A SpellLanePermit forbids holder waits for its owning task.
                // Contention is between independent owners.
                let (locked, writer_entered) = tokio::sync::oneshot::channel();
                let (release_writer, released) = tokio::sync::oneshot::channel();
                let writer_lane = lane.clone();
                let writer = tokio::spawn(async move {
                    let _permit = writer_lane.acquire().await.map_err(|_| "lane writer")?;
                    locked.send(()).map_err(|_| "inspection stopped")?;
                    released.await.map_err(|_| "writer release dropped")
                });
                writer_entered.await?;
                let budget = super::super::AdmissionRetryBudget::for_command(&root);
                let inspection = retry_inspection(&budget, async |retry| {
                    InspectionRead::begin(&lane, retry)?;
                    Some(())
                });
                tokio::pin!(inspection);
                assert!(poll_fn(|cx| Poll::Ready(inspection.as_mut().poll(cx))).await.is_pending());
                assert!(!root.has_holder_waiter());
                release_writer.send(()).map_err(|_| "lane writer stopped")?;
                writer.await??;
                assert_eq!(inspection.await, Some(()));
                Ok(())
            })
    }

    #[test]
    fn channel_item_inspection_retries_busy_initial_and_verification_lookups()
    -> Result<(), Box<dyn std::error::Error>> {
        channel_item_inspection_with_busy_holder(false)
    }

    #[test]
    fn channel_item_inspection_refuses_when_holder_stays_busy()
    -> Result<(), Box<dyn std::error::Error>> {
        channel_item_inspection_with_busy_holder(true)
    }

    fn channel_item_inspection_with_busy_holder(
        stays_busy: bool,
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::durability::spell_owner_commit::SpellLane;
        use crate::foundation::{ChannelId, WorldId};
        use std::{
            future::{Future, poll_fn},
            task::Poll,
        };

        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()?
            .block_on(async {
                let id = [1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 1];
                let session = GameSessionId::decode(&id).map_err(|error| format!("{error:?}"))?;
                let lane = SpellLane::new(
                    WorldId::decode(&id).map_err(|error| format!("{error:?}"))?,
                    ChannelId::decode(&id).map_err(|error| format!("{error:?}"))?,
                );
                let mut statuses = Vec::new();
                for failing_read in 0..2 {
                    let holder = tokio::sync::Semaphore::new(1);
                    let busy = holder.try_acquire()?;
                    let start = tokio::time::Instant::now();
                    let window = super::super::COMMAND_HOLDER_WINDOW;
                    let mut inspect = std::pin::pin!(inspect_with_retry(
                        Request::Item(std::num::NonZeroU64::MIN),
                        || super::super::AdmissionRetryBudget {
                            deadline: start + window,
                            backoff: super::super::RECONCILE_BACKOFF,
                            ..super::super::AdmissionRetryBudget::new(&session)
                        },
                        async |retry| {
                            let _read = InspectionRead::begin(&lane, retry)?;
                            for read in 0..2 {
                                let observation = if read == failing_read {
                                    holder.try_acquire().map(drop).map_err(|_| {
                                        ItemObservationError::carried_read(
                                            DurabilityError::RootNotReady,
                                        )
                                    })
                                } else {
                                    Ok(())
                                };
                                item_observation(observation, retry)?;
                            }
                            Some(Reply {
                                status: 1,
                                requests: Vec::new(),
                                catalogue: None,
                                items: Vec::new(),
                            })
                        },
                    ));

                    let first_poll = poll_fn(|cx| Poll::Ready(inspect.as_mut().poll(cx))).await;
                    assert!(
                        lane.try_observe_read_fence().is_some(),
                        "lane held across backoff"
                    );
                    let reply = match first_poll {
                        Poll::Ready(reply) => reply,
                        Poll::Pending if stays_busy => inspect.await,
                        Poll::Pending => {
                            drop(busy);
                            inspect.await
                        }
                    }
                    .unwrap_or_else(|| Reply::refused(2));

                    assert!(start.elapsed() <= window);
                    statuses.push(reply.status);
                }
                assert_eq!(
                    statuses,
                    if stays_busy { [2, 2] } else { [1, 1] },
                    "initial and verification reply status",
                );
                Ok(())
            })
    }

    #[test]
    fn inspection_retries_busy_item_observations() -> Result<(), Box<dyn std::error::Error>> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()?;
        runtime.block_on(async {
            let busy_errors: [fn() -> ItemObservationError; 2] = [
                || ItemObservationError::carried_read(DurabilityError::RootNotReady),
                || ItemObservationError::corpse_read(DurabilityError::RootNotReady.into()),
            ];
            let session = GameSessionId::decode(&[
                1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 1,
            ])
            .map_err(|error| format!("{error:?}"))?;
            let mut outcomes = Vec::new();
            for (lookup, busy) in ["carried item", "corpse entry"].into_iter().zip(busy_errors) {
                for (failing_read, phase) in ["initial", "verification"].into_iter().enumerate() {
                    let budget = super::super::AdmissionRetryBudget::new(&session);
                    let mut attempts = 0;
                    let reply = retry_inspection(&budget, async |retry| {
                        attempts += 1;
                        for read in 0..2 {
                            let result = if attempts == 1 && read == failing_read {
                                Err(busy())
                            } else {
                                Ok(())
                            };
                            item_observation(result, retry)?;
                        }
                        Some(())
                    })
                    .await;
                    let status = if reply.is_some() { 1 } else { 2 };
                    outcomes.push((lookup, phase, status, attempts));
                }
            }
            assert_eq!(
                outcomes,
                [
                    ("carried item", "initial", 1, 2),
                    ("carried item", "verification", 1, 2),
                    ("corpse entry", "initial", 1, 2),
                    ("corpse entry", "verification", 1, 2),
                ],
            );

            let mut retry = InspectionRetry::None;
            let refusal = ItemObservationError::corpse_read(ItemTransferError::AuthorityRejected);
            assert!(item_observation::<()>(Err(refusal), &mut retry).is_none());
            assert_eq!(retry, InspectionRetry::None);
            Ok(())
        })
    }
}
