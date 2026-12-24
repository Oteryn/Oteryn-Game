//! Many decayed corpses in one transaction, for the round of the Channel clock.
//!
//! Every step stays its own logical transaction with its own reservation, audit event and
//! receipt; they only share one COMMIT. A step proves the same things as
//! [`DurabilityRoot::commit_decay_retire`]: the live fence, the deadline by the clock of the
//! database and the item in its place under its row lock. Each corpse has a savepoint and its
//! deferred proofs run before the next one, so a corpse that cannot be retired costs only itself.
use super::retirement_workflow::{frozen_step, open_retirement, reserve};
use super::*;
use std::time::Duration;

/// The most corpses of one transaction. Its time ([`BATCH_TIME`]) normally ends it earlier.
pub const DECAYED_CORPSES_PER_BATCH: usize = 64;
/// No further corpse is begun after this. The caller holds the lane of the Channel, and the
/// monsters of the Channel wait for it.
const BATCH_TIME: Duration = Duration::from_millis(100);

/// What one transaction did with the corpses it was given.
#[derive(Debug, Default)]
pub struct DecayedCorpses {
    /// They are gone.
    pub retired: Vec<[u8; 16]>,
    /// They stay as they are, with the first reason.
    pub refused: usize,
    pub reason: Option<DecayRetireError>,
}

impl DurabilityRoot {
    /// Retire as many of `corpses` with all that lies in them as the time allows, in the given
    /// order. An error means that nothing is known to be written; the next schedule shows it.
    pub async fn retire_decayed_corpses(
        &self,
        permit: &SpellLanePermit,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CorpseDecayFence,
        corpses: &[[u8; 16]],
    ) -> Result<DecayedCorpses> {
        // SPELL-LOCK-2 §1.2: the DELETE fires the key-33 owner lock of the corpse's Channel.
        permit.check_scope(fence.runtime_scope)?;
        for corpse in corpses {
            check_uuid_v7(corpse)?;
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| DecayRetireError::AuthorityRejected)?;
        let corpses: Vec<_> = corpses
            .iter()
            .copied()
            .take(DECAYED_CORPSES_PER_BATCH)
            .collect();
        let root = self.clone();
        let node = node.clone();
        let mut context = permit;
        self.issue_semantic_pass_in_turn()
            .await?
            .run_with_context(&mut context, move |holder, deadline, permit| {
                Box::pin(async move {
                    let permit: &SpellLanePermit = permit;
                    let mut tx = open_retirement(holder, deadline, &recovery).await?;
                    if !fence_is_live(&mut tx, &fence, &node).await? {
                        return Ok(Err(DecayRetireError::AuthorityRejected));
                    }
                    let started = tokio::time::Instant::now();
                    let mut done = DecayedCorpses::default();
                    for corpse in corpses {
                        if started.elapsed() >= BATCH_TIME {
                            break;
                        }
                        sqlx::query("SAVEPOINT decayed_corpse")
                            .execute(&mut **tx)
                            .await?;
                        let refused =
                            match retire_tree(&mut tx, permit, &root, &node, fence, corpse).await {
                                Ok(Ok(())) => None,
                                Ok(Err(refused)) => Some(refused),
                                // The connection is broken when the savepoint cannot be left.
                                Err(error) => Some(error.into()),
                            };
                        if let Some(reason) = refused {
                            sqlx::query("ROLLBACK TO SAVEPOINT decayed_corpse")
                                .execute(&mut **tx)
                                .await?;
                            done.refused += 1;
                            done.reason.get_or_insert(reason);
                        } else {
                            done.retired.push(corpse);
                        }
                        sqlx::query("RELEASE SAVEPOINT decayed_corpse")
                            .execute(&mut **tx)
                            .await?;
                    }
                    if done.retired.is_empty() {
                        tx.commit_read(deadline).await?;
                    } else {
                        tx.commit(deadline).await?;
                    }
                    Ok(Ok(done))
                })
            })
            .await?
    }
}

/// Everything in the corpse, contents before their containers, then the corpse itself.
async fn retire_tree(
    tx: &mut mint_audit::Type2Transaction<'_>,
    permit: &SpellLanePermit,
    root: &DurabilityRoot,
    node: &NodeIncarnationProof,
    fence: CorpseDecayFence,
    corpse: [u8; 16],
) -> Pass<()> {
    let bound = oteryn_gameplay_items::loot_plan::COMBAT01_LOOT_PLAN_ITEMS_MAX;
    let entries: Vec<String> = sqlx::query_scalar(
        "SELECT item::text FROM game_corpse_loot_postorder(encode($1,'hex')::uuid,$2) \
          ORDER BY visit_ordinal",
    )
    .bind(corpse.as_slice())
    .bind(i32::try_from(bound + 1).map_err(|_| DurabilityError::InvalidStoredState)?)
    .fetch_all(&mut ***tx)
    .await?;
    if entries.len() > bound {
        return Err(DurabilityError::InvalidStoredState);
    }
    for entry in &entries {
        let step = DecayRetireStep::entry(corpse, uuid_text(entry)?);
        match retire_step(tx, permit, root, node, fence, step).await? {
            Ok(()) | Err(DecayRetireError::Refused(DecayRetireRefusal::NotInCorpse)) => {}
            Err(error) => return Ok(Err(error)),
        }
    }
    let step = DecayRetireStep::corpse(corpse);
    if let Err(error) = retire_step(tx, permit, root, node, fence, step).await? {
        return Ok(Err(error));
    }
    // Every proof of the steps runs here, where the savepoint can still take the corpse back.
    sqlx::query("SET CONSTRAINTS ALL IMMEDIATE")
        .execute(&mut ***tx)
        .await?;
    sqlx::query("SET CONSTRAINTS ALL DEFERRED")
        .execute(&mut ***tx)
        .await?;
    Ok(Ok(()))
}

async fn retire_step(
    tx: &mut mint_audit::Type2Transaction<'_>,
    permit: &SpellLanePermit,
    root: &DurabilityRoot,
    node: &NodeIncarnationProof,
    fence: CorpseDecayFence,
    step: DecayRetireStep,
) -> Pass<()> {
    lock_cause(tx, step.item_instance_id).await?;
    let admitted = match admit(root, node, tx, &fence, step).await? {
        Ok(admitted) => admitted,
        Err(error) => return Ok(Err(error)),
    };
    let generation = fence.scope_ownership_generation.get().to_string();
    let reserved = load_reservation(tx, step.item_instance_id, &generation).await?;
    let (reservation, tuple) = match reserved {
        // A step of the one-corpse route that did not end.
        Some(row) => {
            let reservation = decode_reservation(&row)?;
            if reservation.corpse_item_instance_id != step.corpse_item_instance_id
                || reservation.cause != step.cause
                || identity_reused(tx, reservation.transaction_id, reservation.event_id).await?
            {
                return Ok(Err(DecayRetireError::ConflictingCandidate));
            }
            if !fence_matches(&reservation, node) {
                return Ok(Err(DecayRetireError::AuthorityRejected));
            }
            match frozen_step(tx, &fence, step, &admitted, &reservation)? {
                Ok(tuple) => (reservation, tuple),
                Err(error) => return Ok(Err(error)),
            }
        }
        None => match reserve(tx, node, &fence, step, &admitted).await? {
            Ok(reserved) => reserved,
            Err(error) => return Ok(Err(error)),
        },
    };
    apply_retire(tx, permit, step, &admitted, &reservation, tuple).await?;
    Ok(Ok(()))
}
