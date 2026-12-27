//! The parts of a native profile turn that need no database: the facing, the source overlays, the
//! think root and the targets, waves and defences of the source monsters.
#[cfg(any(test, feature = "test-support"))]
use crate::content::QualifiedNativeEntryRoom;
use crate::content::native_gameplay::NativeGameplayState;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};
use oteryn_simulation_determinism::GameplayDecisionRoot;
#[cfg(any(test, feature = "test-support"))]
use std::sync::Arc;

pub mod bloodjaw_targeting;
pub mod memory_turn;
pub mod native_callbacks;
pub mod physical_spell;
pub mod retained;
pub mod rotten_area;
pub mod rotten_waves;
pub mod source_heals;
pub mod source_items;
pub mod turn;

pub fn publish_native_facing(
    runtime: &mut ChannelRuntimeV1,
    table: &crate::ai_think::CreatureAiTable,
    actor: ExactActorRef,
) {
    let Some(state) = table.state(actor) else {
        return;
    };
    if !state.profile().is_native() {
        return;
    }
    let Ok(expected) = runtime.read_actor_position(actor) else {
        return;
    };
    let facing = match state.attack_facing() {
        crate::movement::CardinalStep::North => crate::foundation::MovementFacing::North,
        crate::movement::CardinalStep::East => crate::foundation::MovementFacing::East,
        crate::movement::CardinalStep::South => crate::foundation::MovementFacing::South,
        crate::movement::CardinalStep::West => crate::foundation::MovementFacing::West,
        crate::movement::CardinalStep::NorthEast | crate::movement::CardinalStep::NorthWest => {
            crate::foundation::MovementFacing::North
        }
        crate::movement::CardinalStep::SouthEast | crate::movement::CardinalStep::SouthWest => {
            crate::foundation::MovementFacing::South
        }
    };
    if expected.facing() == Some(facing) {
        return;
    }
    // Publish the source AI turn through the same pose owner as ordinary turns.
    // This neither moves the actor nor changes its last translation revision.
    let _ = runtime
        .borrow_movement_position()
        .commit_turn(expected, facing);
}

// Source overlays admit only callbacks bound to the exact live creature and
// current native content; Soul War's overlay additionally requires an Instance.
pub fn accepts_source_overlay(
    runtime: &ChannelRuntimeV1,
    native: &NativeGameplayState,
    actor: ExactActorRef,
    ability: &crate::content::ProjectV2DefinitionRef,
) -> bool {
    if native.source_digest() != runtime.content_pin().server_artifact_digest() {
        return false;
    }
    let Ok(key) = runtime.current_live_creature_identity(actor) else {
        return false;
    };
    let Ok(key) = std::str::from_utf8(key) else {
        return false;
    };
    let mut records = native.creature_records(key);
    let Some(record) = records.next() else {
        return false;
    };
    records.next().is_none()
        && (native
            .omrafir_source_attacks(&record.profile.target)
            .is_some_and(|source| source.accepts_ability(ability))
            || (matches!(
                runtime.binding().runtime_scope(),
                crate::foundation::RuntimeScopeRefV1::Instance { .. }
            ) && native
                .soul_war_source_attacks(&record.profile.target)
                .is_some_and(|source| source.accepts_ability(ability))))
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    static NATIVE_PROFILE_TEST_SEED: [u8; 32];
}

#[cfg(any(test, feature = "test-support"))]
pub fn native_ai_seed_for_test(seed: [u8; 32]) -> [u8; 32] {
    NATIVE_PROFILE_TEST_SEED
        .try_with(|seed| *seed)
        .unwrap_or(seed)
}

#[cfg(any(test, feature = "test-support"))]
pub async fn with_native_ai_seed<T>(
    seed: [u8; 32],
    turn: impl std::future::Future<Output = T>,
) -> T {
    NATIVE_PROFILE_TEST_SEED.scope(seed, turn).await
}

