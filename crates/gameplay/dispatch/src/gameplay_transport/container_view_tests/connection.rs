use super::super::super::capabilities::{OfferedCapability, SelectedCapabilities};
use super::super::super::connection::{
    AdmissionRefusal, AdmittedSession, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAttempt,
    FreshAdmissionAuthority, IDLE_LIVENESS, SessionContinuity, StepOutcome, UseCommand, UseOutcome,
    serve_admitted,
};
use super::super::super::item_view::ItemViewSnapshotDomain;
use super::super::super::world_spatial::{
    CAPABILITY_WORLD_SPATIAL_ENTITIES, EntityDetail, EntityKind, EntityRef,
    PLACEHOLDER_ACTOR_DIRECTION, PLACEHOLDER_APPEARANCE_REF, PLACEHOLDER_HEALTH_PERCENT,
    STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY, StepDirection, WorldSpatialEntitiesSnapshot,
    WorldSpatialEntity, WorldSpatialObservation, encode_visibility_snapshot,
};
use super::*;
use crate::foundation::{
    ChannelId, CommandStatus, DomainSnapshot, ExactActorRef, GameSessionId, WorldId,
    encode_command_result, encode_single_chunk_snapshot, encode_state_delta,
};
use crate::gameplay_transport::world_spatial::ActorPosition;
use oteryn_protocol_oteryn::container_tree::{
    CAPABILITY_CONTAINER_TREE_V1, CAPABILITY_CONTAINER_TREE_V1_REQUIRES,
    COMMAND_TYPE_CONTAINER_VIEW_INTENT, encode_container_view_intent, encode_container_view_result,
};
use oteryn_protocol_oteryn::item_view::{
    CAPABILITY_ITEM_EQUIP_DROP_V1, CAPABILITY_ITEM_EQUIP_DROP_V1_REQUIRES,
    CAPABILITY_ITEM_VIEW_MOVE_V1, CAPABILITY_ITEM_VIEW_MOVE_V1_REQUIRES,
};
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
    STATE_DOMAIN_WORLD_OBJECT_OVERLAY, UseDisposition, WorldObjectTarget, encode_use_item_intent,
    encode_use_result,
};
use oteryn_protocol_oteryn::{ClientCommandValue, encode_client_command};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::error::Error;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

type TestResult = Result<(), Box<dyn Error>>;

const fn uuid_v7(tag: u8) -> [u8; 16] {
    let mut bytes = [tag; 16];
    bytes[6] = 0x70 | (tag & 0x0f);
    bytes[8] = 0x80 | (tag & 0x3f);
    bytes
}

const HERE: ActorPosition = ActorPosition {
    x: 10,
    y: 10,
    floor: 7,
};
const OFFERED: &[OfferedCapability] = &[
    OfferedCapability {
        id: CAPABILITY_ITEM_VIEW_MOVE_V1,
        requires: CAPABILITY_ITEM_VIEW_MOVE_V1_REQUIRES,
    },
    OfferedCapability {
        id: CAPABILITY_WORLD_SPATIAL_ENTITIES,
        requires: &[],
    },
    OfferedCapability {
        id: CAPABILITY_ITEM_EQUIP_DROP_V1,
        requires: CAPABILITY_ITEM_EQUIP_DROP_V1_REQUIRES,
    },
    OfferedCapability {
        id: CAPABILITY_CONTAINER_TREE_V1,
        requires: CAPABILITY_CONTAINER_TREE_V1_REQUIRES,
    },
    OfferedCapability {
        id: 49,
        requires: &[],
    },
    OfferedCapability {
        id: oteryn_protocol_oteryn::browse_field::CAPABILITY_BROWSE_FIELD_V1,
        requires: &[4, 14],
    },
    OfferedCapability {
        id: oteryn_protocol_oteryn::container_tree::CAPABILITY_HOUSE_CONTAINER_CAPACITY_V2,
        requires: &[14, 49],
    },
    OfferedCapability {
        id: 606,
        requires: &[4, 14],
    },
];

fn select(supported: &[u32]) -> SelectedCapabilities {
    SelectedCapabilities::select(OFFERED, supported).expect("select")
}
