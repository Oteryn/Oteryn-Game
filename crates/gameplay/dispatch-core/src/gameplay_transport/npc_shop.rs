//! Core part of `gameplay_transport::npc_shop`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

pub fn receipt_query_selected(
    selected: super::capabilities::SelectedCapabilities,
    payload: &[u8],
) -> bool {
    use oteryn_protocol_oteryn::npc_shop as wire;
    selected.contains(wire::CAPABILITY_NPC_SHOP_RECEIPT_V1)
        && payload.first() == Some(&wire::SHOP_RECEIPT_QUERY_TAG)
}
