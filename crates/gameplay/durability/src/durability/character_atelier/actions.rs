use super::super::item_fee_burn::{
    FeeBurnCause, FeeBurnError, FeeBurnOutcome, FeeBurnRequest, burn_fee_in_transaction,
};
use super::super::item_mint_audit::Type2Transaction;
use super::*;
use crate::durability::item_imbuement::CRAFT_ITEMS;

pub(super) struct TransactionIdentity {
    pub(super) transaction: String,
    pub(super) event: String,
    pub(super) now: i64,
    pub(super) paid: bool,
}

pub(super) fn kind(mutation: &AtelierMutation) -> &'static str {
    match mutation {
        AtelierMutation::Initialize => "GEM_INIT",
        AtelierMutation::SetLock { .. } => "SET_LOCK",
        AtelierMutation::Reveal { .. } => "REVEAL",
        AtelierMutation::Dismantle { .. } => "DISMANTLE",
        AtelierMutation::GradeUp { .. } => "GRADE_UP",
        AtelierMutation::Reshape { .. } | AtelierMutation::OfferReshape { .. } => "RESHAPE",
        AtelierMutation::ResolveReshape { take: false } => "RESHAPE_KEEP",
        AtelierMutation::ResolveReshape { take: true } => "RESHAPE_TAKE",
    }
}

fn quality_key(quality: GemQuality) -> &'static str {
    match quality {
        GemQuality::Lesser => "lesser",
        GemQuality::Regular => "regular",
        GemQuality::Greater => "greater",
    }
}
fn fragment_key(kind: FragmentKind) -> &'static str {
    match kind {
        FragmentKind::Basic => CRAFT_ITEMS.basic_fragment,
        FragmentKind::Supreme => CRAFT_ITEMS.supreme_fragment,
    }
}
fn number(value: &serde_json::Value) -> std::result::Result<u64, DurabilityError> {
    value.as_u64().ok_or(DurabilityError::InvalidStoredState)
}

async fn draw_root(
    tx: &mut Type2Transaction<'_>,
    fence: &CurrentCharacterGameplayFence,
    purpose: &str,
    revision: &str,
) -> std::result::Result<GameplayDecisionRoot, DurabilityError> {
    let secret: Vec<u8> =
        sqlx::query_scalar("SELECT secret FROM game_atelier_decision_root WHERE singleton=true")
            .fetch_one(&mut ***tx)
            .await?;
    if secret.len() != 32 {
        return Err(DurabilityError::InvalidStoredState);
    }
    let mut hash = Sha256::new();
    hash.update(secret);
    hash.update(purpose.as_bytes());
    hash.update(fence.character_id.as_bytes());
    hash.update(revision.as_bytes());
    Ok(GameplayDecisionRoot::from_bytes(hash.finalize().into()))
}
fn draw(
    root: &GameplayDecisionRoot,
    occurrence: [u8; 16],
    purpose: &str,
    index: u64,
    bound: u64,
) -> std::result::Result<u64, DurabilityError> {
    if bound == 0 {
        return Err(DurabilityError::InvalidStoredState);
    }
    deterministic_decision_u64(
        root,
        DecisionOccurrenceId::from_bytes(occurrence),
        purpose,
        index,
    )
    .map(|v| v % bound)
    .map_err(|_| DurabilityError::InvalidStoredState)
}

