//! Core part of `gameplay_transport::primal_pods`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::content::native_cell_lookup::BundleCollisionIndex;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::MovementLocalPosition;
use crate::foundation::RuntimeScopeRefV1;
use crate::map::boot::BundleCollisionIndexExt;
use crate::map::overlay::TilePos;
use std::sync::Arc;
use std::sync::Mutex;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PodRules {
    pub damage_time_ms: u64,
    pub spawn_time_ms: u64,
    pub damage_percent: u64,
    pub pod: u16,
    pub draw_blood: u16,
    pub teleport: u16,
    pub energy_hit: u16,
    pub damage_bonus: u64,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static POD_RULES: std::sync::LazyLock<PodRules> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/encounters/primal-pods.json"
    ))
    .expect("invalid primal-pods content")
});

#[test]
fn loads_pod_rules() {
    assert!(POD_RULES.damage_time_ms < POD_RULES.spawn_time_ms);
}

// data/items/items.xml:71987 (00ce02a5 pinned donor).

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Pin {
    pub scope: RuntimeScopeRefV1,
    pub generation: u64,
    pub content: [u8; 32],
    frame: [u8; 32],
    pub map: [u8; 32],
}

impl Pin {
    pub fn current(runtime: &ChannelRuntimeV1) -> Option<Self> {
        runtime.owner_fence().ok()?;
        Some(Self {
            scope: runtime.binding().runtime_scope(),
            generation: runtime.binding().scope_generation().get(),
            content: runtime.content_pin().server_artifact_digest(),
            frame: runtime.content_pin().frame_binding_digest(),
            map: runtime.content_pin().map_revision_digest(),
        })
    }
}

pub enum Projection {
    Bundle(BundleCollisionIndex),
    Source(Arc<super::source_volatile_items::SourceVolatileProjection>),
}

pub fn tile(position: MovementLocalPosition) -> Option<TilePos> {
    Some(TilePos {
        x: position.x.try_into().ok()?,
        y: position.y.try_into().ok()?,
        floor: i8::try_from(position.floor.checked_neg()?).ok()?,
    })
}

impl Projection {
    fn remove(&self, position: MovementLocalPosition, key: u64) -> bool {
        match self {
            Self::Source(projection) => projection.remove_pod(position, key),
            Self::Bundle(index) => tile(position).is_some_and(|position| {
                index
                    .map()
                    .facts
                    .remove_movement_item(position, key, POD_RULES.pod)
            }),
        }
    }
}

pub struct Impact {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub character: [u8; 16],
    pub lease: u64,
    pub amount: u32,
}

pub struct Pod {
    pub pin: Pin,
    pub projection: Projection,
    pub position: MovementLocalPosition,
    pub key: Option<u64>,
    pub created_ms: u64,
    pub impact: Option<Impact>,
}

impl Pod {
    pub fn consume(&mut self) -> bool {
        self.key
            .take()
            .is_some_and(|key| self.projection.remove(self.position, key))
    }
}

impl Drop for Pod {
    fn drop(&mut self) {
        self.consume();
    }
}

#[derive(Default)]
pub struct State(pub Mutex<Vec<Pod>>);
