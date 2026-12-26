//! Mirror of `gameplay_transport::actor_spell::world_item_cast` in `oteryn-gameplay-dispatch`.

use crate::ability::{AbilityOccurrence, RevisionSet};
use crate::content::QualifiedNativeEntryRoom;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::character_build::BuildOccurrence;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::spell_item_transaction as items;
use crate::durability::spell_items_abi::{
    InventoryCustody, QualifiedItemDecay, QualifiedItemDefinition, SourceCasterOrigin,
    SpellGroundTarget, SpellItemOperation, SpellItemTransactionRequest,
};
use crate::foundation::{ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId};
use crate::gameplay_transport::actor_spell::native_combat_cast::NativeCastDispatch;
use crate::gameplay_transport::actor_spell::native_combat_cast::{ParkedMarker, ParkedMarkerKind};
use crate::gameplay_transport::actor_spell::owner_commit::stage_player_batch;
use crate::gameplay_transport::actor_spell::world_item_cast::grant_reads::GrantReads;
use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use crate::spell::cast::{OwnerCastRefusal, prepare_native_owner_cast_with_caster};
use crate::spell::combat_batch::OwnerCombatBatch;
use crate::spell::harmony::HarmonyMultiplier;
use crate::spell::native::{Facts, Plan};
use crate::spell::owned_cast_facts::OwnedCastFacts;
use crate::spell::{Execution, OperationalCastFacts, SpellDefinition};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::world_item_cast::PreparedWorldItemCast;
use oteryn_gameplay_spell_rules::dispatch_plans::world_item_cast as item_rules;
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellCastIntent, SpellTarget};
use oteryn_simulation_determinism::SemanticTimeMicros;
use serde_json::json;
use sha2::{Digest, Sha256};
pub mod from_memory;
pub mod grant_reads;

pub struct CommittedConjureCooldown {
    pub started: SemanticTimeMicros,
    pub deadlines: Vec<(String, u64)>,
    pub trace: Option<[u8; 16]>,
}