pub(super) async fn apply(
    tx: &mut Type2Transaction<'_>,
    fence: &CurrentCharacterGameplayFence,
    request: &AtelierRequest<'_>,
    state: &mut AtelierState,
) -> std::result::Result<std::result::Result<(), AtelierDenial>, DurabilityError> {
    let data = WheelGemData::embedded().map_err(|_| DurabilityError::InvalidStoredState)?;
    let catalogue = &data.gems()["catalogue"];
    let family = &data.gems()["vocations"]
        [base_vocation(&state.vocation).ok_or(DurabilityError::InvalidStoredState)?];
    let mut preview = state.clone();
    let vessels = super::super::character_wheel::read_vessels(tx, fence.character_id).await?;
    oteryn_gameplay_progression::atelier::vessels::project(&mut preview, &vessels);
    // These are transition inputs only. Durable assets remain exclusively in item/bank custody.
    if preview.gold != 0 || !preview.unrevealed.is_empty() || !preview.fragments.is_empty() {
        return Err(DurabilityError::InvalidStoredState);
    }
    let mut fee = 0;
    let mut burn: Option<(String, u32)> = None;
    let mut mint: Option<(FragmentKind, u32)> = None;
    let action = match request.mutation {
        AtelierMutation::Initialize | AtelierMutation::ResolveReshape { .. } => {
            return Err(DurabilityError::InvalidStoredState);
        }
        AtelierMutation::SetLock { gem, locked } => AtelierAction::Lock {
            id: u128::from_be_bytes(gem),
            locked,
        },
        AtelierMutation::GradeUp { kind, mod_id } => {
            let grade = state.grades.get(&(kind, mod_id)).copied().unwrap_or(0);
            if grade >= 3 {
                return Ok(Err(AtelierDenial::Rule(AtelierRefusal::MaxGrade)));
            }
            let class = if kind == FragmentKind::Basic {
                "basic"
            } else {
                "supreme"
            };
            let cost = &catalogue["grade_costs"][usize::from(grade)][class];
            fee = number(&cost["gold"])?;
            let count = u32::try_from(number(&cost["fragments"])?)
                .map_err(|_| DurabilityError::InvalidStoredState)?;
            burn = Some((fragment_key(kind).into(), count));
            preview.fragments.insert(kind, count);
            AtelierAction::GradeUp { kind, mod_id }
        }
        AtelierMutation::Reshape { gem, position }
        | AtelierMutation::OfferReshape { gem, position } => {
            let Some(current) = state.gems.get(&u128::from_be_bytes(gem)) else {
                return Ok(Err(AtelierDenial::Rule(AtelierRefusal::NoGem)));
            };
            let Some((gold, kind, count)) =
                oteryn_gameplay_progression::atelier::reshape::cost(position)
            else {
                return Ok(Err(AtelierDenial::InvalidChoice));
            };
            let Some(choices) = oteryn_gameplay_progression::atelier::reshape::choices(
                family,
                &current.mods,
                position,
            ) else {
                return Ok(Err(AtelierDenial::InvalidChoice));
            };
            // The choices exclude the modifier the position holds now. Every pool has
            // another modifier, so an empty list is invalid content (the bound-0 draw
            // fails the transaction), never a player refusal.
            let root = draw_root(tx, fence, "gem_reshape", data.revision()).await?;
            let index = draw(
                &root,
                request.occurrence,
                "gem_reshape",
                u64::from(position),
                choices.len() as u64,
            )?;
            let mod_id = *choices
                .get(usize::try_from(index).map_err(|_| DurabilityError::InvalidStoredState)?)
                .ok_or(DurabilityError::InvalidStoredState)?;
            fee = gold;
            burn = Some((fragment_key(kind).into(), count));
            preview.fragments.insert(kind, count);
            AtelierAction::Reshape {
                id: current.id,
                position,
                mod_id,
            }
        }
        AtelierMutation::Dismantle { gem } => {
            let Some(gem) = state.gems.get(&u128::from_be_bytes(gem)) else {
                return Ok(Err(AtelierDenial::Rule(AtelierRefusal::NoGem)));
            };
            let row = &catalogue["atelier"]["fragment_yields"][quality_key(gem.quality)];
            let (low, high) = gem.quality.revealed_fragment_yield();
            let (low, high) = (u64::from(low), u64::from(high));
            let root = draw_root(tx, fence, "gem_dismantle", data.revision()).await?;
            let amount = u32::try_from(
                low + draw(
                    &root,
                    request.occurrence,
                    "gem_dismantle",
                    0,
                    high.checked_sub(low)
                        .and_then(|v| v.checked_add(1))
                        .ok_or(DurabilityError::InvalidStoredState)?,
                )?,
            )
            .map_err(|_| DurabilityError::InvalidStoredState)?;
            let kind = if row["fragment"] == "basic" {
                FragmentKind::Basic
            } else {
                FragmentKind::Supreme
            };
            mint = Some((kind, amount));
            AtelierAction::Dismantle {
                id: gem.id,
                yield_amount: amount,
            }
        }
        AtelierMutation::Reveal { quality } => {
            // Gems have no domain (Winter Update 2026); draw index 0 is no longer consumed
            // and the modifier draws keep their indices.
            let root = draw_root(tx, fence, "gem_reveal", data.revision()).await?;
            let count = match quality {
                GemQuality::Lesser => 1,
                GemQuality::Regular => 2,
                GemQuality::Greater => 3,
            };
            let mut mods = Vec::new();
            for (index, list) in [
                "basic_mods_position_1",
                "basic_mods_position_2",
                "supreme_mods",
            ]
            .into_iter()
            .take(count)
            .enumerate()
            {
                let choices: Vec<u16> = family[list]
                    .as_array()
                    .ok_or(DurabilityError::InvalidStoredState)?
                    .iter()
                    .filter_map(|v| v.as_u64().and_then(|v| u16::try_from(v).ok()))
                    .filter(|id| index != 1 || !mods.contains(id))
                    .collect();
                let index = draw(
                    &root,
                    request.occurrence,
                    "gem_reveal",
                    index as u64 + 1,
                    choices.len() as u64,
                )?;
                mods.push(choices[index as usize]);
            }
            fee = number(&catalogue["atelier"]["fees"]["reveal"][quality_key(quality)])?;
            let key = family["gem_family"]["items"][quality_key(quality)]
                .as_str()
                .ok_or(DurabilityError::InvalidStoredState)?;
            burn = Some((key.into(), 1));
            preview.unrevealed.insert(quality, 1);
            AtelierAction::Reveal {
                id: u128::from_be_bytes(request.occurrence),
                quality,
                mods,
            }
        }
    };
    preview.gold = fee;
    if let Err(reason) = preview.commit(request.expected_atelier_revision, action) {
        return Ok(Err(AtelierDenial::Rule(reason)));
    }
    if fee > 0 || burn.is_some() || mint.is_some() {
        let Some(resources) = &request.resources else {
            return Ok(Err(AtelierDenial::MaterialsUnavailable));
        };
        let (transaction,event,now): (String,String,i64) = sqlx::query_as("SELECT game_character_uuid_v7()::text,game_character_uuid_v7()::text,(extract(epoch FROM clock_timestamp())*1000)::bigint").fetch_one(&mut ***tx).await?;
        let identity = TransactionIdentity {
            transaction,
            event,
            now,
            paid: fee > 0,
        };
        // The paid offer uses precisely the legacy reshape custody and fee proof.
        let normalized;
        let request = if let AtelierMutation::OfferReshape { gem, position } = request.mutation {
            normalized = AtelierRequest {
                mutation: AtelierMutation::Reshape { gem, position },
                ..request.clone()
            };
            &normalized
        } else {
            request
        };
        // The item lines and fee share one logical transaction, event and physical commit.
        let proof = if burn.is_some() || mint.is_some() {
            let Some(proof) = custody::apply(
                tx,
                fence,
                request,
                resources,
                &identity,
                burn.as_ref().map(|(key, n)| (key.as_str(), *n)),
                mint.map(|(kind, n)| (fragment_key(kind), n)),
            )
            .await?
            else {
                return Ok(Err(AtelierDenial::MaterialsUnavailable));
            };
            proof
        } else {
            Vec::new()
        };
        if fee > 0 {
            let cause = match request.mutation {
                AtelierMutation::Reveal { .. } => FeeBurnCause::GemReveal {
                    occurrence: request.occurrence,
                    proof,
                },
                AtelierMutation::GradeUp { .. } => FeeBurnCause::GemGradeUp {
                    occurrence: request.occurrence,
                    proof,
                },
                AtelierMutation::Reshape { .. } => FeeBurnCause::GemReshape {
                    occurrence: request.occurrence,
                    proof,
                },
                _ => return Err(DurabilityError::InvalidStoredState),
            };
            let fee_request = FeeBurnRequest {
                cause,
                fee_gold_units: fee,
                transaction_id: uuid_text(&identity.transaction)?,
                event_id: uuid_text(&identity.event)?,
                occurred_at_unix_ms: identity.now,
                server_build_id: super::super::character_authority::SERVER_BUILD_ID.into(),
                change: resources.coins.clone(),
            };
            match burn_fee_in_transaction(tx, fence, &fee_request).await {
                Ok(FeeBurnOutcome::Burned(_)) => (),
                Ok(FeeBurnOutcome::AlreadyBurned(_)) => {
                    return Err(DurabilityError::InvalidStoredState);
                }
                Err(FeeBurnError::Unavailable(e)) => return Err(e),
                Err(FeeBurnError::InsufficientFunds) => {
                    return Ok(Err(AtelierDenial::InsufficientFunds));
                }
                Err(_) => return Ok(Err(AtelierDenial::MaterialsUnavailable)),
            }
        }
    }
    if let AtelierMutation::OfferReshape { gem, position } = request.mutation {
        let key = u128::from_be_bytes(gem);
        let original = state
            .gems
            .get(&key)
            .ok_or(DurabilityError::InvalidStoredState)?;
        let drawn = preview
            .gems
            .get(&key)
            .ok_or(DurabilityError::InvalidStoredState)?;
        let index = usize::from(position - 1);
        let original_modifier = original
            .mods
            .get(index)
            .ok_or(DurabilityError::InvalidStoredState)?;
        let drawn_modifier = drawn
            .mods
            .get(index)
            .ok_or(DurabilityError::InvalidStoredState)?;
        let slot = vessels
            .iter()
            .position(|entry| *entry == Some(gem))
            .and_then(|slot| i16::try_from(slot).ok());
        sqlx::query("INSERT INTO game_atelier_reshape_offers(offer_id,character_id,gem_id,position,current_modifier,drawn_modifier,gem_snapshot,vessel_slot)
            VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4,$5,$6,$7,$8)")
            .bind(request.occurrence.as_slice()).bind(fence.character_id.as_bytes().as_slice()).bind(gem.as_slice())
            .bind(i16::from(position)).bind(i32::from(*original_modifier)).bind(i32::from(*drawn_modifier))
            .bind(serde_json::to_value(original).map_err(|_| DurabilityError::InvalidStoredState)?)
            .bind(slot).execute(&mut ***tx).await?;
        // Preview proved the draw and validated the paid transition. Preserve the gem.
        preview.gems = std::mem::take(&mut state.gems);
    }
    for gem in preview.gems.values_mut() {
        gem.vessel = false;
        gem.slot = None;
    }
    preview.gold = 0;
    preview.fragments.clear();
    preview.unrevealed.clear();
    *state = preview;
    Ok(Ok(()))
}

