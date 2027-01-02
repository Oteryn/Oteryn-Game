//! Core part of `gameplay_transport::equipment_move::equipment_effects_owner::combat_charges`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::canonical_slot;
use super::in_own_slot;
use crate::content::ReferenceRationalPercent;
use crate::content::ReferenceResistanceKind as Kind;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::character_equipment::EquipmentSnapshot;
use crate::durability::item_timed_runtime::TimedOperation;
use crate::durability::item_timed_runtime::TimedRequest;
use crate::durability::item_timed_state::TimedDefinitionFacts;
use crate::player_lethal::PlayerHitKind;
use oteryn_gameplay_content::content::item_abilities::ItemAbility;
use oteryn_gameplay_content::content::item_abilities::item_ability_profile;
use oteryn_gameplay_items::equipment_effects::EquipmentEffectInput;
use oteryn_gameplay_items::equipment_effects::derive_equipment_effects;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

#[derive(Debug)]
pub struct CombatCharges {
    pub items: BTreeMap<[u8; 16], TimedDefinitionFacts>,
    pub protections: Vec<([u8; 16], BTreeMap<Kind, ReferenceRationalPercent>)>,
}

impl CombatCharges {
    /// Collect supported charge-based protection alongside the ordinary worn effects.
    pub fn qualify(equipment: &EquipmentSnapshot, content: &NativeGameplayState) -> Option<Self> {
        if equipment.content_digest != content.source_digest() {
            return None;
        }
        let mut items = BTreeMap::new();
        let mut protections = Vec::new();
        let mut equipped: Vec<_> = equipment.items.iter().collect();
        equipped.sort_unstable_by_key(|item| item.slot);
        if equipped.windows(2).any(|pair| pair[0].slot == pair[1].slot) {
            return None;
        }
        for item in equipped {
            let (slot, semantic_slot) = canonical_slot(item.slot)?;
            if item.definition.family != "Item" {
                return None;
            }
            let policy = content.item_policy(
                &item.definition.production_key,
                &item.definition.revision_ref,
            )?;
            let semantics = &policy.record().semantics;
            if !matches!(item.slot, 7 | 8)
                || item.tier != 0
                || !in_own_slot(semantics, semantic_slot)
            {
                continue;
            }
            let Some((definition, target)) =
                crate::gameplay_transport::timed_item_content::facts(content, &item.definition)
            else {
                continue;
            };
            if definition.full.charges().is_none()
                || definition.full.remaining_ms().is_some()
                || target.is_some()
            {
                continue;
            }
            let mut profile = item_ability_profile(semantics).ok()?;
            if profile
                .abilities
                .iter()
                .any(|ability| !matches!(ability, ItemAbility::Protection { .. }))
            {
                continue;
            }
            profile.timed = false;
            let mut effects = derive_equipment_effects(vec![EquipmentEffectInput {
                slot,
                definition_key: (
                    &item.definition.production_key,
                    &item.definition.revision_ref,
                ),
                in_own_slot: true,
                profile,
            }])?;
            effects
                .protections
                .retain(|_, percent| percent.numerator != 0);
            if effects.protections.is_empty() {
                continue;
            }
            if items.insert(item.item_instance_id, definition).is_some() {
                return None;
            }
            protections.push((item.item_instance_id, effects.protections));
        }
        Some(Self { items, protections })
    }

    pub fn mitigate(
        &self,
        spends: &mut BTreeSet<[u8; 16]>,
        mut magnitude: u32,
        kind: PlayerHitKind,
    ) -> Option<u32> {
        let element = match kind {
            PlayerHitKind::Physical => Kind::Physical,
            PlayerHitKind::Death => Kind::Death,
            PlayerHitKind::Earth => Kind::Earth,
            PlayerHitKind::Energy => Kind::Energy,
            PlayerHitKind::Fire => Kind::Fire,
            PlayerHitKind::Ice => Kind::Ice,
            PlayerHitKind::Holy => Kind::Holy,
            PlayerHitKind::LifeDrain => Kind::LifeDrain,
            PlayerHitKind::Drowning => Kind::Drown,
            _ => return Some(magnitude),
        };
        if magnitude == 0 {
            return Some(0);
        }
        for (item, protections) in &self.protections {
            let Some(percent) = protections.get(&element) else {
                continue;
            };
            let numerator = u128::from(magnitude) * u128::from(percent.numerator.unsigned_abs());
            let denominator = u128::from(percent.denominator) * 100;
            magnitude = if percent.numerator > 0 {
                // Global Protection Amulet and Might Ring round each reduction up.
                magnitude.checked_sub(u32::try_from(numerator.div_ceil(denominator)).ok()?)?
            } else {
                // Global gives the vulnerability percentage. Crystal's player.cpp
                // blockHit applies nearest rounding for the negative absorb case.
                magnitude
                    .checked_add(u32::try_from((numerator + denominator / 2) / denominator).ok()?)?
            };
            spends.insert(*item);
        }
        Some(magnitude)
    }

    pub async fn spend(
        &self,
        tx: &mut crate::durability::item_mint_audit::Type2Transaction<'_>,
        authority: &crate::durability::character_equipment::EquipmentAuthority,
        hit: (crate::foundation::CommandRef, u16, [u8; 32]),
        content_digest: [u8; 32],
        spends: &BTreeSet<[u8; 16]>,
    ) -> Result<bool, crate::durability::DurabilityError> {
        use crate::durability::{DurabilityError, item_timed_runtime, item_timed_state};
        let mut retired = false;
        for item in spends {
            let definition = self.items.get(item).ok_or(DurabilityError::Unavailable)?;
            let state = item_timed_state::load_timed_state(tx, item)
                .await
                .map_err(|_| DurabilityError::Unavailable)?;
            let (transaction, event, occurred): (Vec<u8>, Vec<u8>, i64) = sqlx::query_as(
                "SELECT uuid_send(game_character_uuid_v7()),uuid_send(game_character_uuid_v7()),floor(extract(epoch FROM clock_timestamp())*1000)::bigint",
            )
            .fetch_one(&mut ***tx).await?;
            let request = TimedRequest {
                transaction_id: transaction
                    .try_into()
                    .map_err(|_| DurabilityError::InvalidStoredState)?,
                event_id: event
                    .try_into()
                    .map_err(|_| DurabilityError::InvalidStoredState)?,
                content_digest,
                binding: hit.2,
                item: *item,
                expected_revision: state.map_or(0, |state| state.revision),
                definition: definition.clone(),
                target: None,
                operation: TimedOperation::Use { elapsed_ms: 0 },
                occurred_at_unix_ms: occurred,
            };
            retired |= item_timed_runtime::consume_combat_protection_in_transaction(
                tx, authority, hit.0, hit.1, &request,
            )
            .await
            .map_err(|_| DurabilityError::Unavailable)?;
        }
        Ok(retired)
    }
}
