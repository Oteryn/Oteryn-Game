//! W18: ordinary USE and map presentation of immutable House decorations.
use super::house_query::host::{
    DecoratedFacts, HouseBaseMapEntry, MapViewSource, resolve_map_target,
};
use super::house_query::host::{ExactActorRef, HouseCommands, HouseHost, HouseOwner};
use super::house_query::host::{ItemMutationReceipt, RotationReply};
use super::house_query::host::{UseCommand, UseOutcome};
use crate::durability::DurabilityError;
use crate::durability::consume_transform::HouseActionContext;
use crate::durability::house_base_decorations::{
    HouseBaseDecorationSet, HouseBaseDecorationSource,
};
use crate::foundation::{CommandId, CommandRef};
use crate::map::overlay::TilePos;
use crate::map::view::{self, MapFacts};
use oteryn_protocol_oteryn::world_map::MapDefinition;
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
use serde::Deserialize;
use std::{collections::BTreeSet, sync::OnceLock};

#[derive(Clone, Deserialize)]
struct Pair {
    item_id: u32,
    target: u32,
    kind: Option<String>,
    #[serde(default)]
    noop: bool,
}
#[derive(Deserialize)]
struct Catalogue {
    schema: String,
    crystal_commit: String,
    windows: Vec<Pair>,
    native_transforms: Vec<Pair>,
}
fn catalogue() -> Option<&'static Catalogue> {
    static VALUE: OnceLock<Option<Catalogue>> = OnceLock::new();
    VALUE
        .get_or_init(|| {
            let value: Catalogue = serde_json::from_str(include_str!(
                "../../../../../tools/content-schema/native-gameplay/house-decoration-actions.json"
            ))
            .ok()?;
            (value.schema == "OTERYN_HOUSE_DECORATION_ACTIONS/v1"
                && value.crystal_commit == "201189f871d23597b82caf88fd611454a2ddefb8"
                && value.windows.len() <= 1024
                && value.native_transforms.len() <= 4096)
                .then_some(value)
        })
        .as_ref()
}
fn source_rule(id: u32, rotate: bool) -> Option<(Pair, bool)> {
    let catalogue = catalogue()?;
    // Crystal items.xml:24109-24129,35424-35427 and the verdant head.
    static STATIC_PAIRS: std::sync::LazyLock<[Pair; 3]> = std::sync::LazyLock::new(|| {
        [ROTATIONS.dracoyle, ROTATIONS.drawer, ROTATIONS.verdant_head].map(|(item_id, target)| {
            Pair {
                item_id,
                target,
                kind: None,
                noop: false,
            }
        })
    });
    if rotate && let Some(pair) = STATIC_PAIRS.iter().find(|pair| pair.item_id == id) {
        return Some((pair.clone(), false));
    }
    if !rotate && let Some(pair) = catalogue.windows.iter().find(|pair| pair.item_id == id) {
        return Some((pair.clone(), true));
    }
    catalogue
        .native_transforms
        .iter()
        .find(|pair| {
            pair.item_id == id
                && pair.kind.as_deref() == Some(if rotate { "ROTATE" } else { "USE" })
        })
        .cloned()
        .or_else(|| {
            if rotate {
                return None;
            }
            Some(Pair {
                item_id: id,
                target: crate::durability::item_rotate::switches::successor(id)?,
                kind: Some("USE".into()),
                noop: false,
            })
        })
        .map(|pair| (pair, false))
}

