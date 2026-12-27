//! Core part of `gameplay_transport::source_death::uncredited`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::super::BundleCollisionIndexExt;
use crate::durability::item_mint::BakragoreDeathLoot;
use crate::durability::item_mint::CORPSE_MATERIALIZATION_PURPOSE_KEY;
use crate::durability::item_mint::CommittedItemMint;
use crate::durability::item_mint::GroundPlacement;
use crate::durability::item_mint::ItemMintCandidate;
use crate::durability::item_mint::ItemMintCause;
use crate::durability::item_mint::ItemMintError;
use crate::durability::item_mint::ItemMintOutcome;
use crate::durability::item_mint::ItemMintRequest;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_mint_audit::RL08_RETRY_WORK_UNITS_MAX;
use oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathCompletion;
use oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathSeal;

#[derive(Debug)]
pub struct PendingSourceCorpse {
    pub completed: SourceCreatureDeathCompletion,
    pub request: ItemMintRequest,
    pub candidate: Option<ItemMintCandidate>,
    pub mint: SourceCorpseMint,
    pub rotten_loot: Option<BakragoreDeathLoot>,
    pub children: Vec<ItemMintCandidate>,
}

#[derive(Debug)]
pub enum SourceCorpseMint {
    Ready { absence_proven: bool },
    Reconcile { terminal_refusal: bool },
    Committed(CommittedItemMint),
    Absent,
    Conflict,
}

impl SourceCorpseMint {
    pub fn begin_attempt(&mut self) -> Option<bool> {
        let Self::Ready { absence_proven } = *self else {
            return None;
        };
        // Publish Unknown before awaiting the writer: dropping its future must
        // not leave the previous absence proof usable for another attempt.
        *self = Self::Reconcile {
            terminal_refusal: false,
        };
        Some(absence_proven)
    }

    pub fn attempted(
        &mut self,
        result: Result<ItemMintOutcome, ItemMintError>,
        absence_before_attempt: bool,
    ) {
        *self = match result {
            Ok(
                ItemMintOutcome::Committed(receipt) | ItemMintOutcome::AlreadyCommitted(receipt),
            ) => Self::Committed(receipt),
            Err(
                ItemMintError::InvalidInput
                | ItemMintError::CapacityExceeded
                | ItemMintError::WorkBudgetExhausted
                | ItemMintError::AuthorityRejected,
            ) => {
                // This attempt certainly did not commit, but Capacity also
                // names RL08 exhaustion after an earlier Unknown. Only a
                // previous cause-locked None proves that no earlier MINT exists.
                if absence_before_attempt {
                    Self::Absent
                } else {
                    Self::Reconcile {
                        terminal_refusal: true,
                    }
                }
            }
            Err(ItemMintError::ConflictingCause | ItemMintError::ConflictingCandidate) => {
                Self::Conflict
            }
            Err(ItemMintError::Unavailable(_)) => Self::Reconcile {
                terminal_refusal: false,
            },
        };
    }

    pub fn reconciled(
        &mut self,
        result: Result<Option<CommittedItemMint>, ItemMintError>,
        work_units_used: u8,
    ) {
        let Self::Reconcile { terminal_refusal } = *self else {
            return;
        };
        match result {
            Ok(Some(receipt)) => *self = Self::Committed(receipt),
            Ok(None) => {
                // Keep this certain absence even when the read consumed the
                // last unit. A later budget refusal cannot turn it into Unknown.
                *self = if terminal_refusal || work_units_used >= RL08_RETRY_WORK_UNITS_MAX {
                    Self::Absent
                } else {
                    Self::Ready {
                        absence_proven: true,
                    }
                };
            }
            Err(ItemMintError::ConflictingCause | ItemMintError::ConflictingCandidate) => {
                *self = Self::Conflict;
            }
            Err(
                ItemMintError::InvalidInput
                | ItemMintError::CapacityExceeded
                | ItemMintError::WorkBudgetExhausted
                | ItemMintError::AuthorityRejected
                | ItemMintError::Unavailable(_),
            ) => {}
        }
    }
}

impl PendingSourceCorpse {
    pub fn request(
        native: &crate::content::native_gameplay::NativeGameplayState,
        begin: &SourceCreatureDeathSeal,
    ) -> Result<ItemMintRequest, ()> {
        let corpse_key = begin.uncredited_corpse_item_key().ok_or(())?;
        if native.source_digest() != begin.content_digest() {
            return Err(());
        }
        let row = native
            .reward_table()
            .row(begin.definition_key())
            .map_err(|_| ())?;
        let corpse = row.corpse_item.as_ref().ok_or(())?;
        if corpse.production_key != corpse_key {
            return Err(());
        }
        let item = TypedDefinitionRef {
            family: corpse.family.clone(),
            production_key: corpse.production_key.clone(),
            revision_ref: corpse.revision_ref.clone(),
        };
        let cause = ItemMintCause::from_creature_death(
            begin.death_key(),
            item.clone(),
            CORPSE_MATERIALIZATION_PURPOSE_KEY.into(),
            0,
        )
        .map_err(|_| ())?;
        let digest_text = |digest: [u8; 32]| {
            format!(
                "sha256:{}",
                digest
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>()
            )
        };
        let at = begin.position();
        let mut spatial_position = Vec::with_capacity(10);
        spatial_position.extend_from_slice(&at.x.to_be_bytes());
        spatial_position.extend_from_slice(&at.y.to_be_bytes());
        spatial_position.extend_from_slice(&at.floor.to_be_bytes());
        Ok(ItemMintRequest {
            cause,
            item,
            quantity: 1,
            ground: GroundPlacement {
                spatial_position,
                corpse_ref: crate::durability::party_kill_xp::encode_death_key(begin.death_key()),
                map_revision: digest_text(begin.map_digest()),
                content_revision: digest_text(begin.content_digest()),
                native_room_placement_context: begin.frame_digest().to_vec(),
            },
            content_revision: digest_text(begin.content_digest()),
            ruleset_revision: crate::interaction_chest_use::entry_chest::RULESET_REVISION.into(),
            sim_revision: crate::interaction_chest_use::entry_chest::SIM_REVISION.into(),
        })
    }

    pub fn new(completed: SourceCreatureDeathCompletion, request: ItemMintRequest) -> Self {
        Self {
            completed,
            request,
            candidate: None,
            mint: SourceCorpseMint::Ready {
                absence_proven: false,
            },
            rotten_loot: None,
            children: Vec::new(),
        }
    }

    // This private step attaches retained data after the canonical completion. The physical
    // SourceCorpseMintProof::freeze independently validates it against that completion and the
    // exact native item requests before SQL, so attachment must not discard the completion.
    pub fn with_rotten_loot(mut self, source: BakragoreDeathLoot) -> Self {
        self.rotten_loot = Some(source);
        self
    }
}