/// The Character root and Atelier state are already locked. Revealed gems live in
/// Character-owned Atelier state, with optional placement in the Wheel vessel owner.
pub(super) async fn resolve(
    tx: &mut Type2Transaction<'_>,
    fence: &CurrentCharacterGameplayFence,
    offer: [u8; 16],
    take: bool,
    state: &mut AtelierState,
) -> std::result::Result<std::result::Result<(), AtelierDenial>, DurabilityError> {
    let Some(row) = sqlx::query(
        "SELECT gem_id::text, gem_snapshot, vessel_slot, position, drawn_modifier
        FROM game_atelier_reshape_offers WHERE character_id=encode($1,'hex')::uuid
          AND offer_id=encode($2,'hex')::uuid AND NOT resolved FOR UPDATE",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(offer.as_slice())
    .fetch_optional(&mut ***tx)
    .await?
    else {
        return Ok(Err(AtelierDenial::InvalidChoice));
    };

    if take {
        let gem = uuid_text(row.try_get("gem_id")?)?;
        let id = u128::from_be_bytes(gem);
        let vessels = super::super::character_wheel::read_vessels(tx, fence.character_id).await?;
        let slot = vessels
            .iter()
            .position(|entry| *entry == Some(gem))
            .and_then(|slot| i16::try_from(slot).ok());
        let Some(current) = state.gems.get_mut(&id) else {
            return Ok(Err(AtelierDenial::Rule(AtelierRefusal::NoGem)));
        };
        let snapshot: serde_json::Value = row.try_get("gem_snapshot")?;
        if slot != row.try_get::<Option<i16>, _>("vessel_slot")?
            || serde_json::to_value(&*current).map_err(|_| DurabilityError::InvalidStoredState)?
                != snapshot
        {
            return Ok(Err(if current.locked {
                AtelierDenial::Rule(AtelierRefusal::Locked)
            } else {
                AtelierDenial::ChoiceChanged
            }));
        }
        // A gem that left and returned to its old slot also changed custody.
        let moved: bool = sqlx::query_scalar("SELECT EXISTS(
          SELECT 1 FROM game_character_wheel_receipts w
          JOIN game_character_atelier_receipts a ON a.character_id=w.character_id
             AND a.occurrence=encode($2,'hex')::uuid
          WHERE w.character_id=encode($1,'hex')::uuid
             AND w.committed_character_revision>a.committed_character_revision
             AND CASE WHEN $4::integer IS NULL THEN
                EXISTS (SELECT 1 FROM jsonb_array_elements(w.gem_vessels_before) cell WHERE cell=$3::jsonb)
                   IS DISTINCT FROM EXISTS (SELECT 1 FROM jsonb_array_elements(w.gem_vessels_after) cell WHERE cell=$3::jsonb)
             ELSE (w.gem_vessels_before->$4 = $3::jsonb)
                   IS DISTINCT FROM (w.gem_vessels_after->$4 = $3::jsonb) END
          LIMIT 1)")
            .bind(fence.character_id.as_bytes().as_slice()).bind(offer.as_slice())
            .bind(serde_json::to_value(gem).map_err(|_| DurabilityError::InvalidStoredState)?)
            .bind(slot.map(i32::from)).fetch_one(&mut ***tx).await?;
        if moved {
            return Ok(Err(AtelierDenial::ChoiceChanged));
        }
        let index = usize::try_from(row.try_get::<i16, _>("position")? - 1)
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        *current
            .mods
            .get_mut(index)
            .ok_or(DurabilityError::InvalidStoredState)? =
            u16::try_from(row.try_get::<i32, _>("drawn_modifier")?)
                .map_err(|_| DurabilityError::InvalidStoredState)?;
    }
    state.revision = state
        .revision
        .checked_add(1)
        .ok_or(DurabilityError::InvalidStoredState)?;
    sqlx::query(
        "UPDATE game_atelier_reshape_offers SET resolved=true
        WHERE character_id=encode($1,'hex')::uuid AND offer_id=encode($2,'hex')::uuid",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(offer.as_slice())
    .execute(&mut ***tx)
    .await?;
    Ok(Ok(()))
}
