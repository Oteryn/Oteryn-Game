// Shared by the Wheel and Familiar admission tests, which can run in different shards.
#[allow(
    dead_code,
    reason = "each admission test uses only part of the shared mTLS fixture"
)]
#[path = "../../../../../social/src/premium/test_producer.rs"]
pub(super) mod producer;
