use super::TestResult;
use crate::durability::DurabilityRoot;
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildFormula, BuildOccurrence, DurableBuildState,
};
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::runtime_scope_assignment::NodeIncarnationProof;
use crate::spell::mana_training::CompiledTrainingFormula;

struct HistoricalFormula<'a>(&'a CompiledTrainingFormula);

impl BuildFormula for HistoricalFormula<'_> {
    fn required(&self, vocation: &str, family: usize, level: u16) -> Option<u64> {
        if family != 0 || !(1..=1000).contains(&level) {
            return self.0.required(vocation, family, level);
        }
        let row = self
            .0
            .profile
            .vocations
            .iter()
            .find(|row| row.key == vocation)?;
        let multiplier = f64::from(row.mana_multiplier.parse::<f32>().ok()?);
        let value = f64::from(self.0.profile.magic_base) * multiplier.powf(f64::from(level - 1));
        (value < 9_223_372_036_854_775_808.0).then_some(value as u64)
    }

    fn digest(&self) -> [u8; 32] {
        self.0.digest()
    }

    fn content_revision(&self) -> &str {
        self.0.content_revision()
    }
}

/// Write a chain-consistent pre-b46 training receipt using its original arithmetic and binding shape.
pub(super) async fn training(
    owner: (
        &DurabilityRoot,
        &ReconciledCharacterAuthority<'_, '_>,
        &NodeIncarnationProof,
    ),
    pool: &sqlx::PgPool,
    fence: CurrentCharacterGameplayFence,
    occurrence: BuildOccurrence,
    formula: &CompiledTrainingFormula,
    magic: (u16, u64),
) -> TestResult {
    let (root, authority, node) = owner;
    let before = root
        .read_character_build_state(authority, fence.character_id)
        .await?;
    let after = DurableBuildState::new(before.vocation(), magic, before.skills())?;
    root.commit_character_build(
        authority,
        node,
        fence,
        BuildChangeRequest {
            occurrence,
            cause: BuildCause::Training,
            before,
            after,
            pruned_stance: None,
        },
        &HistoricalFormula(formula),
    )
    .await?;
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_character_build_receipts SET command_binding=substring(command_binding FROM octet_length(command_binding)-32) WHERE build_occurrence_id=encode($1,'hex')::uuid")
        .bind(occurrence.as_bytes().as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}
