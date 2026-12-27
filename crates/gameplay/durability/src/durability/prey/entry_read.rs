//! The stored Prey of an entering player, for combat while the write connection is busy.
//! This look takes no row lock, initializes no slot and decides no value.
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::character_progression::{
    CharacterProgressionError as Error, observe_session_fence,
};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::runtime_scope_assignment::NodeIncarnationProof;
use crate::durability::{DurabilityError, DurabilityRoot};
use oteryn_protocol_oteryn::prey::Reply;

impl DurabilityRoot {
    /// The slots as the last commit left them, and which of them are permanent. The second slot
    /// is shown without its Premium condition, which the live owner checks at every use.
    pub async fn observe_prey_state(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        catalogue: &super::PreyCatalogue,
    ) -> Result<(Reply, [bool; 3]), Error> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| Error::AuthorityRejected)?;
        let node = node.clone();
        let rules = catalogue.rules().clone();
        self.run_look_in_turn(recovery, move |tx| {
            Box::pin(async move {
                let account = match observe_session_fence(tx, &fence, &node).await? {
                    Ok(account) => account,
                    Err(error) => return Ok(Err(error)),
                };
                let character = fence.character_id.as_bytes();
                let targets: Vec<i16> = sqlx::query_scalar(
                    "SELECT target FROM game_account_prey_unlocks \
                     WHERE account_id=$1::text::uuid AND world_id=encode($2,'hex')::uuid \
                       AND unlock_kind='PREY_SLOT_PERMANENT' ORDER BY target LIMIT 3",
                )
                .bind(&account)
                .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
                .fetch_all(&mut **tx)
                .await?;
                let mut permanent = [false; 3];
                for target in targets {
                    *usize::try_from(target)
                        .ok()
                        .and_then(|target| target.checked_sub(1))
                        .and_then(|index| permanent.get_mut(index))
                        .ok_or(DurabilityError::InvalidStoredState)? = true;
                }
                let (level, vocation, expansion): (i64, Option<String>, bool) = sqlx::query_as(
                    "SELECT p.level, b.vocation, \
                        EXISTS(SELECT 1 FROM game_character_prey_expansions e \
                            WHERE e.character_id=p.character_id) \
                     FROM game_character_progression_state p \
                     LEFT JOIN game_character_build_state b ON b.character_id=p.character_id \
                     WHERE p.character_id=encode($1,'hex')::uuid",
                )
                .bind(character.as_slice())
                .fetch_one(&mut **tx)
                .await?;
                let level =
                    u32::try_from(level).map_err(|_| DurabilityError::InvalidStoredState)?;
                let eligible = vocation.is_some_and(|name| !name.is_empty() && name != "none");
                let rows = sqlx::query(
                    "SELECT * FROM game_character_prey_slots \
                     WHERE character_id=encode($1,'hex')::uuid ORDER BY slot LIMIT 3",
                )
                .bind(character.as_slice())
                .fetch_all(&mut **tx)
                .await?;
                // Combat reads no wildcards, and no command is answered from this state.
                let (mut reply, _) = super::storage::project(rows, 0, level, expansion, &rules)?;
                super::command::mask_locked(
                    &mut reply,
                    &[eligible, eligible, eligible && permanent[2]],
                );
                Ok(Ok((reply, permanent)))
            })
        })
        .await?
    }
}
