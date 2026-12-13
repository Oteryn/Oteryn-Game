//! The node's root-only qualification provisioning helper, mounted once in support so
//! every PostgreSQL shard can reach it whichever shard its callers land in.

#[allow(
    dead_code,
    reason = "callers use the served-policy provisioning entry point"
)]
#[path = "../../../../../../../apps/game-server/src/qualification_spell_character.rs"]
pub(in crate::gameplay_transport::postgres_tests) mod provision;
