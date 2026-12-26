//! Core part of `gameplay_transport::character_progression_binding`, moved unchanged from `oteryn-gameplay-dispatch`.

/// Why an admitted session holds no progression binding (§1.5). Each is decided once, at
/// admission; the session's deaths then respawn non-durably and its kills award no XP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgressionUnbound {
    /// No row, and the Character has no valid progression initialization point.
    Uninitialized,
    /// The row's stored revisions are not the binding's.
    ContextMismatch,
    /// The row's `character_revision` is not the root revision of the session's fence.
    StaleRevision,
    /// The bounded rounds ended without a decision; the session is not input-eligible.
    InitializationUnavailable,
}

impl ProgressionUnbound {
    /// The `progression_unbound reason=` value of the admission log.
    pub const fn reason(self) -> &'static str {
        match self {
            Self::Uninitialized => "progression_uninitialized",
            Self::ContextMismatch => "progression_context_mismatch",
            Self::StaleRevision => "progression_stale_revision",
            Self::InitializationUnavailable => "progression_initialization_unavailable",
        }
    }
}
