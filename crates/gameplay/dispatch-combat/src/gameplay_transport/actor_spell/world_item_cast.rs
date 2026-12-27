//! Mirror of `gameplay_transport::actor_spell::world_item_cast` in `oteryn-gameplay-dispatch`.

use crate::ability::{AbilityOccurrence, RevisionSet};
use crate::content::QualifiedNativeEntryRoom;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::DurabilityError;
use crate::durability::character_build::BuildCommitOutcome;
use crate::durability::character_build::BuildOccurrence;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::spell_item_transaction as items;
use crate::durability::spell_items_abi::SpellItemTransactionOutcome;
use crate::durability::spell_items_abi::{
    InventoryCustody, QualifiedItemDecay, QualifiedItemDefinition, SourceCasterOrigin,
    SpellGroundTarget, SpellItemOperation, SpellItemTransactionRequest,
};
use crate::durability::spell_owner_commit::{SpellLanePermit, SpellWriterPass};
use crate::foundation::{ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId};
use crate::gameplay_transport::actor_spell::native_combat_cast::NativeCastDispatch;
use crate::gameplay_transport::actor_spell::native_combat_cast::{
    CastCaller, UnresolvedSpellCommit, is_cast_contention, still_owns_cast,
};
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
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::SpellCastOutcome;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::owner_commit::{
    check_committed_owner_batch, install_owner_batch,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::world_item_cast::PreparedWorldItemCast;
use oteryn_gameplay_spell_rules::dispatch_plans::world_item_cast as item_rules;
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellCastIntent, SpellTarget};
use oteryn_simulation_determinism::SemanticTimeMicros;
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::sync::MutexGuard;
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
        .item_policy_for_source_id(CAST_BACKPACK.source_id)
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
        self.cast_world_items_inner(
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
        self.cast_world_items_inner(actor, session, command_id, intent, access, false, None)
            .await
    }
}

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    #[allow(
        clippy::too_many_arguments,
        reason = "the lane is the caller's when it resolves a parked attempt"
    )]
    pub async fn cast_world_items_inner<
        A: crate::gameplay_transport::spell_access_facts::CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &SpellCastIntent,
        access: &A,
        reconcile_only: bool,
        lane: Option<&mut SpellLanePermit>,
    ) -> NativeCastDispatch {
        use crate::foundation::CommandId;
        use crate::gameplay_transport::spell_access_facts::qualify_owned_cast_read;
        use crate::gameplay_transport::spell_access_facts::read_owned_cast_facts_in_transaction;
        let Some((spell, active_spell)) = self.spells.source_indexed(intent.spell) else {
            return NativeCastDispatch::NotApplicable;
        };
        let key = match &spell.execution {
            Execution::Conjure { .. } => "conjure",
            Execution::NativeProfile(profile) => {
                profile.spell()["execution"]["native_behavior"]["key"]
                    .as_str()
                    .unwrap_or("")
            }
            _ => return NativeCastDispatch::NotApplicable,
        };
        if !matches!(key, "random_item_grant" | "conjure" | "tile_item_operation") {
            return NativeCastDispatch::NotApplicable;
        }
        let rejected = || NativeCastDispatch::Outcome(SpellCastOutcome::rejected());
        if !active_spell || command_id == 0 {
            return rejected();
        }
        // Rune V1 supplies no exact ItemInstance/generation/slot handle. Refuse
        // rather than inventing a charge donor, corpse or Chameleon target.
        if !matches!(key, "random_item_grant" | "conjure") {
            return NativeCastDispatch::Outcome(SpellCastOutcome {
                refusal_detail: None,
                disposition: SpellCastDisposition::NotAvailable,
                vitals: None,
            });
        }
        let Some(active) = self.active_generation else {
            return rejected();
        };
        let Some(content) = active.native_gameplay() else {
            return rejected();
        };
        if self.host.rooms().gate_world_item_cast().is_none() {
            return rejected();
        }
        let caller = if reconcile_only {
            CastCaller::Reconcile
        } else {
            CastCaller::Foreground
        };
        let Ok(command) = CommandId::new(command_id).map(|id| CommandRef::new(session, id)) else {
            return rejected();
        };
        // Like a native cast, a fresh cast waits for its holder turn before it takes the lane.
        let waits = caller == CastCaller::Foreground && lane.is_none();
        let fence = match self.read_cast_fence_in_turn(session, waits).await {
            Ok(Some(fence)) => fence,
            Ok(None) => return rejected(),
            Err(error) => {
                return self
                    .settle_unreached_cast(caller, "item_fence", &error, actor, command, content)
                    .await;
            }
        };
        let character = fence.character_id;
        // Lock order (§1.2): the lane before any Channel guard.
        let mut acquired;
        let permit = match lane {
            Some(permit) => permit,
            None => {
                acquired = match self.host.cast_spell_lane_permit().await {
                    Ok(permit) => permit,
                    Err(error) => {
                        return self
                            .settle_unreached_cast(
                                caller,
                                "item_lane",
                                &error.into(),
                                actor,
                                command,
                                content,
                            )
                            .await;
                    }
                };
                &mut acquired
            }
        };
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if runtime.player_control_facts(actor, session).is_err()
            || runtime.owner_fence().is_err()
            || runtime.content_pin().server_artifact_digest() != content.source_digest()
        {
            return rejected();
        }
        let Ok(attacker) = crate::foundation::CharacterId::decode(character.as_bytes()) else {
            return rejected();
        };
        match crate::gameplay_transport::actor_spell::native_combat_cast::replay(
            &mut runtime,
            &mut states,
            actor,
            attacker,
            fence.character_lease_generation,
            command,
            intent,
        ) {
            Ok(Some(_)) => {
                return NativeCastDispatch::Outcome(SpellCastOutcome {
                    refusal_detail: None,
                    disposition: SpellCastDisposition::Cast,
                    vitals: crate::gameplay_transport::actor_spell::observe_vitals(
                        &runtime, &states, actor, session,
                    ),
                });
            }
            Ok(None) => {}
            Err(_) => return rejected(),
        }
        // The marker (§1.4) stays for the whole pass; the pass holds the attempt itself.
        let retained = match states
            .pending_world_items
            .iter_mut()
            .find(|p| p.is_for(actor, session))
        {
            Some(marker) => {
                if marker.intent != *intent || marker.command != command {
                    return caller.keep_pending("item_marker", "other_original");
                }
                match marker.attempt.take() {
                    Some(attempt) => Some(attempt),
                    // The lane is held and holds nothing, so no pass or parked record owns it.
                    None => return caller.keep_pending("item_marker", "original_absent"),
                }
            }
            None => {
                if reconcile_only {
                    return NativeCastDispatch::NotApplicable;
                }
                if states.pending_world_items.try_reserve(1).is_err() {
                    return rejected();
                }
                states.pending_world_items.push(oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::PendingSpellMarker {
                    actor,
                    session,
                    command,
                    intent: *intent,
                    attempt: None,
                });
                None
            }
        };
        let intent = *intent;
        // A cancelled pass parks what it holds, so the marker is always settled (§1.6).
        let writer = SpellWriterPass::new(
            permit,
            retained,
            crate::gameplay_transport::actor_spell::native_combat_cast::UnresolvedSpellCommit::park_world_item,
            crate::gameplay_transport::actor_spell::native_combat_cast::UnresolvedSpellCommit::park_vacant(
                crate::gameplay_transport::actor_spell::native_combat_cast::ParkedMarkerKind::WorldItem,
                actor,
                session,
            ),
        );
        #[cfg(any(test, feature = "test-support"))]
        let _ = crate::gameplay_transport::actor_spell::native_combat_cast::CAST_OWNER_LOCK_WAIT
            .try_with(|notify| notify.notify_one());
        let objects = self.door.lock().await;
        let checkout = match self.root.checkout_semantic_pass().checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(pass) => Ok(pass),
            crate::durability::CheckoutOutcome::Busy(busy) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::flag_busy(busy);
                Err(true)
            }
            crate::durability::CheckoutOutcome::Failed(error) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::report_checkout_failure(&error);
                Err(is_cast_contention(&error.into()))
            }
        };
        let pass = match checkout {
            Ok(pass) => pass,
            Err(contended) => {
                drop(objects);
                let (leftover, parked) = writer.finish();
                let unstarted = leftover.is_none() && !parked;
                oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::PendingSpellMarker::settle(
                    &mut states.pending_world_items,
                    actor,
                    session,
                    command,
                    intent,
                    leftover,
                    parked,
                );
                if caller == CastCaller::Foreground
                    && contended
                    && unstarted
                    && still_owns_cast(&runtime, &states, actor, session, attacker, &fence)
                {
                    return rejected();
                }
                return caller.keep_pending("item_checkout", "original_unsettled");
            }
        };
        // The descriptor is outside the bounded callback before any committing
        // await. Deadline cancellation cannot discard the original occurrence:
        // before the commit window it stays in the context, after it the window
        // parks it in the lane.
        // §1.5: the caster's rows are read without the Channel guards; the guarded span takes them
        // again and proves the owner.
        drop(objects);
        drop(states);
        drop(runtime);
        let guards: Option<(
            MutexGuard<'_, ChannelRuntimeV1>,
            MutexGuard<'_, ChannelSpellStates>,
            MutexGuard<'_, crate::world_runtime::LocalObjectRuntime>,
        )> = None;
        let mut context = (self, access, writer, guards, None);
        let result=pass.run_with_context(&mut context,move|holder,deadline,ctx|Box::pin(async move{
            let (owner,access,writer,guards,cooldown)=ctx;
            let owner=*owner;
            let (permit,pending)=writer.parts();
            let active=owner.active_generation.ok_or(DurabilityError::Unavailable)?;
            let content=active.native_gameplay().ok_or(DurabilityError::Unavailable)?;
            let room=owner.host.rooms().gate_world_item_cast().ok_or(DurabilityError::Unavailable)?;
            let spell=owner.spells.indexed(intent.spell).ok_or(DurabilityError::Unavailable)?;
            let item_fence=CurrentCharacterItemFence{character_id:fence.character_id,game_session_id:session,
                connection_generation:fence.connection_generation,character_lease_generation:fence.character_lease_generation,
                runtime_scope:fence.runtime_scope,scope_ownership_generation:fence.scope_ownership_generation};
            let mut tx=items::begin_spell_owner_transaction(holder,deadline).await?;
            let authority=items::assert_spell_item_authority_in_transaction(&mut tx,permit,owner.root,owner.character,
                owner.holder,&item_fence,command,content.source_digest()).await.map_err(|_|DurabilityError::Unavailable)?;
            let read=read_owned_cast_facts_in_transaction(&mut tx,owner.root,owner.character,owner.holder,&item_fence,
                command,active).await.map_err(|_|DurabilityError::Unavailable)?;
            let has_attacked_creature=if spell.aggressive && spell.range_tiles.is_some_and(|range| range > 0) {
                owner.states.attack.lock().await.combat_state(actor,session,owner.host.owner_now()).target.is_some()
            } else { false };
            let skull_allows=crate::gameplay_transport::pvp_live::skull_allows_spell(
                &mut tx,&authority,spell,has_attacked_creature).await;
            let mute_end=if pending.is_none() {
                owner.root.spell_staff_mute_end_in_transaction(&mut tx,&authority).await?
            } else { 0 };
            let original_fence=pending.as_ref().map_or(fence,|attempt|attempt.fence);
            let reconnect=crate::durability::admission_journal::spell_reconnect::prove_pending_spell_reconnect(
                &mut tx,&authority,&original_fence,&item_fence).await?;
            let (runtime,states,objects)=owner.host.lock_spell_cast_owners(true).await;
            let objects=objects.ok_or(DurabilityError::Unavailable)?;
            if !runtime.owner_fence().is_ok_and(|scope|scope.is_current_for_scope(
                item_fence.runtime_scope,item_fence.scope_ownership_generation))
                || runtime.player_control_facts(actor,session).is_err()
                || runtime.content_pin().server_artifact_digest()!=content.source_digest() {
                return Err(DurabilityError::Unavailable);
            }
            *guards=Some((runtime,states,objects));
            // S (§1.1): the guarded span, through the staged installation and the verdict.
            let verdict={
                let (runtime,states,objects)=match guards.as_mut(){
                    Some((runtime,states,objects))=>(&mut **runtime,&mut **states,&**objects),
                    None=>return Err(DurabilityError::Unavailable),
                };
                let state=states.get(runtime,actor,session).ok_or(DurabilityError::Unavailable)?;
                // The cast and its access snapshot share one preparation time. An access
                // read crossing expiry cannot admit a command that was still cooling.
                let now=owner.host.owner_now();
                let owned=qualify_owned_cast_read(&read,command,&item_fence,runtime,actor,state,active,
                    *access,now.get()).map_err(|_|DurabilityError::Unavailable)?;
                // The caster may have died, been muted or been gated while its rows were read.
                let skull_allows=skull_allows && !(pending.is_none() && (states.is_dead(actor)
                    || crate::gameplay_transport::actor_spell::fresh_cast_stopped(owner,runtime,states,(actor,session),&intent,mute_end,now)));
                if pending.is_none(){
                    if !skull_allows {
                        Box::pin(crate::gameplay_transport::actor_spell::native_combat_cast::refusal_on_live_transaction(&mut tx)).await?;
                        return Ok(NativeCastDispatch::Outcome(SpellCastOutcome::rejected()));
                    }
                    let decision=oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(nonce(
                        b"oteryn:world-item-draw:v1",actor,session,command_id,&[]));
                    let stream=oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes(content.source_digest());
                    let mut ordinal=0_u64;let mut invalid_draw=false;
                    let mut draw=|minimum,maximum|{
                        let sample=oteryn_simulation_determinism::deterministic_decision_u64(&stream,decision,
                            "spell.cast.draw",ordinal);
                        let next=ordinal.checked_add(1);
                        match (sample,next){
                            (Ok(sample),Some(next))=>{ordinal=next;crate::spell::uniform_draw(sample,minimum,maximum)},
                            _=>{invalid_draw=true;minimum},
                        }
                    };
                    let prepared=match prepare_item_grant(&mut GrantReads::Stored(&mut tx),&authority,runtime,states,room,objects,content,owned.clone(),
                        spell,intent,fence,command,now,&mut draw).await{
                        Ok(p)=>p,
                        Err(refusal)=>return Ok(NativeCastDispatch::Outcome(SpellCastOutcome {
                            refusal_detail: refusal.detail,
                            disposition: refusal.disposition,
                            vitals: None,
                        })),
                    };
                    if invalid_draw{return Err(DurabilityError::Unavailable);}
                    *pending=Some(prepared);
                }
                let attempt=pending.as_mut().ok_or(DurabilityError::Unavailable)?;
                if states.get(runtime,actor,session)!=Some(&attempt.before)
                    || runtime.read_actor_position(actor).map_err(|_|DurabilityError::Unavailable)?!=attempt.position
                    || !current_facts_match(attempt,&owned,reconnect.as_ref())
                    || attempt.fence.character_lease_generation!=fence.character_lease_generation {
                    return Err(DurabilityError::Unavailable);
                }
                states.presentations.as_mut().ok_or(DurabilityError::Unavailable)?
                    .hold_prepared_before_sql(runtime,&attempt.presentation,&attempt.batch)
                    .map_err(|_|DurabilityError::Unavailable)?;
                states.presentations.as_ref().ok_or(DurabilityError::Unavailable)?
                    .validate_prepared(runtime,&attempt.presentation,&attempt.batch)
                    .map_err(|_|DurabilityError::Unavailable)?;
                attempt.player.validate_current(runtime,states).map_err(|_|DurabilityError::Unavailable)?;
                runtime.reserve_spell_batch(&mut attempt.physical).map_err(|_|DurabilityError::Unavailable)?;
                if skull_allows {
                    owned.check_current_access(spell,owner.host.owner_now().get())
                        .map_err(|_|items::SpellItemError::Rejected(WORLD_ITEM_NEW_GRANT_REFUSED))
                } else {
                    Err(items::SpellItemError::Rejected(WORLD_ITEM_NEW_GRANT_REFUSED))
                }
            };
            // Release after S: the COMMIT and the post-commit transaction hold only the lane.
            *guards=None;
            if !skull_allows {
                // The skull read folds a failed statement into its refusal.
                Box::pin(crate::gameplay_transport::actor_spell::native_combat_cast::refusal_on_live_transaction(&mut tx)).await?;
            }
            let attempt=pending.as_ref().ok_or(DurabilityError::Unavailable)?;
            let outcome=match items::apply_spell_items_in_transaction_guarded(&mut tx,&authority,&attempt.request,verdict,&crate::gameplay_transport::world_required_field_guard::player_origin(&owner.required_capabilities)).await{
                Ok(outcome)=>outcome,
                Err(items::SpellItemError::Rejected(WORLD_ITEM_NEW_GRANT_REFUSED
                    | "no equipped main backpack" | "backpack capacity exceeded")
                    | items::SpellItemError::FieldCapabilityRefused)=>{
                    // The writer holds the exact-command lock and found no historical receipt.
                    // Only a successful rollback proves this attempt cannot later COMMIT.
                    tx.rollback().await.map_err(|_|DurabilityError::Unavailable)?;
                    let mut runtime=owner.runtime.lock().await;
                    let mut states=owner.states.spell_states.lock().await;
                    if attempt.physical.will_apply(){
                        runtime.release_definitely_uncommitted_spell_batch(&attempt.physical)
                            .map_err(|_|DurabilityError::Unavailable)?;
                    }
                    states.presentations.as_mut().ok_or(DurabilityError::Unavailable)?
                        .release_definitely_uncommitted(&attempt.presentation);
                    *pending=None;
                    return Ok(NativeCastDispatch::Outcome(SpellCastOutcome{refusal_detail: None,disposition:SpellCastDisposition::Rejected,
                        vitals:super::observe_vitals(&runtime,&states,actor,session)}));
                }
                Err(_)=>return Err(DurabilityError::Unavailable),
            };
            let historical=matches!(outcome,SpellItemTransactionOutcome::AlreadyCommitted(_));
            let attempt=pending.take().ok_or(DurabilityError::Unavailable)?;
            let mut window=permit.open_commit_window(attempt,UnresolvedSpellCommit::park_world_item);
            // A historical outcome is marked before any fallible follow-up, so each later
            // failure parks the attempt and keeps the lane fenced.
            if historical{window.mark_already_committed();}
            let training=async{
                let attempt=window.attempt();
                let formula=content.training_formula().ok_or(DurabilityError::Unavailable)?;
                Ok::<_,DurabilityError>(match attempt.training.request(){
                    Some(request)=>Some(crate::durability::character_build::prepare_character_build_in_transaction(
                        owner.root,&mut tx,owner.character,owner.holder,attempt.fence,request.clone(),formula)
                        .await.map_err(|_|DurabilityError::Unavailable)?),None=>None,
                })
            }.await;
            let training=match training{
                Ok(training)=>training,
                Err(error)=>{
                    if !historical && let Ok(attempt)=window.reclaim_uncommitted(){*pending=Some(attempt);}
                    return Err(error);
                },
            };
            let committed=match outcome{
                SpellItemTransactionOutcome::Applied(descriptor)=>{
                    match items::stage_spell_owner_commit(&mut tx,&authority,descriptor,None,None,deadline).await{
                        Ok(staged)=>crate::durability::spell_owner_commit::commit_spell_owner_transaction(tx,staged,&mut window).await,
                        Err(_)=>Err(DurabilityError::Unavailable),
                    }
                },
                SpellItemTransactionOutcome::AlreadyCommitted(descriptor)=>{
                    let proof=items::reconcile_spell_owner_commit_in_transaction(&mut tx,&authority,descriptor,None)
                        .await.map_err(|_|DurabilityError::Unavailable);drop(tx);proof
                },
            };
            let proof=match committed{
                Ok(proof)=>proof,
                Err(error)=>{
                    // Proven uncommitted: the attempt goes back to the marker. Otherwise the
                    // window parks it.
                    if let Ok(attempt)=window.reclaim_uncommitted(){*pending=Some(attempt);}
                    return Err(error);
                },
            };
            // From here every early return parks the attempt through the window's Drop.
            let training=training.map(|p|p.after_commit(&proof)).transpose().map_err(|_|DurabilityError::InvalidStoredState)?;
            let receipt=training.as_ref().map(|r|match r{BuildCommitOutcome::Committed(r)|BuildCommitOutcome::AlreadyCommitted(r)=>r});
            let mut runtime=owner.runtime.lock().await;
            let mut states=owner.states.spell_states.lock().await;
            // Phase 1: every fallible check borrows the attempt; nothing moves.
            let checked={
                let attempt=window.attempt();
                let anchor=attempt.batch.anchor.as_ref().ok_or(DurabilityError::InvalidStoredState)?;
                attempt.training.check_install(&attempt.before,&attempt.paid,anchor,receipt)
                    .map_err(|_|DurabilityError::InvalidStoredState)?;
                let preview=attempt.training.qualified_preview(&attempt.paid).map_err(|_|DurabilityError::InvalidStoredState)?;
                attempt.player.check_rebind_training(&runtime,&states,&preview).map_err(|_|DurabilityError::InvalidStoredState)?;
                let checked=check_committed_owner_batch(&runtime,&states,&attempt.physical,Some(&attempt.player))
                    .map_err(|_|DurabilityError::InvalidStoredState)?;
                if states.presentations.is_none(){return Err(DurabilityError::InvalidStoredState);}
                checked
            };
            // Keep the fight update in the same owner turn as the grant. Await the
            // attack owner while cancellation can still park the committed attempt.
            let mut attack=if spell.aggressive {
                let mut attack=owner.states.attack.lock().await;
                attack.prepare_shared_experience_record(&runtime,actor,session);
                Some(attack)
            } else { None };
            // Phase 2: no awaited work, allocation, new random draw or fallible branch.
            let mut attempt=window.install();
            attempt.training.install_into(&mut attempt.paid);
            attempt.player.install_rebind_training(attempt.paid);
            let receipt=install_owner_batch(&mut runtime,&mut states,attempt.physical,Some(attempt.player),checked);
            if receipt.applied {
                states.analyser.supplies(attempt.actor, attempt.session, &attempt.request.operations);
                // Let the live inventory projection reread the applied grant and any reagent debit.
                owner.states.tutorial_sessions.inventory_changed(attempt.session);
                if let (Some(attack),Some(at))=(&mut attack,attempt.batch.now_us) {
                    attack.record_aggressive_spell(&runtime,attempt.actor,attempt.session,at);
                }
            }
            if receipt.applied && let Some(presentations)=states.presentations.as_mut(){
                presentations.install_preflighted(
                    attempt.presentation,
                    &receipt,
                    oteryn_protocol_oteryn::damage_element::DamageElement::Physical,
                );
            }
            if receipt.applied && key=="conjure"
                && let (Some(started),Some(anchor))=(attempt.batch.now_us,attempt.batch.anchor){
                *cooldown=Some(CommittedConjureCooldown{
                    started,deadlines:anchor.cooldown_deadlines,trace:attempt.connection_trace,
                });
            }
            Ok(NativeCastDispatch::Outcome(SpellCastOutcome{refusal_detail: None,disposition:SpellCastDisposition::Cast,
                vitals:super::observe_vitals(&runtime,&states,actor,session)}))
        })).await;
        let (_, _, writer, guards, cooldown) = context;
        drop(guards);
        let mut states = self.states.spell_states.lock().await;
        let (leftover, parked) = writer.finish();
        oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::PendingSpellMarker::settle(
            &mut states.pending_world_items,
            actor,
            session,
            command,
            intent,
            leftover,
            parked,
        );
        drop(states);
        if let Some(cooldown) = cooldown {
            cooldown.emit(self.emit, spell, intent, command_id);
        }
        match result {
            Ok(result) => result,
            Err(error) => caller.keep_pending(
                "item_pass",
                oteryn_gameplay_dispatch_core::gameplay_transport::durability_error_token(&error),
            ),
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CastBackpack {
    pub source_id: u32,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static CAST_BACKPACK: std::sync::LazyLock<CastBackpack> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/items/cast-backpack.json"
    ))
    .expect("invalid cast-backpack content")
});

