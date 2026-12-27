//! A field is inspected once for an actual STEP destination. Periodic standing
//! reads only pause existing DOT; they never install or refresh an entry condition.

use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition};
use crate::gameplay_transport::host::{MovementHost, MovementOwner};
#[cfg(any(test, feature = "test-support"))]
use crate::movement::CardinalStep;
#[cfg(any(test, feature = "test-support"))]
use crate::gameplay_transport::paced_movement::FieldStepTurn;
#[cfg(any(test, feature = "test-support"))]
use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::MovementWitness;

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static FIELD_STEP_BEFORE_RESUME:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
    pub static FIELD_STEP_READ:
        std::cell::Cell<Option<(std::sync::Arc<tokio::sync::Notify>, std::sync::Arc<tokio::sync::Notify>)>>;
}

pub fn atrad_fire() -> MovementLocalPosition {
    let (x, y, floor) = CONTACT.atrad;
    MovementLocalPosition { x, y, floor }
}

pub fn environment_contact(
    source: &crate::content::native_gameplay::NativeGameplayState,
    recipe: &crate::content::field_condition::QualifiedFieldCondition,
    external_id: &str,
    identity: &str,
) -> Option<oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::NonPlayerFieldContact> {
    let definition = oteryn_gameplay_foundation::foundation::condition::ConditionDefinition::new(
        &format!("native.field.i{external_id}"),
        1,
        recipe.condition_values().ok()??,
    )?;
    Some(oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::NonPlayerFieldContact {
        origin: oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::NonPlayerFieldOrigin::Environment,
        source: format!("environment:field:{identity}"),
        definition,
        element: recipe.element().ok()?,
        content: source.source_digest(),
    })
}

/// Bundle base placements have no durable Ground receipt. Qualify the fixed field
/// from the visible, top-level stack of the current bundle and its pinned Item profile.
pub fn bundle_environment_contact(
    cells: &crate::content::NativeEntryMovementCells,
    runtime: &ChannelRuntimeV1,
    source: &crate::content::native_gameplay::NativeGameplayState,
    destination: MovementLocalPosition,
) -> Option<oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::NonPlayerFieldContact> {
    use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
    use crate::map::boot::BundleCollisionIndexExt;
    use crate::map::view::EntrySource;
    use crate::map::view::compose_tile;
    use oteryn_protocol_oteryn::world_map::MapDefinition;

    let NativeMovementCollisionIndex::Bundle(index) = cells.index() else {
        return None;
    };
    if source.source_digest() != runtime.content_pin().server_artifact_digest() {
        return None;
    }
    let map = index.map();
    let pos = crate::content::bundle_spell_tiles::tile_pos(crate::content::LogicalCell {
        x: destination.x,
        y: destination.y,
        z: destination.floor.into(),
    })?;
    if map.zone_flags(pos)?.1 {
        return None;
    }
    // Atrad's hideout uses the permanent fire from the native base map.
    let field = if destination == atrad_fire() {
        CONTACT.fire
    } else {
        CONTACT.environment_energy_field
    };
    let external_id = field.strip_prefix("oteryn:item.tibia.i")?;
    let index = source.item_index()?;
    let revision = index.revision(field)?;
    let definition_ref = index.definition_ref("Item", field, revision)?;
    let tile = compose_tile(&map.overlay, &map.facts, pos).ok()??;
    let placement = tile.entries.iter().find_map(|entry| match entry.source {
        EntrySource::Base {
            placement_key,
            movable: false,
            ..
        } if entry.facts.definition == MapDefinition::Item(definition_ref) => Some(placement_key),
        _ => None,
    })?;
    let policy = source.item_policy(field, revision)?;
    environment_contact(
        source,
        policy.record().attributes.field_condition.as_ref()?,
        external_id,
        &format!("bundle:{placement}"),
    )
}

pub struct CurrentFieldCreator {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub lease: u64,
    pub level: u32,
}

impl<H: MovementHost> MovementOwner<'_, '_, '_, '_, H> {
    #[cfg(any(test, feature = "test-support"))]
    pub async fn acquire_field_step_pass(
        &self,
    ) -> Result<
        crate::durability::IssuedSemanticPass,
        oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal,
    > {
        oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(
            self.root,
        )
        .retry_unavailable(async || {
            use crate::durability::CheckoutOutcome;
            use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal;
            match self.checkout_field_step_pass().checkout_outcome() {
                CheckoutOutcome::Acquired(pass) => Ok(pass),
                CheckoutOutcome::Busy(_) => Err(AdmissionRefusal::Unavailable),
                CheckoutOutcome::Failed(error) => {
                    oteryn_gameplay_dispatch_core::gameplay_transport::report_checkout_failure(
                        &error,
                    );
                    Err(AdmissionRefusal::Rejected)
                }
            }
        })
        .await
    }

    #[cfg(any(test, feature = "test-support"))]
    #[allow(
        clippy::too_many_arguments,
        reason = "preserves the field-only test entry point"
    )]
    pub async fn step_with_field_ingress<'owner>(
        &'owner self,
        turn: &mut Option<FieldStepTurn<'owner>>,
        pass: Result<
            crate::durability::IssuedSemanticPass,
            oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal,
        >,
        actor: ExactActorRef,
        session: GameSessionId,
        now_us: u64,
        direction: CardinalStep,
        blocking: &dyn crate::map::floor::CellBlocker,
        equipment_delta: Option<i32>,
        witness: Option<MovementWitness>,
    ) -> oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::actor_movement::StepInChannel
    {
        self.host
            .step_with_field_publication(
                turn,
                pass,
                actor,
                session,
                now_us,
                direction,
                blocking,
                equipment_delta,
                witness,
                None,
            )
            .await
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContactContent {
    pub environment_energy_field: &'static str,
    pub atrad: (i32, i32, i16),
    pub fire: &'static str,
    #[serde(borrow)]
    pub safe: Vec<&'static str>,
    #[serde(borrow)]
    pub no_pvp_removal: Vec<&'static str>,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static CONTACT: std::sync::LazyLock<ContactContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/combat/field-contact.json"
    ))
    .expect("invalid combat/field-contact content")
});

#[test]
pub fn load_contact_content() {
    assert!(!CONTACT.environment_energy_field.is_empty());
}