fn timed_keys(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> Option<BTreeSet<String>> {
    let mut timed = BTreeSet::new();
    for id in catalogue()?
        .native_transforms
        .iter()
        .flat_map(|pair| [pair.item_id, pair.target])
    {
        // Publish phases only after their complete decay path qualifies.
        if let Some(chain) =
            qualified_timed_chain(native, format!("oteryn:item.tibia.i{id}"), &timed)
        {
            timed.extend(chain);
        }
    }
    Some(timed)
}

fn qualified_timed_chain(
    native: &crate::content::native_gameplay::NativeGameplayState,
    source: String,
    qualified: &BTreeSet<String>,
) -> Option<BTreeSet<String>> {
    use crate::content::{ReferenceItemField as F, ReferenceMilliseconds, ReferenceTemporalMode};
    let mut chain = BTreeSet::new();
    let mut next = Some(source);
    while let Some(key) = next.take() {
        if qualified.contains(&key) || chain.contains(&key) {
            break;
        }
        let Some(policy) = native.item_policy(&key, "definition-r1") else {
            break;
        };
        let F::Known(temporal) = &policy.record().semantics.temporal else {
            break;
        };
        if chain.len() >= 8192
            || temporal.consumption_mode != F::Known(ReferenceTemporalMode::DurableAbsoluteDeadline)
            || temporal.stop_duration != F::Known(false)
            || !matches!(temporal.duration, F::Known(ReferenceMilliseconds(duration)) if duration > 0)
        {
            return None;
        }
        if let F::Known(target) = &temporal.decay_target {
            if target.revision != "definition-r1" {
                return None;
            }
            next = Some(target.key.clone());
        }
        chain.insert(key);
    }
    Some(chain)
}
fn item_id(key: &str) -> Option<u32> {
    key.strip_prefix("oteryn:item.tibia.i")?.parse().ok()
}
pub fn is_static_rotatable(key: &str) -> bool {
    item_id(key).is_some_and(|id| source_rule(id, true).is_some())
}
fn outcome(disposition: UseDisposition) -> Option<UseOutcome> {
    Some(UseOutcome {
        disposition,
        ..UseOutcome::rejected()
    })
}

impl<H: HouseHost> HouseOwner<'_, '_, '_, '_, H> {
    /// Capture both possible adjacent BED components from this exact House and bundle.
    /// Crystal bed_modification_kits.lua:21-47 picks the orientation from the actual head.
    pub async fn prepare_house_bed_changes(
        &self,
        context: &HouseActionContext,
        target: &WorldObjectTarget,
    ) -> Option<serde_json::Value> {
        let map = self.host.bundle_map()?;
        let native = self.active_generation?.native_gameplay()?;
        let index = native.item_index()?;
        let bundle = map.overlay.base().digest();
        let changes = self.house_base_decoration_facts(context, bundle).await?;
        let base = map.facts.base_only();
        let facts = DecoratedFacts {
            base: &base,
            changes: &changes,
        };
        let content_generation = self
            .runtime
            .lock()
            .await
            .content_pin()
            .client_artifact_digest();
        let source = MapViewSource {
            overlay: &map.overlay,
            facts: &facts,
            content_generation,
            reset_epoch: self.reset_epoch,
        };
        let resolved = resolve_map_target(&source, target, |_| None::<()>).ok()?;
        let house = super::house_query::source_house_id(context.house().house_key())?;
        let at = context.position();
        if i32::from(resolved.pos.floor) != -at[2]
            || i32::from(resolved.pos.x).abs_diff(at[0]) > 1
            || i32::from(resolved.pos.y).abs_diff(at[1]) > 1
        {
            return None;
        }
        let bed = |pos: TilePos, expected_key: Option<u64>| -> Option<serde_json::Value> {
            if map.facts.house_id(pos) != Some(house) {
                return None;
            }
            let tile = view::compose_tile(&map.overlay, &facts, pos).ok()??;
            let mut beds = tile.entries.into_iter().rev().filter_map(|entry| {
                let view::MapEntryKey::Base(key) = entry.source.key() else { return None; };
                if expected_key.is_some_and(|expected| key!=expected) || entry.facts.bound { return None; }
                let MapDefinition::Item(reference)=entry.facts.definition else { return None; };
                let definition = super::house_query::host::typed_definition(index,reference)?;
                let policy = native.item_policy(&definition.production_key,&definition.revision_ref)?.record();
                if !matches!(&policy.semantics.classification,crate::content::ReferenceItemField::Known(classification)
                    if classification.item_type==crate::content::ReferenceItemField::Known(crate::content::ReferenceItemType::Bed)) {
                    return None;
                }
                Some(serde_json::json!({"placement_key":key.to_string(),
                    "expected_revision":facts.object_revision(key),"before_key":definition.production_key,
                    "position":[i32::from(pos.x),i32::from(pos.y),-i32::from(pos.floor)]}))
            });
            beds.next()
        };
        let first = bed(resolved.pos, Some(resolved.placement_key))?;
        let south = resolved
            .pos
            .y
            .checked_add(1)
            .and_then(|y| bed(TilePos { y, ..resolved.pos }, None));
        let east = resolved
            .pos
            .x
            .checked_add(1)
            .and_then(|x| bed(TilePos { x, ..resolved.pos }, None));
        Some(
            serde_json::json!({"bundle_digest":bundle.as_slice(),"target":first,"south":south,"east":east}),
        )
    }

    pub async fn house_base_decoration_facts(
        &self,
        context: &HouseActionContext,
        bundle: [u8; 32],
    ) -> Option<Vec<HouseBaseMapEntry>> {
        self.house_base_decoration_facts_checked(context, bundle)
            .await
            .ok()
            .flatten()
    }

    pub async fn house_base_decoration_facts_checked(
        &self,
        context: &HouseActionContext,
        bundle: [u8; 32],
    ) -> Result<Option<Vec<HouseBaseMapEntry>>, DurabilityError> {
        let native = self
            .active_generation
            .and_then(|active| active.native_gameplay())
            .ok_or(DurabilityError::InvalidStoredState)?;
        let index = native
            .item_index()
            .ok_or(DurabilityError::InvalidStoredState)?;
        let Some(mut stored) = self
            .root
            .read_house_base_decorations(self.holder, context, bundle)
            .await?
        else {
            return Ok(None);
        };
        if !stored.materialized {
            let map = self
                .host
                .bundle_map()
                .ok_or(DurabilityError::InvalidStoredState)?;
            if map.overlay.base().digest() != bundle {
                return Err(DurabilityError::InvalidStoredState);
            }
            let house = super::house_query::source_house_id(context.house().house_key())
                .ok_or(DurabilityError::InvalidStoredState)?;
            let timed = timed_keys(native).ok_or(DurabilityError::InvalidStoredState)?;
            let base = map.facts.base_only();
            let mut initial = Vec::new();
            if !timed.is_empty() {
                for pos in map.facts.house_tiles(house) {
                    let mut entries = Vec::new();
                    view::compose_into(map.overlay.base(), None, &base, pos, &mut entries)
                        .map_err(|_| DurabilityError::InvalidStoredState)?;
                    for entry in entries {
                        let view::MapEntryKey::Base(placement_key) = entry.source.key() else {
                            continue;
                        };
                        let MapDefinition::Item(reference) = entry.facts.definition else {
                            continue;
                        };
                        if entry.facts.bound {
                            continue;
                        }
                        let definition =
                            super::house_query::host::typed_definition(index, reference)
                                .ok_or(DurabilityError::InvalidStoredState)?;
                        if definition.revision_ref == "definition-r1"
                            && timed.contains(&definition.production_key)
                        {
                            initial.push(HouseBaseDecorationSource {
                                placement_key,
                                before_key: definition.production_key,
                                position: [
                                    i32::from(pos.x),
                                    i32::from(pos.y),
                                    -i32::from(pos.floor),
                                ],
                            });
                        }
                    }
                }
            }
            self.root
                .materialize_house_base_decorations(self.holder, context, bundle, initial)
                .await?;
            let Some(reloaded) = self
                .root
                .read_house_base_decorations(self.holder, context, bundle)
                .await?
            else {
                return Ok(None);
            };
            if !reloaded.materialized {
                return Err(DurabilityError::InvalidStoredState);
            }
            stored = reloaded;
        }
        let mut result = Vec::with_capacity(stored.entries.len());
        for state in stored.entries {
            let reference = index
                .definition_ref("Item", &state.definition_key, "definition-r1")
                .ok_or(DurabilityError::InvalidStoredState)?;
            result.push(HouseBaseMapEntry {
                placement_key: state.placement_key,
                definition: MapDefinition::Item(reference),
                appearance_id: view::appearance_id(&state.definition_key, None),
                blocks_projectile: super::house_item_use::house_item_blocks_projectile(
                    native,
                    &state.definition_key,
                ),
                revision: state.revision,
            });
        }
        Ok(Some(result))
    }

    /// Source membership, current actor, and immutable command receipt are independent checks.
    pub async fn use_house_base_decoration(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        target: &WorldObjectTarget,
    ) -> Option<UseOutcome> {
        self.house_base_decoration_action(actor, command, target, RotationReply::WorldUse, None)
            .await
    }

    pub async fn rotate_house_base_decoration(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        target: &WorldObjectTarget,
        reply: RotationReply,
        generic_wire: Option<&[u8]>,
    ) -> Option<UseOutcome> {
        self.house_base_decoration_action(actor, command, target, reply, generic_wire)
            .await
    }

    async fn house_base_decoration_action(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        target: &WorldObjectTarget,
        reply: RotationReply,
        generic_wire: Option<&[u8]>,
    ) -> Option<UseOutcome> {
        let rotate = !matches!(reply, RotationReply::WorldUse);
        let fence = command.item_fence?;
        if !matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        ) {
            return None;
        }
        let command_ref = CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).ok()?,
        );
        use oteryn_protocol_oteryn::{house_rotation as house, item_rotate, world_object};
        let (command_type, wire) = match reply {
            RotationReply::Generic => (
                item_rotate::COMMAND_TYPE_ITEM_ROTATE,
                generic_wire?.to_vec(),
            ),
            RotationReply::House => (
                house::COMMAND,
                house::Request::Rotate(house::Target::Base(target.clone())).encode()?,
            ),
            RotationReply::WorldUse => (
                world_object::COMMAND_TYPE_USE_INTENT,
                match self
                    .host
                    .original_wire(command_ref, world_object::COMMAND_TYPE_USE_INTENT)
                {
                    Some(wire) => wire,
                    None => world_object::encode_use_intent(target).ok()?,
                },
            ),
        };
        // Generic and explicit rotation already passed the shared probe.
        if !rotate {
            match self
                .host
                .probe_owner_receipt(command_ref, command_type, &wire, fence)
                .await
            {
                Ok(Some(crate::durability::command_replay::CommandReceipt::Stale)) => {
                    return outcome(UseDisposition::StaleState);
                }
                Ok(Some(_)) => return outcome(UseDisposition::Committed),
                Ok(None) => {}
                Err(error) => {
                    super::house_query::host::flag_checkout(
                        oteryn_gameplay_dispatch_core::gameplay_transport::command_write::repeat_cancelled_read(error),
                    );
                    return outcome(UseDisposition::Rejected);
                }
            }
        }
        let intent = if rotate {
            [command_type.to_be_bytes().as_slice(), &wire].concat()
        } else {
            wire
        };
        let map = self.host.bundle_map()?;
        let Ok(_lane) = self.host.spell_lane_permit().await else {
            return outcome(UseDisposition::Exhausted);
        };
        let (context, generation) = {
            let runtime = self.runtime.lock().await;
            runtime
                .house_actor_state(actor, command.game_session_id)
                .ok()?;
            if !runtime
                .house_player_control_facts(actor, command.game_session_id)
                .is_ok_and(|facts| facts.control_loss.is_none())
            {
                return outcome(UseDisposition::Rejected);
            }
            let context = match HouseActionContext::from_native_owner(
                &runtime,
                actor,
                command.game_session_id,
                fence,
            ) {
                Ok(context) => context,
                Err(_) => return outcome(UseDisposition::StaleState),
            };
            if super::house_query::host::pinned_index(&runtime, self.active_generation).is_none() {
                return outcome(UseDisposition::StaleState);
            }
            (context, runtime.content_pin().client_artifact_digest())
        };
        let bundle = map.overlay.base().digest();
        let Some(changes) = self.house_base_decoration_facts(&context, bundle).await else {
            return outcome(UseDisposition::NotPossible);
        };
        let base = map.facts.base_only();
        let facts = DecoratedFacts {
            base: &base,
            changes: &changes,
        };
        let source = MapViewSource {
            overlay: &map.overlay,
            facts: &facts,
            content_generation: generation,
            reset_epoch: self.reset_epoch,
        };
        let resolved = match resolve_map_target(&source, target, |_| None::<()>) {
            Ok(resolved) => resolved,
            Err(_) => return outcome(UseDisposition::StaleState),
        };
        let before = view::compose_tile(&map.overlay, &facts, resolved.pos)
            .ok()??
            .entries
            .into_iter()
            .find(|entry| entry.source.key() == view::MapEntryKey::Base(resolved.placement_key))?
            .facts;
        let MapDefinition::Item(reference) = before.definition else {
            return outcome(UseDisposition::NothingToUse);
        };
        let native = self.active_generation?.native_gameplay()?;
        let index = native.item_index()?;
        let definition = super::house_query::host::typed_definition(index, reference)?;
        let (rule, window) =
            item_id(&definition.production_key).and_then(|id| source_rule(id, rotate))?;
        if before.bound {
            return outcome(UseDisposition::NothingToUse);
        }
        let Some(source_house) = super::house_query::source_house_id(context.house().house_key())
        else {
            return outcome(UseDisposition::NotPossible);
        };
        // Crystal windows.lua:13-30 resolves the actual tile, then north, then west.
        let house_cell = std::iter::once(resolved.pos)
            .chain(
                window
                    .then_some([
                        resolved
                            .pos
                            .y
                            .checked_sub(1)
                            .map(|y| TilePos { y, ..resolved.pos }),
                        resolved
                            .pos
                            .x
                            .checked_sub(1)
                            .map(|x| TilePos { x, ..resolved.pos }),
                    ])
                    .into_iter()
                    .flatten()
                    .flatten(),
            )
            .find(|pos| map.facts.house_id(*pos).is_some());
        let Some(house_cell) = house_cell else {
            return outcome(UseDisposition::NothingToUse);
        };
        if map.facts.house_id(house_cell) != Some(source_house) {
            return outcome(UseDisposition::NothingToUse);
        }
        let at = context.position();
        if i32::from(resolved.pos.floor) != -at[2]
            || i32::from(resolved.pos.x).abs_diff(at[0]) > 1
            || i32::from(resolved.pos.y).abs_diff(at[1]) > 1
        {
            return outcome(UseDisposition::TooFar);
        }
        let after_key = format!("oteryn:item.tibia.i{}", rule.target);
        let Some(after) = native.item_policy(&after_key, "definition-r1") else {
            return outcome(UseDisposition::NotPossible);
        };
        let Some(policy) = native.item_policy(&definition.production_key, &definition.revision_ref)
        else {
            return outcome(UseDisposition::NotPossible);
        };
        let before_solid = policy.record().attributes.blocks_movement;
        let after_solid = after.record().attributes.blocks_movement;
        // Movement and placement consume this exact release from the House owner.
        let releases_verdant_head = rotate
            && (rule.item_id, rule.target, before_solid, after_solid)
                == (
                    ROTATIONS.verdant_head.0,
                    ROTATIONS.verdant_head.1,
                    Some(true),
                    Some(false),
                );
        if before_solid.is_none() || (before_solid != after_solid && !releases_verdant_head) {
            return outcome(UseDisposition::NotPossible);
        }
        {
            let runtime = self.runtime.lock().await;
            let Ok(current) = HouseActionContext::from_native_owner(
                &runtime,
                actor,
                command.game_session_id,
                fence,
            ) else {
                return outcome(UseDisposition::StaleState);
            };
            if current.position() != at
                || runtime.content_pin().client_artifact_digest() != generation
                || !runtime
                    .house_player_control_facts(actor, command.game_session_id)
                    .is_ok_and(|facts| facts.control_loss.is_none())
                || self
                    .host
                    .spell_states()
                    .try_lock()
                    .map_or(true, |states| states.is_dead(actor))
            {
                return outcome(UseDisposition::StaleState);
            }
            if !self.host.admit_world_action(actor) {
                return outcome(UseDisposition::Exhausted);
            }
        }
        // Crystal game.cpp:3054-3057 keeps the source Item when the requested type is absent.
        if rule.noop || rule.item_id == rule.target {
            return outcome(UseDisposition::Committed);
        }
        let request = HouseBaseDecorationSet {
            bundle,
            command: command.command_id,
            placement: resolved.placement_key,
            expected_revision: target.expected_revision,
            before_key: definition.production_key,
            after_key,
            intent,
            rotate,
            house_cell: [
                i32::from(house_cell.x),
                i32::from(house_cell.y),
                -i32::from(house_cell.floor),
            ],
        };
        self.host.mark_item_mutation(
            command_ref,
            ItemMutationReceipt::HouseBaseDecoration {
                house: context.house().clone(),
                bundle,
                intent: request.intent.clone(),
                reply,
            },
        );
        match self
            .root
            .set_house_base_decoration(self.holder, &context, request)
            .await
        {
            Ok(disposition) => outcome(disposition),
            Err(DurabilityError::CommitOutcomeUnknown) => {
                self.host.commands().wait_for_use_receipt(command_ref);
                // In ordinary USE this owns the target. Stop fallback handlers;
                // the connection sees the pending receipt before encoding.
                outcome(UseDisposition::Rejected)
            }
            Err(_) => {
                self.host
                    .complete_consumable(command, UseDisposition::NotPossible);
                outcome(UseDisposition::NotPossible)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::source_rule;

    #[test]
    fn house_lamps_switch_on_use_only() {
        for (id, target) in [(2907, 2908), (2908, 2907), (2535, 2536), (2772, 2773)] {
            assert_eq!(
                source_rule(id, false).map(|(rule, _)| rule.target),
                Some(target)
            );
            assert_ne!(
                source_rule(id, true).map(|(rule, _)| rule.target),
                Some(target)
            );
        }
    }

    #[test]
    fn house_rotation_resolves_new_decoration_and_bed_forms() {
        // Crystal items.xml:4975 (standing mirror) and 60735
        // (blue headboard) assign each selected form its own rotateTo target.
        for (source, target) in [(2453, 2454), (32473, 32491)] {
            assert_eq!(
                source_rule(source, true).map(|(rule, _)| (rule.target, rule.noop)),
                Some((target, false))
            );
        }
    }
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RotationsContent {
    pub dracoyle: (u32, u32),
    pub drawer: (u32, u32),
    pub verdant_head: (u32, u32),
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static ROTATIONS: std::sync::LazyLock<RotationsContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/houses/static-rotations.json"
    ))
    .expect("invalid houses/static-rotations content")
});

#[test]
fn load_rotations_content() {
    assert!(
        [ROTATIONS.dracoyle, ROTATIONS.drawer, ROTATIONS.verdant_head]
            .iter()
            .all(|(source, target)| source != target)
    );
}