#[test]
fn loads_cast_backpack() {
    assert!(CAST_BACKPACK.source_id > 0);
}
impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    /// The resolver of a world-item attempt parked in `unresolved` (ARCH-SPELL-LOCK-2 §1.6). It
    /// resumes the writer's retained retry path with the original attempt: the AlreadyCommitted
    /// branch when committed, the `Applied` branch in a new commit window when not. An attempt
    /// the pass does not install or release goes back into `unresolved`. The caller moved the
    /// attempt into the caster's marker.
    pub async fn resolve_parked_world_items(
        &self,
        permit: &mut SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> &'static str {
        let original = oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::PendingSpellMarker::take_original(
            &mut self.states.spell_states.lock().await.pending_world_items,
            actor,
            session,
        );
        let Some((command, intent)) = original else {
            return "consumed";
        };
        let access = self.refresh_spell_access(actor, session).await;
        let dispatch = self
            .cast_world_items_inner(
                actor,
                session,
                command,
                &intent,
                &access,
                true,
                Some(permit),
            )
            .await;
        let leftover = {
            let mut states = self.states.spell_states.lock().await;
            oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::PendingSpellMarker::take_attempt(&mut states.pending_world_items, actor, session)
        };
        if let Some(attempt) = leftover {
            permit
                .open_commit_window(attempt, UnresolvedSpellCommit::park_world_item)
                .park();
        }
        crate::gameplay_transport::actor_spell::native_combat_cast::dispatch_outcome_token(
            &dispatch,
        )
    }
}
