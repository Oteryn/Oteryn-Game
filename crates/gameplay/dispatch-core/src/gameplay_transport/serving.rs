//! Core part of `gameplay_transport::serving`, moved unchanged from `oteryn-gameplay-dispatch`.

/// Constructed only here after the listener and physical owner jobs have joined
/// (or been dropped) and the shared input gate has drained. A disabled ready
/// guard or a source-cycle cancellation alone cannot construct this proof.
pub struct QuiescedKillOwners(pub ());