impl CommittedConjureCooldown {
    pub fn emit(
        self,
        emit: fn(&str, &oteryn_error_codes::Line<'_>),
        spell: &SpellDefinition,
        intent: SpellCastIntent,
        command: u64,
    ) {
        use std::fmt::Write as _;

        let mut detail = format!(
            "conjure_cooldown command={command} cast_index={} started_at_us={}",
            intent.spell,
            self.started.get(),
        );
        for (key, expiry) in self.deadlines {
            if key.strip_prefix("spell:") == Some(spell.key.as_str()) {
                let _ = write!(detail, " spell_expires_at_us={expiry}");
            } else if let Some(group) = key.strip_prefix("group:")
                && spell.groups.iter().any(|current| current.key == group)
            {
                let _ = write!(detail, " {group}_expires_at_us={expiry}");
            }
        }
        let trace = self
            .trace
            .map(oteryn_gameplay_dispatch_core::gameplay_transport::format_connection_trace);
        let mut line = oteryn_error_codes::Line::new(
            oteryn_error_codes::Level::Warn,
            "gameplay_transport",
            "transport_diagnostic",
        )
        .detail(&detail);
        if let Some(trace) = trace.as_deref() {
            line = line.trace(trace);
        }
        emit("oteryn-game-server", &line);
    }
}

pub fn nonce(
    tag: &[u8],
    actor: ExactActorRef,
    session: GameSessionId,
    command: u64,
    extra: &[u8],
) -> [u8; 16] {
    let hash = Sha256::new()
        .chain_update(tag)
        .chain_update(actor.placement_identity())
        .chain_update(session.as_bytes())
        .chain_update(command.to_be_bytes())
        .chain_update(extra)
        .finalize();
    let mut result = [0; 16];
    result.copy_from_slice(&hash[..16]);
    result[6] = (result[6] & 15) | 0x70;
    result[8] = (result[8] & 63) | 0x80;
    result
}

/// Whether a cast of this spell takes or makes carried items: a conjure, or conjured food.
pub fn grants_items(spell: &SpellDefinition) -> bool {
    match &spell.execution {
        Execution::Conjure { .. } => true,
        Execution::NativeProfile(profile) => {
            profile.spell()["execution"]["native_behavior"]["key"] == "random_item_grant"
        }
        _ => false,
    }
}

/// The verdict refusal of a new grant; the guarded writer returns it only without a receipt.
pub const WORLD_ITEM_NEW_GRANT_REFUSED: &str = "current new grant access";

pub fn denied<T>() -> Result<T, OwnerCastRefusal> {
    Err(SpellCastDisposition::Rejected.into())
}

pub fn source_intent(intent: &SpellCastIntent) -> serde_json::Value {
    json!({"index":intent.spell.get(),"target":match intent.target{
        SpellTarget::None=>json!(["none"]),SpellTarget::AttackTarget=>json!(["attack"]),
        SpellTarget::SelfOrigin=>json!(["self_origin"]),SpellTarget::Position(p)=>json!(["position",p.x,p.y,p.floor])},"aim":intent.aim_at_target})
}

pub fn current_facts_match(
    attempt: &PreparedWorldItemCast,
    current: &OwnedCastFacts,
    reconnect: Option<
        &crate::durability::admission_journal::spell_reconnect::SpellReconnectTransition,
    >,
) -> bool {
    let mut expected = attempt.owned.binding().clone();
    let mut equipment = attempt.owned.equipment().clone();
    if current.binding().connection_generation != expected.connection_generation {
        let Ok(connection) =
            crate::foundation::ConnectionGeneration::new(current.binding().connection_generation)
        else {
            return false;
        };
        if !reconnect.is_some_and(|proof| {
            proof.matches(
                attempt.fence.connection_generation,
                connection,
                attempt.request.command,
                attempt.fence.character_id,
                attempt.fence.character_lease_generation,
                attempt.fence.runtime_scope,
                attempt.fence.scope_ownership_generation.get(),
            )
        }) {
            return false;
        }
        expected.connection_generation = current.binding().connection_generation;
    }
    if current.equipment().revision != equipment.revision {
        if equipment.revision.checked_add(1) != Some(current.equipment().revision) {
            return false;
        }
        let mut consumed = false;
        for operation in &attempt.request.operations {
            let SpellItemOperation::ConsumeInventory(item) = operation else {
                continue;
            };
            let InventoryCustody::Equipment {
                slot,
                equipment_revision,
            } = item.custody
            else {
                continue;
            };
            if equipment_revision != equipment.revision {
                return false;
            }
            let Some(index) = equipment.items.iter().position(|actual| {
                actual.slot == slot
                    && actual.item_instance_id == item.item_instance_id
                    && actual.state_revision == item.state_revision
                    && actual.quantity == item.quantity_before
                    && actual.definition == item.definition.definition
            }) else {
                return false;
            };
            if item.quantity_after == 0 {
                equipment.items.remove(index);
            } else {
                let Some(next) = item.state_revision.checked_add(1) else {
                    return false;
                };
                equipment.items[index].quantity = item.quantity_after;
                equipment.items[index].state_revision = next;
            }
            consumed = true;
        }
        if !consumed {
            return false;
        }
        equipment.revision = current.equipment().revision;
        expected.equipment_revision = equipment.revision;
    }
    let expected_build = if current.binding().character_revision == expected.character_revision {
        attempt.owned.durable_build()
    } else if expected.character_revision.checked_add(1)
        == Some(current.binding().character_revision)
    {
        let Some(training) = attempt.training.request() else {
            return false;
        };
        expected.character_revision = current.binding().character_revision;
        equipment.character_revision = expected.character_revision;
        &training.after
    } else {
        return false;
    };
    current.binding() == &expected
        && current.equipment() == &equipment
        && current.durable_build() == expected_build
}

pub fn item_properties(item: &QualifiedItemDefinition) -> item_rules::ItemProperties {
    item_rules::ItemProperties {
        movable: item.movable,
        stack_maximum: item.stack_maximum,
        container_capacity: item.container_capacity,
        inventory_destination: item.inventory_destination,
        ground_destination: item.ground_destination,
    }
}

/// Exact Item definitions are resolved from activated explicit bindings. A
/// candidate numeric identifier never becomes a durable identity in this reader.
pub fn resolve_item(
    content: &NativeGameplayState,
    key: &str,
    revision: &str,
) -> Result<QualifiedItemDefinition, SpellCastDisposition> {
    let policy = content
        .item_policy(key, revision)
        .ok_or(SpellCastDisposition::NotAvailable)?;
    let mut item = QualifiedItemDefinition::from_native_policy(policy)
        .map_err(|_| SpellCastDisposition::NotAvailable)?;
    item.decay = item_rules::resolve_decay(&policy.record().semantics.temporal, |target| {
        let target_policy = content
            .item_policy(&target.key, &target.revision)
            .ok_or(item_rules::PlanRejected)?;
        let target = QualifiedItemDefinition::from_native_policy(target_policy)
            .map_err(|_| item_rules::PlanRejected)?;
        let properties = item_properties(&target);
        Ok((target.definition, properties))
    })
    .map_err(|_| SpellCastDisposition::NotAvailable)?
    .map(|(duration_millis, target)| QualifiedItemDecay {
        duration_millis,
        target,
    });
    if !item_rules::grant_allowed(item_properties(&item)) {
        return Err(SpellCastDisposition::NotAvailable);
    }
    crate::durability::native_world_items::qualify_source_item_chain(content, item)
        .map_err(|_| SpellCastDisposition::NotAvailable)
}

#[allow(clippy::too_many_arguments)]
pub async fn prepare_item_grant(
    reads: &mut GrantReads<'_, '_>,
    authority: &items::SpellItemAuthority,
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    objects: &crate::world_runtime::LocalObjectRuntime,
    content: &NativeGameplayState,
    owned: OwnedCastFacts,
    spell: &SpellDefinition,
    intent: SpellCastIntent,
    fence: CurrentCharacterGameplayFence,
    command: CommandRef,
    now: SemanticTimeMicros,
    draw: &mut (dyn FnMut(i64, i64) -> i64 + Send),
) -> Result<PreparedWorldItemCast, OwnerCastRefusal> {
    let (food_profile, conjure) = item_rules::source_profiles(
        spell,
        intent.target != SpellTarget::None,
        intent.aim_at_target,
    )
    .map_err(|_| SpellCastDisposition::Rejected)?;
    let b = owned.binding();
    let actor = b.actor;
    let session = command.game_session_id();
    if b.session != session
        || b.content_digest != content.source_digest()
        || authority.command() != command
        || authority.character_id_bytes() != b.character
        || authority.compatible_content_digest() != content.source_digest()
    {
        return denied();
    }
    let before = states
        .get(runtime, actor, session)
        .ok_or(SpellCastDisposition::Rejected)?
        .clone();
    let position = runtime
        .read_actor_position(actor)
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let p = position.position();
    let ground = SpellGroundTarget::for_native_tile_read(room, runtime, p)
        .map_err(|_| SpellCastDisposition::NotAvailable)?;
    let in_protection_zone = reads
        .in_protection_zone(authority, room, runtime, objects, p)
        .await?;
    let caster = owned
        .caster(&before, spell, content, HarmonyMultiplier::ONE, now.get())
        .map_err(|_| SpellCastDisposition::NotAvailable)?;
    let operational = OperationalCastFacts {
        caster_position: crate::spell::chain::TilePosition {
            x: p.x,
            y: p.y,
            floor: p.floor,
        },
        target_position: None,
        target: None,
        line_of_sight_clear: None,
        direction_available: position.facing().is_some(),
        wheel_unlocked: None,
        in_protection_zone,
        target_tile_solid: None,
        target_tile_creature: None,
    };
    let empty = serde_json::Value::Null;
    let parameters = food_profile
        .map(|p| &p.spell()["execution"]["native_behavior"]["parameters"])
        .unwrap_or(&empty);
    let refs = item_rules::grant_references(food_profile.is_some(), parameters, conjure)
        .map_err(|_| SpellCastDisposition::Rejected)?;
    // Qualify every possible grant before any draw or staged payment.
    let mut definitions = std::collections::BTreeMap::new();
    for item in &refs {
        definitions.insert(
            (item.key.clone(), item.revision.clone()),
            resolve_item(content, &item.key, &item.revision)?,
        );
    }
    let reagent = conjure
        .and_then(|c| c.reagent.as_ref())
        .map(|item| resolve_item(content, &item.key, &item.revision))
        .transpose()?;
    // Source Item2854 is the pinned actual backpack. Equipment slot3 is
    // Legs in the native owner and cannot stand in for main-bag custody.
    // The SQL owner independently compares the actual bag definition.
    let backpack_policy = content
        .item_policy_for_source_id(2854)
        .ok_or(SpellCastDisposition::NotAvailable)?;
    let backpack = QualifiedItemDefinition::from_native_policy(backpack_policy)
        .map_err(|_| SpellCastDisposition::NotAvailable)?;
    if !backpack.inventory_destination || backpack.container_capacity.is_none() {
        return denied();
    }
    let presentation_owner = states
        .presentations
        .as_mut()
        .ok_or(SpellCastDisposition::NotAvailable)?;
    presentation_owner
        .reserve_before_draw(runtime, 2)
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let training_occurrence = BuildOccurrence::from_bytes(nonce(
        b"oteryn:world-item-training:v1",
        actor,
        session,
        command.command_id().get(),
        &[],
    ))
    .map_err(|_| SpellCastDisposition::Rejected)?;
    let formula = content
        .training_formula()
        .ok_or(SpellCastDisposition::NotAvailable)?;
    let (paid, outputs, grants) = if food_profile.is_some() {
        let preview = prepare_native_owner_cast_with_caster(
            &before,
            spell,
            &operational,
            Facts::Food,
            now,
            &mut |minimum, _| minimum,
            &caster,
        )?;
        before
            .prepare_paid_training(
                &preview.next,
                &preview.anchor,
                formula,
                training_occurrence,
                now.get(),
            )
            .map_err(|_| SpellCastDisposition::Rejected)?;
        let paid = prepare_native_owner_cast_with_caster(
            &before,
            spell,
            &operational,
            Facts::Food,
            now,
            draw,
            &caster,
        )?;
        let Plan::Food {
            items: outputs,
            overflow: oteryn_gameplay_spell_rules::native_items::ItemGrantOverflow::DropOnCasterTile,
        } = paid.plan
        else {
            return denied();
        };
        let mut grants: Vec<(
            oteryn_gameplay_spell_rules::native_items::NativeItemRef,
            u32,
        )> = Vec::new();
        for output in &outputs {
            if let Some((_, quantity)) = grants.iter_mut().find(|(item, _)| item == output) {
                *quantity += 1;
            } else {
                grants.push((output.clone(), 1));
            }
        }
        (
            crate::spell::cast::PaidSourceSelfCast {
                next: paid.next,
                anchor: paid.anchor,
                ability_variant: None,
            },
            outputs,
            grants,
        )
    } else {
        let paid = crate::spell::cast::prepare_conjure_owner_cast_with_refusal(
            &before,
            spell,
            &operational,
            now,
            &caster,
        )?;
        let count = conjure.ok_or(SpellCastDisposition::Rejected)?.count;
        let result = refs.first().ok_or(SpellCastDisposition::Rejected)?.clone();
        before
            .prepare_paid_training(
                &paid.next,
                &paid.anchor,
                formula,
                training_occurrence,
                now.get(),
            )
            .map_err(|_| SpellCastDisposition::Rejected)?;
        (paid, vec![result.clone()], vec![(result, count)])
    };
    let placement = ground.placement(
        format!(
            "spell:{}:{}",
            command
                .game_session_id()
                .as_bytes()
                .iter()
                .map(|v| format!("{v:02x}"))
                .collect::<String>(),
            command.command_id().get()
        )
        .into_bytes(),
    );
    let mut operations = Vec::new();
    reads.open(&backpack, &placement)?;
    if let Some(reagent) = reagent {
        let source = reads.reagent(authority, &reagent, &placement).await?;
        operations.push(SpellItemOperation::ConsumeInventory(source));
    }
    for (output, quantity) in grants {
        let definition = definitions
            .get(&(output.key.clone(), output.revision.clone()))
            .ok_or(SpellCastDisposition::NotAvailable)?;
        let (merged, mut remaining) = reads
            .merges(authority, definition, quantity, &backpack, &placement)
            .await?;
        operations.extend(merged.into_iter().map(SpellItemOperation::MergeInventory));
        while remaining > 0 {
            let amount = remaining.min(definition.stack_maximum);
            let item_instance_id = nonce(
                b"oteryn:world-item-output:v1",
                actor,
                session,
                command.command_id().get(),
                &(operations.len() as u64).to_be_bytes(),
            );
            reads.mint(item_instance_id, definition, amount)?;
            operations.push(SpellItemOperation::MintInventory {
                item_instance_id,
                definition: definition.clone(),
                quantity: amount,
                backpack: backpack.clone(),
                overflow_placement: placement.clone(),
                // Random food explicitly permits a tile fallback. Conjuring must
                // fit the entire grant in inventory or roll back its payment.
                allow_ground_overflow: food_profile.is_some() && reads.reaches_the_ground(),
            });
            remaining -= amount;
        }
    }
    let occurrence_bytes = nonce(
        b"oteryn:world-item-occurrence:v1",
        actor,
        session,
        command.command_id().get(),
        &[],
    );
    let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let revision = RevisionSet::new(
        "ruleset:spell-native-r20",
        &format!("content:{}", hex(&content.source_digest())),
        "world:spell-pve-candidate-r21",
        "formula:spell-p2-r20",
        "simulation:v1",
    )
    .map_err(|_| SpellCastDisposition::Rejected)?;
    let occurrence =
        AbilityOccurrence::new(&format!("world-item:{}", hex(&occurrence_bytes)), revision)
            .map_err(|_| SpellCastDisposition::Rejected)?;
    let mut batch=OwnerCombatBatch{caster:actor,attacker:crate::foundation::CharacterId::decode(&b.character)
        .map_err(|_|SpellCastDisposition::Rejected)?,current_lease_generation:b.lease_generation,
        command,occurrence:occurrence.into(),anchor:Some(paid.anchor.clone()),now_us:Some(now),now_ms:now.get()/1000,effects:Vec::new(),deferred:None,
        binding:serde_json::to_vec(&json!({"intent":source_intent(&intent),"spell":format!("{spell:?}"),
            "outputs":outputs.iter().map(|i|json!({"key":i.key,"revision":i.revision})).collect::<Vec<_>>(),
            "item_operations":format!("{operations:?}"),"before":format!("{before:?}"),
            "paid":format!("{:?}",paid.next),"owned":format!("{owned:?}")})).map_err(|_|SpellCastDisposition::Rejected)?};
    let effect = if food_profile.is_some() {
        parameters["effect_asset_binding"]
            .as_str()
            .map(str::to_owned)
    } else {
        conjure.and_then(|c| c.effect_asset_binding.clone())
    };
    let mut cues = Vec::new();
    if let Some(binding) = effect {
        cues.push(crate::spell::spell_presentations::LocatedCueRequest {
            binding,
            target: crate::spell::spell_presentations::CueTarget::Actor(actor),
        });
    }
    if let Some(binding) = spell
        .authored
        .as_ref()
        .and_then(|s| s.header.presentation.as_ref())
        .and_then(|p| p.cast_cue.clone())
    {
        cues.push(crate::spell::spell_presentations::LocatedCueRequest {
            binding,
            target: crate::spell::spell_presentations::CueTarget::Actor(actor),
        });
    }
    let presentation = states
        .presentations
        .as_mut()
        .ok_or(SpellCastDisposition::Rejected)?
        .prepare_source_definition(runtime, content, intent.spell, spell, &mut batch, cues)
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let training = before
        .prepare_paid_training(
            &paid.next,
            &paid.anchor,
            formula,
            training_occurrence,
            now.get(),
        )
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let identity = &spell
        .authored
        .as_ref()
        .ok_or(SpellCastDisposition::Rejected)?
        .header
        .identity;
    let request = SpellItemTransactionRequest {
        swing_ordinal: None,
        command,
        spell: crate::durability::item_mint::TypedDefinitionRef {
            family: "Spell".into(),
            production_key: identity.key.clone(),
            revision_ref: identity.revision.clone(),
        },
        catalog_digest: content.source_digest(),
        transaction_id: nonce(
            b"oteryn:world-item-source:v1",
            actor,
            session,
            command.command_id().get(),
            &[],
        ),
        event_id: nonce(
            b"oteryn:world-item-event:v1",
            actor,
            session,
            command.command_id().get(),
            &batch.binding,
        ),
        cost: crate::spell::companion_lifecycle::familiar_cost_binding(
            &before,
            &paid.next,
            &paid.anchor,
        )
        .map_err(|_| SpellCastDisposition::Rejected)?,
        caster_origin: Some(SourceCasterOrigin {
            actor,
            character_lease_generation: b.lease_generation,
        }),
        operations,
        companion: None,
        direct_companion: None,
    };
    // Allocate and validate the complete physical successor before the source
    // transaction commits. Training rebinding uses an already staged allocation.
    let physical = runtime
        .stage_spell_batch(&batch)
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let player = stage_player_batch(runtime, states, &batch, Some(paid.next.clone()))
        .map_err(|_| SpellCastDisposition::Rejected)?;
    Ok(PreparedWorldItemCast {
        actor,
        session,
        intent,
        fence,
        before,
        paid: paid.next,
        position,
        owned,
        batch,
        request,
        training,
        physical,
        player,
        presentation,
        connection_trace: oteryn_gameplay_dispatch_core::gameplay_transport::connection::diagnostic_connection_trace(),
    })
}

/// Moves a parked world-item attempt into its caster's marker for the resolution (§1.6).
pub fn restore_parked_world_items(
    states: &mut ChannelSpellStates,
    attempt: PreparedWorldItemCast,
) -> ParkedMarker {
    let (actor, session, intent, command) = (
        attempt.actor,
        attempt.session,
        attempt.intent,
        attempt.batch.command,
    );
    oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::PendingSpellMarker::restore(
        &mut states.pending_world_items,
        actor,
        session,
        command,
        intent,
        attempt,
    );
    ParkedMarker {
        kind: ParkedMarkerKind::WorldItem,
        actor,
        session,
    }
}

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    /// Background recovery consumes only the privately retained original
    /// occurrence. It cannot allocate a new grant when no pending source exists.
    /// The lane comes first, so an attempt parked in `unresolved` is resolved before the marker
    /// is read.
    pub async fn reconcile_pending_world_items<
        A: crate::gameplay_transport::spell_access_facts::CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        access: &A,
    ) -> NativeCastDispatch {
        let Some(mut permit) = self.host.optional_spell_lane_permit().await else {
            return NativeCastDispatch::Pending;
        };
        let original = {
            let states = self.states.spell_states.lock().await;
            states
                .pending_world_items
                .iter()
                .find(|p| p.is_for(actor, session))
                .map(|p| (p.intent, p.command.command_id().get()))
        };
        let Some((intent, command)) = original else {
            return NativeCastDispatch::NotApplicable;
        };
        self.host
            .cast_world_items_inner(
                actor,
                session,
                command,
                &intent,
                access,
                true,
                Some(&mut permit),
            )
            .await
    }

    /// Only this Item lane returns NotApplicable. A missing wire Item-instance
    /// handle remains unavailable; it is never supplied by target position.
    pub async fn cast_world_items<
        A: crate::gameplay_transport::spell_access_facts::CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &SpellCastIntent,
        access: &A,
    ) -> NativeCastDispatch {
        self.host
            .cast_world_items_inner(actor, session, command_id, intent, access, false, None)
            .await
    }
}
