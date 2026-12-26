//! Historical pure private-channel rule fixture, compiled only for the original unit tests.
//! Production capability80 dispatch, metadata and delivery are owned by private_channel_world.
//! Keeping these assertions preserves lifecycle, invitation bounds and flood rule coverage;
//! the World PostgreSQL and runtime cases verify the current production path separately.
use super::*;
use oteryn_protocol_oteryn::chat::private_channel::{
    ChatChannelList, InvitedChannel, MAX_INVITED_PRIVATE_CHANNELS, MAX_PRIVATE_CHANNEL_INVITES,
    PrivateChannelIntent, PrivateChannelLine,
};

use oteryn_gameplay_dispatch_core::gameplay_transport::chat_intent::private_channel::{
    exclude, join, leave,
};

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "private_channel_tests.rs"]
mod tests;
