//! Q4/Q6: the existing item-use burn and a reserved real skill-condition application commit
//! together. The immutable application receipt resolves a lost acknowledgement; it is not a
//! second condition store. The retained actual owner batch keeps its original semantic expiry.
use super::*;
use crate::foundation::runtime_actor_spell_types::{OwnerCombatChange, PlayerBatchProof};
use crate::foundation::{
    ApplicationFacts, ConditionDefinition, ConditionSourceKind, StagedSpellBatch,
};
use oteryn_gameplay_progression::condition_potions::{DEFINITION_REVISION, PotionCondition};
use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};

/// Only a staged actual player-owner proof can create this application. Its fields are private
/// so a decoded request cannot claim an effect merely by naming a potion or an achievement.
#[derive(Debug, Clone)]
pub struct PreparedConditionPotion {
    potion: PotionCondition,
    character: crate::domain::CharacterId,
    session: crate::foundation::GameSessionId,
    lease_generation: u64,
    command: u64,
    owner_micros: u64,
    content_digest: [u8; 32],
    item_binding: [u8; 32],
    binding: [u8; 32],
}

impl PreparedConditionPotion {
    pub fn capture(
        physical: &StagedSpellBatch,
        player: &impl PlayerBatchProof,
        request: &ItemUseRequest,
        content_digest: [u8; 32],
        mana_shield_capacity: u32,
    ) -> Result<Self> {
        let batch = physical.batch();
        let potion = PotionCondition::from_key(&request.source_definition.production_key)
            .ok_or(ItemUseError::InvalidInput)?;
        let now = batch.now_us.ok_or(ItemUseError::InvalidInput)?.get();
        let [effect] = batch.effects.as_slice() else {
            return Err(ItemUseError::InvalidInput);
        };
        let OwnerCombatChange::PlayerConditions { expected, next } = &effect.change else {
            return Err(ItemUseError::InvalidInput);
        };
        let flask_matches = match (&request.flask, potion) {
            (
                ItemUseFlaskPlan::Stack { definition, .. }
                | ItemUseFlaskPlan::New { definition, .. },
                PotionCondition::Antidote,
            ) => {
                definition.family == "Item"
                    && definition.production_key == "oteryn:item.tibia.i285"
                    && definition.revision_ref == "definition-r1"
            }
            (ItemUseFlaskPlan::None, PotionCondition::Skill(_) | PotionCondition::MagicShield) => {
                true
            }
            _ => false,
        };
        if !physical.will_apply()
            || !player.matches_batch(batch)
            || effect.target != batch.caster
            || effect.sub_ordinal != 0
            || batch.anchor.is_some()
            || batch.deferred.is_some()
            || batch.command.command_id().get() != request.command_id
            || request.kind != ItemUseKind::Potion
            || !flask_matches
            || (potion != PotionCondition::MagicShield && mana_shield_capacity != 0)
            || request.source_definition.family != "Item"
            || content_digest == [0; 32]
            || now
                .checked_add(u64::from(potion.duration_ms()) * 1_000)
                .is_none()
        {
            return Err(ItemUseError::InvalidInput);
        }
        // Reproduce the precise non-random transition through the one existing condition engine.
        // No unrelated condition change or KeptCurrent can earn the progress increment.
        // Antidote also permits the donor's legal use when no poison is present.
        let root = GameplayDecisionRoot::from_bytes(content_digest);
        let mut reproduced = (**expected).clone();
        if potion == PotionCondition::Antidote {
            reproduced.dispel_key(crate::domain::condition::ConflictKey::Element(
                crate::domain::condition::DotElement::Poison,
            ));
        } else {
            let definition = ConditionDefinition::new(
                potion.key(),
                DEFINITION_REVISION,
                potion.values().ok_or(ItemUseError::InvalidInput)?,
            )
            .ok_or(ItemUseError::InvalidInput)?;
            reproduced
                .apply(
                    &definition,
                    None,
                    ConditionSourceKind::SelfUse,
                    &[],
                    &ApplicationFacts {
                        now,
                        base_speed: 0,
                        mana_shield_capacity,
                        target_reentry_protected: false,
                        source_reentry_protected: false,
                        target_is_player: true,
                        decision_root: &root,
                        occurrence: DecisionOccurrenceId::from_bytes(request.event_id),
                    },
                )
                .map_err(|_| ItemUseError::InvalidInput)?;
        }
        if &reproduced != next.as_ref() || (expected == next && potion != PotionCondition::Antidote)
        {
            return Err(ItemUseError::InvalidInput);
        }
        let item_binding = request.binding();
        let binding = Sha256::new()
            .chain_update(b"oteryn:condition-potion-application:v1")
            .chain_update(format!("{batch:?}"))
            .chain_update(item_binding)
            .chain_update(content_digest)
            .finalize()
            .into();
        Ok(Self {
            potion,
            character: crate::domain::CharacterId::from_bytes(*batch.attacker.as_bytes())
                .map_err(|_| ItemUseError::InvalidInput)?,
            session: batch.command.game_session_id(),
            lease_generation: batch.current_lease_generation,
            command: request.command_id,
            owner_micros: now,
            content_digest,
            item_binding,
            binding,
        })
    }

