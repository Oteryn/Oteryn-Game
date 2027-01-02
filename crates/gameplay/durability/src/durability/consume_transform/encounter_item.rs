//! One carried Item spent on the creature or object of a running encounter. The encounter
//! checks its own rules first; this owner only proves the Item and takes it once.
use super::*;

/// The receipt recipe of every such use.
pub const RECIPE: &str = "oteryn:encounter.item-use";

pub(super) fn prepare(
    request: &ConsumeTransformRequest,
    definition: &TypedDefinitionRef,
    item: &str,
) -> Option<ActionPlan> {
    (definition.production_key == item && request.target.is_none()).then(|| ActionPlan {
        recipe: RECIPE.into(),
        outputs: Vec::new(),
        consume_source: true,
        source_count: 1,
        effects: json!({ "item": item }),
        extra_inputs: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foundation::{CommandId, CommandRef, GameSessionId};

    #[test]
    fn only_the_accepted_item_is_taken() -> Result<(), &'static str> {
        let session = [7, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 7];
        let session = GameSessionId::decode(&session).map_err(|_| "session")?;
        let mut request = ConsumeTransformRequest {
            command: CommandRef::new(session, CommandId::new(1).map_err(|_| "command")?),
            source: [1; 16],
            target: None,
            intent: vec![1],
        };
        let carried = TypedDefinitionRef {
            family: "Item".into(),
            production_key: "oteryn:item.tibia.i25774".into(),
            revision_ref: "definition-r1".into(),
        };
        let plan = prepare(&request, &carried, "oteryn:item.tibia.i25774").ok_or("plan")?;
        assert!(plan.consume_source && plan.source_count == 1 && plan.outputs.is_empty());
        assert_eq!(plan.recipe, RECIPE);
        assert!(prepare(&request, &carried, "oteryn:item.tibia.i31203").is_none());
        request.target = Some([2; 16]);
        assert!(prepare(&request, &carried, "oteryn:item.tibia.i25774").is_none());
        Ok(())
    }
}
