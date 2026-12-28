//! The body of a dead creature between its death and the commit that mints its corpse, and the
//! body of a corpse whose time is over. Both follow memory while the list of the Channel is on.

use crate::content::ActiveGeneration;
use crate::domain::loot_data::LootDefinitionRef;
use crate::foundation::ChannelRuntimeV1;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::{
    native_item_appearance, pinned_index,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::world_spatial::{
    ChannelEntity, VisibleKind,
};
use oteryn_gameplay_entities::carrier::VisibleRuntimeActor;
use oteryn_protocol_oteryn::world_spatial::{ActorPosition, StepDirection};

/// `dead` as `corpse`, exactly as it is shown once that Item is bound: the same identity, position
/// and revision, so that the commit changes nothing on the screen. The Item does not exist yet, so opening the body is refused like that of every unbound corpse.
pub fn body(
    runtime: &ChannelRuntimeV1,
    generation: Option<&ActiveGeneration>,
    dead: &VisibleRuntimeActor,
    corpse: &LootDefinitionRef,
) -> Option<ChannelEntity> {
    let index = pinned_index(runtime, generation)?;
    let item_definition_ref =
        index.definition_ref(&corpse.family, &corpse.production_key, &corpse.revision_ref)?;
    let native_appearance_id = generation
        .filter(|generation| {
            generation.identity().client_artifact_digest()
                == runtime.content_pin().client_artifact_digest()
        })
        .and_then(ActiveGeneration::native_gameplay)
        .and_then(|native| {
            native_item_appearance(native, &corpse.production_key, &corpse.revision_ref)
        });
    Some(ChannelEntity {
        source_icons: oteryn_protocol_oteryn::world_spatial_entities::NativeCreatureIcons::default(
        ),
        motion: None,
        display_name: None,
        health_percent: 100,
        direction: StepDirection::South,
        kind: VisibleKind::Corpse {
            native_appearance_id,
            item_definition_ref,
        },
        identity: dead.actor.corpse_identity(),
        generation: 0,
        position: ActorPosition {
            x: dead.position.x,
            y: dead.position.y,
            floor: dead.position.floor,
        },
        revision: dead.revision,
    })
}

/// Memory does not know what a dead creature leaves: its own script still decides, or its slot was
/// given away while its kill waits. It is shown as without the list until the commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotKnown;