#[cfg(any(test, feature = "test-support"))]
pub async fn with_main_native_ai_seed<T>(turn: impl std::future::Future<Output = T>) -> T {
    // Replay the native think sequence from main 294cc0a4.
    const SEED: [u8; 32] = [
        0x24, 0x71, 0x97, 0xb3, 0x23, 0x78, 0xb6, 0x60, 0xc0, 0x91, 0xe3, 0x4f, 0x45, 0x56, 0x0d,
        0x9d, 0xfa, 0x46, 0xa5, 0x46, 0x73, 0x01, 0x18, 0xe8, 0x6a, 0xe7, 0xb9, 0xca, 0x43, 0x3b,
        0x73, 0x75,
    ];
    with_native_ai_seed(SEED, turn).await
}

#[cfg(any(test, feature = "test-support"))]
pub fn native_owner_turn(
    room: &QualifiedNativeEntryRoom,
    phase: &'static str,
    class: &'static str,
) {
    use crate::content::bosses::activity_template::PinnedActivitySourceRoom;
    if matches!(
        room.pinned_activity_source_room(),
        Some(PinnedActivitySourceRoom::Primal | PinnedActivitySourceRoom::Bakragore)
    ) {
        let line = oteryn_error_codes::Line::new(
            oteryn_error_codes::Level::Info,
            "gameplay_transport",
            "native_owner_turn",
        )
        .field("phase", oteryn_error_codes::FieldValue::Token(phase))
        .field("class", oteryn_error_codes::FieldValue::Token(class));
        oteryn_error_codes::emit("oteryn-game-server", &line);
    }
}

pub fn native_think_root(native: &NativeGameplayState) -> GameplayDecisionRoot {
    let seed = native.source_digest();
    #[cfg(any(test, feature = "test-support"))]
    let seed = native_ai_seed_for_test(seed);
    GameplayDecisionRoot::from_bytes(seed)
}

pub type ProfileSqlResult = (
    Option<u64>,
    Vec<crate::ai_think::profile_schedule::ProfileAbilityProposal>,
    Vec<crate::foundation::ExactActorRef>,
    ProfileProgress,
);

pub enum ProfileProgress {
    Deferred,
    MonsterPushCommitted,
    /// A memory turn asks for this push to be written after its guards are released.
    MonsterPushPlanned(Box<crate::movement::monster_map::PlannedMonsterPush>),
    Complete,
}

pub const PROFILES_PER_PASS: usize = 32;

// Holds a profile pass right after its real holder checkout so a test can queue
// a foreground admission behind it.
#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static PROFILE_CHECKOUT_BARRIER:
        Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

pub enum ProfileTurnStop {
    MonsterPushCommitted,
    MonsterPushPlanned(Box<crate::movement::monster_map::PlannedMonsterPush>),
    Unavailable,
    Retry(crate::durability::HolderBusy),
    FreshCheckoutBusy(crate::durability::HolderBusy),
    GhuloshBeam(Option<Box<crate::durability::SemanticPassReturn<Option<ProfileSqlResult>>>>),
}

impl std::fmt::Debug for ProfileTurnStop {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::MonsterPushCommitted => "MonsterPushCommitted",
            Self::MonsterPushPlanned(_) => "MonsterPushPlanned",
            Self::Unavailable => "Unavailable",
            Self::Retry(_) => "Retry",
            Self::FreshCheckoutBusy(_) => "FreshCheckoutBusy",
            Self::GhuloshBeam(_) => "GhuloshBeam",
        })
    }
}

impl From<()> for ProfileTurnStop {
    fn from((): ()) -> Self {
        Self::Unavailable
    }
}

// The movement timer remains reserved until a fresh profile-cycle transaction
// observes the committed Ground receipt. A failed commit cannot publish a step.
pub async fn commit_prepared_monster_push(
    tx: sqlx::Transaction<'_, sqlx::Postgres>,
    ground: &oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::LoopGroundCache,
) -> Result<(), crate::durability::DurabilityError> {
    let _ground_change =
        oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::GroundChange(Some(ground));
    tx.commit()
        .await
        .map_err(crate::durability::DurabilityError::from)
}
