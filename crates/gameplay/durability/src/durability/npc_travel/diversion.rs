//! Pick before map preflight, using the same occurrence that owns the receipt.
//! A repeated confirmation cannot reroll the port.
use super::{
    CharacterId, DurabilityError, DurabilityRoot, begin_semantic_transaction, commit_semantic_read,
};
use crate::durability::receipt_random::draw;

impl DurabilityRoot {
    pub async fn ferry_diversion(
        &self,
        character: CharacterId,
        occurrence: [u8; 16],
        service: &str,
        ports: usize,
    ) -> Result<Option<usize>, DurabilityError> {
        let Some(faces) = oteryn_gameplay_content::content::npc_catalogue::travel::ferry_network::diversion_one_in(service) else {
            return Ok(None);
        };
        let ports = u8::try_from(ports).map_err(|_| DurabilityError::InvalidStoredState)?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    let selected = if draw(
                        &mut tx,
                        character,
                        (occurrence, 0),
                        "ferry-diversion",
                        faces,
                    )
                    .await?
                        == 1
                    {
                        Some(usize::from(
                            draw(&mut tx, character, (occurrence, 1), "ferry-port", ports).await?
                                - 1,
                        ))
                    } else {
                        None
                    };
                    commit_semantic_read(tx, deadline).await?;
                    Ok(selected)
                })
            })
            .await
    }
}
