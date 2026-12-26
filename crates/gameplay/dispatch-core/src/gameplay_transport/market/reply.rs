//! The reply of a Market mutation, as the command sends it and as its receipt sends it again.
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use oteryn_protocol_oteryn::market::{self as wire, MarketReply};

pub fn encode_mutation_reply(
    selected: SelectedCapabilities,
    reply: &MarketReply,
) -> Option<Vec<u8>> {
    // All mutation codes belong to MARKET_V1. Catalogue presentation is
    // separately negotiated and does not change the mutation reply format.
    if !selected.contains(wire::CAPABILITY_MARKET_V1)
        || !selected.contains(oteryn_protocol_oteryn::depot::CAPABILITY_DEPOT_V1)
    {
        return None;
    }
    wire::encode_reply(reply).ok()
}
