//! Whether a player who stands in a House may stay there.
use super::*;
use crate::domain::CharacterId;
use crate::durability::db::commit_semantic_read;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HouseResidentAccess {
    Keeps,
    Lost,
    /// The House is closed for a while, or the answer is not available.
    Unknown,
}

impl DurabilityRoot {
    /// Reads the committed lists once. The owner, guests of any list and staff who may edit
    /// Houses keep their place (Crystal `House::getHouseAccessLevel`).
    pub async fn house_resident_access(
        &self,
        house: &HouseId,
        character: CharacterId,
    ) -> Result<HouseResidentAccess, DurabilityError> {
        let house = house.clone();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |pass, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(pass, deadline).await?;
                    // An open House without a role row is the only proof of lost access.
                    let (open, role): (bool, bool) = sqlx::query_as(
                        "SELECT EXISTS(SELECT 1 FROM game_house_properties
                                WHERE world_id=encode($1,'hex')::uuid AND house_key=$2
                                AND content_fence_operation IS NULL AND state NOT IN(5,6)),
                            EXISTS(SELECT 1 FROM game_house_access_observed(
                                encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid)
                                WHERE role IN('OWNER','SUBOWNER','GUEST'))",
                    )
                    .bind(house.world_id().as_bytes().as_slice())
                    .bind(house.house_key())
                    .bind(character.as_bytes().as_slice())
                    .fetch_one(&mut *tx)
                    .await?;
                    let access = if role {
                        HouseResidentAccess::Keeps
                    } else if !open {
                        HouseResidentAccess::Unknown
                    } else if super::super::spell_familiar_group::read(&mut tx, character)
                        .await?
                        .is_some_and(|group| group.flag("canedithouses") == Some(true))
                    {
                        HouseResidentAccess::Keeps
                    } else {
                        HouseResidentAccess::Lost
                    };
                    commit_semantic_read(tx, deadline).await?;
                    Ok(access)
                })
            })
            .await
    }
}
