//! INSPECT-1 read-only composition. Handles, current custody and the content pin are
//! revalidated after metadata I/O; instance identities never leave the server.
use super::item_look::{ItemObservationError, observe_item};
#[cfg(test)]
use super::item_ref_admission::definition_ref;
use super::item_ref_admission::pinned_index;
use super::{
    ComposedFreshAdmission,
    connection::AdmittedSession,
    item_view::{ItemKey, SessionItemView},
};
#[cfg(test)]
use crate::content::ReferenceItemField::Known;
#[cfg(test)]
use crate::content::native_gameplay::ItemProfileRecord;
use crate::durability::spell_owner_commit::{SpellLaneObservation, SpellLaneReadFence};
use crate::durability::{inspection::ItemMetadata, item_mint::TypedDefinitionRef};
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use oteryn_gameplay_dispatch_items::gameplay_transport::inspection::{
    InspectionRetry, inspect_with_retry, item_observation, own_entity_for,
};
#[cfg(test)]
use oteryn_gameplay_dispatch_items::gameplay_transport::inspection::{
    details, pause_item_lookup, retry_inspection,
};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::inspection::{
    PAUSE_ITEM_LOOKUP, PAUSE_PUBLICATION, TRADE_BEFORE_METADATA, tier_description,
};
#[path = "inspection/catalogue.rs"]
mod catalogue;
#[path = "inspection_imbuements.rs"]
mod imbuement_text;
#[path = "inspection/sources.rs"]
mod sources;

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

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::inspection::Permissions;
use oteryn_protocol_oteryn::inspection::{InspectedItem, Reply, Request};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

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
        Request::CataloguePage(query) => catalogue::query(&owner.items(), query).await,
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
    oteryn_gameplay_dispatch_items::gameplay_transport::inspection::current_inspector(
        &owner.items(),
        runtime,
        admitted,
        actor,
    )
}

async fn player(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    target: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
) -> Option<(
    crate::foundation::ExactActorRef,
    crate::foundation::GameSessionId,
)> {
    oteryn_gameplay_dispatch_items::gameplay_transport::inspection::player(
        &owner.items(),
        actor,
        target,
    )
    .await
}

fn player_for(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &mut ChannelRuntimeV1,
    actor: ExactActorRef,
    target: EntityRef,
) -> Option<(ExactActorRef, GameSessionId)> {
    oteryn_gameplay_dispatch_items::gameplay_transport::inspection::player_for(
        &owner.items(),
        runtime,
        actor,
        target,
    )
}
async fn metadata(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    key: ItemKey,
    definition: &TypedDefinitionRef,
    count: u32,
    retry: &mut InspectionRetry,
) -> Option<Option<ItemMetadata>> {
    oteryn_gameplay_dispatch_items::gameplay_transport::inspection::metadata(
        &owner.items(),
        admitted,
        key,
        definition,
        count,
        retry,
    )
    .await
}
async fn project(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    slot: u8,
    definition: &TypedDefinitionRef,
    count: u32,
    metadata: Option<&ItemMetadata>,
) -> Option<InspectedItem> {
    oteryn_gameplay_dispatch_items::gameplay_transport::inspection::project(
        &owner.items(),
        slot,
        definition,
        count,
        metadata,
    )
    .await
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

async fn own_entity(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
) -> Option<EntityRef> {
    oteryn_gameplay_dispatch_items::gameplay_transport::inspection::own_entity(
        &owner.items(),
        actor,
    )
    .await
}
async fn permission(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    action: u8,
    target: Option<EntityRef>,
) -> Option<Reply> {
    oteryn_gameplay_dispatch_items::gameplay_transport::inspection::permission(
        &owner.items(),
        admitted,
        action,
        target,
    )
    .await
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
