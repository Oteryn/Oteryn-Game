use super::TestResult;
use super::fixture::{Harness, debug, id};
use crate::combat_pickup::resolve_item_definition_facts;
use crate::content::CanonicalReferencePlayableContent;
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::item_loop_move::ItemLoopContent;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::{ItemDefinitionFacts, ItemWeightLookup, ItemWeightRefused};
use crate::durability::starter_grant::{StarterGrantOutcome, StarterTemplate};
use crate::gameplay_transport::connection::AdmittedSession;
use crate::interaction_chest_use::entry_chest;

pub(super) async fn grant_entry_backpack(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    admitted: AdmittedSession,
    fence: &crate::durability::item_transfer::CurrentCharacterItemFence,
    request: &crate::foundation::fresh_admission_durability::FreshAdmissionCommitRequestV1,
    content: &CanonicalReferencePlayableContent,
) -> TestResult {
    let facts = EntryContent(content);
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    assert!(
        h.root
            .record_content_activation(
                &crate::durability::content_activation::ContentActivationRequest {
                    world_id: admitted.world_id,
                    channel_id: admitted.channel_id,
                    activation_sequence: 1,
                    previous_sequence: None,
                    server_artifact_digest: facts.generation_digest(),
                    client_artifact_digest: [7; 32],
                    frame_binding_digest: [6; 32],
                }
            )
            .await
            .map_err(debug)?
    );
    h.root
        .initialize_admission_equipment(
            authority,
            &h.node,
            fence,
            facts.generation_digest(),
            request.operation(),
        )
        .await
        .map_err(debug)?;
    let template = StarterTemplate {
        definition: TypedDefinitionRef {
            family: "Item".into(),
            production_key: entry_chest::BACKPACK_ITEM.into(),
            revision_ref: entry_chest::DEFINITION_REVISION.into(),
        },
        ..StarterTemplate::main()
    };
    assert!(matches!(
        h.root
            .grant_starter_items(authority, &h.node, fence, &facts, &template)
            .await
            .map_err(debug)?,
        StarterGrantOutcome::Minted(_)
    ));
    Ok(())
}

struct EntryContent<'a>(&'a CanonicalReferencePlayableContent);

impl ItemWeightLookup for EntryContent<'_> {
    fn generation_digest(&self) -> [u8; 32] {
        [8; 32]
    }

    fn weight_of(&self, definition: &TypedDefinitionRef) -> Result<u32, ItemWeightRefused> {
        self.loop_facts(definition)
            .and_then(|facts| facts.weight)
            .ok_or(ItemWeightRefused::Unknown)
    }
}

impl ItemLoopContent for EntryContent<'_> {
    fn loop_content_digest(&self) -> [u8; 32] {
        self.generation_digest()
    }

    fn loop_facts(&self, definition: &TypedDefinitionRef) -> Option<ItemDefinitionFacts> {
        resolve_item_definition_facts(self.0, definition).ok()
    }
}
