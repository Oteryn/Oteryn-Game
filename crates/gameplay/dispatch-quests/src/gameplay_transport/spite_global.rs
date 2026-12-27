//! The registered source GlobalEvent belongs to the actual scope owner, not a
//! boss or a Player. Deadlines use its monotonic execution clock, never SQL UTC.

use crate::foundation::ChannelRuntimeV1;

#[allow(clippy::result_unit_err)]
pub fn source_cutoff(runtime: &ChannelRuntimeV1, now_us: u64) -> Result<u64, ()> {
    Ok(
        match runtime.next_source_creature_death().map_err(|_| ())? {
            Some(notice) => notice.enqueued_at_us().ok_or(())?.min(now_us),
            None => now_us,
        },
    )
}
