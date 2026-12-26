//! The reply of a Market mutation, as the command sends it and as its receipt sends it again.
use super::host::SelectedCapabilities;
use oteryn_protocol_oteryn::market::{self as wire, MarketReply};

pub(in crate::gameplay_transport) fn encode_mutation_reply(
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