    fn matches(&self, fence: CurrentCharacterItemFence, request: &ItemUseRequest) -> bool {
        self.character == fence.character_id
            && self.session == fence.game_session_id
            && self.lease_generation == fence.character_lease_generation
            && self.command == request.command_id
            && self.item_binding == request.binding()
            && PotionCondition::from_key(&request.source_definition.production_key)
                == Some(self.potion)
    }
}

async fn read_receipt(
    tx: &mut PgConnection,
    fence: &CurrentCharacterItemFence,
    command: crate::foundation::CommandRef,
    request: &ItemUseRequest,
    application: &PreparedConditionPotion,
) -> Result<Option<ItemUseOutcome>> {
    let Some((matches_character, stored)) = super::super::db::read_command_receipt(
        tx,
        "SELECT uuid_send(r.character_id) AS character, p.application_binding,
                r.expected_session_generation::text AS generation,
                r.runtime_scope_ownership_generation::text AS scope_generation,
                uuid_send(r.world_id) AS world, uuid_send(r.channel_id) AS channel,
                uuid_send(r.activity_instance_id) AS instance
         FROM game_item_use_records r
         JOIN game_item_condition_potion_receipts p USING(transaction_id)
         WHERE r.game_session_id=encode($1,'hex')::uuid AND r.command_id=$2::text::numeric",
        command,
        fence.character_id,
    )
    .await?
    else {
        return Ok(None);
    };
    let matching_scope = match fence.runtime_scope {
        crate::foundation::RuntimeScopeRefV1::Channel { channel_id, .. } => {
            stored.try_get::<Option<Vec<u8>>, _>("channel")?.as_deref()
                == Some(channel_id.as_bytes())
        }
        crate::foundation::RuntimeScopeRefV1::Instance { instance_id, .. } => {
            stored.try_get::<Option<Vec<u8>>, _>("instance")?.as_deref()
                == Some(instance_id.as_slice())
        }
    };
    if !matches_character
        || !matching_scope
        || stored.try_get::<Vec<u8>, _>("world")? != fence.runtime_scope.world_id().as_bytes()
        || stored.try_get::<String, _>("generation")?
            != fence.connection_generation.get().to_string()
        || stored.try_get::<String, _>("scope_generation")?
            != fence.scope_ownership_generation.get().to_string()
        || stored.try_get::<Vec<u8>, _>("application_binding")? != application.binding
    {
        return Err(ItemUseError::ConflictingCommand);
    }
    replay(tx, fence, request)
        .await?
        .map(Some)
        .ok_or(ItemUseError::ConflictingCommand)
}

impl DurabilityRoot {
    pub async fn commit_condition_potion(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: ItemUseRequest,
        application: PreparedConditionPotion,
    ) -> Result<ItemUseOutcome> {
        self.condition_potion_operation(authority, node, fence, request, application, None, true)
            .await?
            .ok_or(ItemUseError::StaleState)
    }

