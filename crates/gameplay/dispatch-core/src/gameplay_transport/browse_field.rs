//! Core part of `gameplay_transport::browse_field`, moved unchanged from `oteryn-gameplay-dispatch`.

tokio::task_local! {
    // The browse command can retry its own fences. A refresh defers its projection on a busy read.
    pub static PARK_ON_FENCE_CONTENTION: ();
}