    /// Probe the parked request with its original fence before consulting the current session.
    pub async fn read_condition_potion_receipt(
        &self,
        fence: CurrentCharacterItemFence,
        request: ItemUseRequest,
        application: PreparedConditionPotion,
    ) -> Result<bool> {
        request.validate()?;
        if !application.matches(fence, &request) {
            return Err(ItemUseError::InvalidInput);
        }
        let command = crate::foundation::CommandRef::new(
            fence.game_session_id,
            crate::foundation::CommandId::new(request.command_id)
                .map_err(|_| ItemUseError::InvalidInput)?,
        );
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx =
                        super::super::db::begin_semantic_transaction(holder, deadline).await?;
                    let result = match read_receipt(
                        &mut tx,
                        &fence,
                        command,
                        &request,
                        &application,
                    )
                    .await
                    {
                        Ok(receipt) => Ok(receipt.is_some()),
                        Err(ItemUseError::Unavailable(error)) => return Err(error),
                        Err(error) => Err(error),
                    };
                    super::super::db::commit_semantic_read(tx, deadline).await?;
                    Ok(result)
                })
            })
            .await?
    }

    /// The same root/session locks wait for the original transaction before proving absence.
    /// This path never retries a burn or extends a condition after an uncertain commit.
    pub async fn resolve_condition_potion(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: ItemUseRequest,
        application: PreparedConditionPotion,
        predecessor: Option<crate::foundation::ConnectionGeneration>,
    ) -> Result<bool> {
        Ok(self
            .condition_potion_operation(
                authority,
                node,
                fence,
                request,
                application,
                predecessor,
                false,
            )
            .await?
            .is_some())
    }

    #[allow(clippy::too_many_arguments)]
    async fn condition_potion_operation(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: ItemUseRequest,
        application: PreparedConditionPotion,
        predecessor: Option<crate::foundation::ConnectionGeneration>,
        write_new: bool,
    ) -> Result<Option<ItemUseOutcome>> {
        request.validate()?;
        if !application.matches(fence, &request) {
            return Err(ItemUseError::InvalidInput);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| ItemUseError::AuthorityRejected)?;
        let node = node.clone();
        self.try_issue_semantic_pass()?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_type2_transaction(holder, deadline).await?;
            use crate::durability::character_equipment::{assert_current_equipment_in_transaction, EquipmentError};
            let command = crate::foundation::CommandRef::new(fence.game_session_id,
                crate::foundation::CommandId::new(request.command_id).map_err(|_| DurabilityError::InvalidStoredState)?);
            let mut original = fence;
            if let Some(predecessor) = predecessor {
                original.connection_generation = predecessor;
            }
            match read_receipt(&mut tx, &original, command, &request, &application).await {
                Ok(Some(outcome)) => {
                    super::super::db::commit_semantic_read(tx.into_inner(), deadline).await?;
                    return Ok(Ok(Some(outcome)));
                }
                Ok(None) => {}
                Err(ItemUseError::Unavailable(error)) => return Err(error),
                Err(error) => return Ok(Err(error)),
            }
            match assert_current_equipment_in_transaction(&mut tx, &recovery, &node, &fence,
                Some(command), application.content_digest).await {
                Ok(_) => {}
                Err(EquipmentError::Durability(error)) => return Err(error),
                Err(EquipmentError::Database(error)) => return Err(error.into()),
                Err(EquipmentError::Rejected(_)) => return Ok(Err(ItemUseError::AuthorityRejected)),
            }
            match assert_item_only_fence(&mut tx, &fence, &node).await? {
                Ok(root) if root.content_revision == request.content_revision && root.ruleset_revision == request.ruleset_revision => {}
                Ok(_) => return Ok(Err(ItemUseError::StaleState)),
                Err(CharacterProgressionError::Unavailable(error)) => return Err(error),
                Err(_) => return Ok(Err(ItemUseError::AuthorityRejected)),
            }
            if let Some(predecessor) = predecessor
            && super::super::admission_journal::spell_reconnect::pending_spell_reconnect_transition(
                    &mut tx, predecessor, &fence, command,
                ).await?.is_none()
            {
                return Ok(Err(ItemUseError::AuthorityRejected));
            }
            match read_receipt(&mut tx, &original, command, &request, &application).await {
                Ok(Some(outcome)) => {
                    tx.commit(deadline).await?;
                    return Ok(Ok(Some(outcome)));
                }
                Ok(None) => {}
                Err(ItemUseError::Unavailable(error)) => return Err(error),
                Err(error) => return Ok(Err(error)),
            }
            // A generic item-use receipt with the same identity is still a conflict.
            match replay(&mut tx, &fence, &request).await {
                Ok(None) => {}
                Err(ItemUseError::Unavailable(error)) => return Err(error),
                Ok(Some(_)) => return Ok(Err(ItemUseError::ConflictingCommand)),
                Err(error) => return Ok(Err(error)),
            }
            if !write_new {
                tx.commit(deadline).await?;
                return Ok(Ok(None));
            }
            let tuple = tx.tuple();
            let outcome = match write(&mut tx, &fence, &request, tuple).await {
                Ok(outcome @ ItemUseOutcome::Written { .. }) => outcome,
                Ok(_) => return Ok(Err(ItemUseError::ConflictingCommand)),
                Err(ItemUseError::Unavailable(error)) => return Err(error),
                Err(error) => return Ok(Err(error)),
            };
            sqlx::query("INSERT INTO game_item_condition_potion_receipts(transaction_id,condition_key,definition_revision,applied_owner_micros,expires_owner_micros,content_digest,application_binding) VALUES(encode($1,'hex')::uuid,$2,$3,$4::text::numeric,$5::text::numeric,$6,$7)")
                .bind(request.transaction_id.as_slice()).bind(application.potion.key())
                .bind(i64::from(DEFINITION_REVISION)).bind(application.owner_micros.to_string())
                .bind((application.owner_micros + u64::from(application.potion.duration_ms()) * 1_000).to_string())
                .bind(application.content_digest.as_slice()).bind(application.binding.as_slice())
                .execute(&mut **tx).await?;
            if let Some(counted) = application.potion.achievement() {
                add_progress(&mut tx, fence.character_id, counted.key, counted.total,
                    item_use_achievement::SOURCE_KIND, &request.event_id).await?;
            }
            tx.commit(deadline).await?;
            Ok(Ok(Some(outcome)))
        })).await?
    }
}
