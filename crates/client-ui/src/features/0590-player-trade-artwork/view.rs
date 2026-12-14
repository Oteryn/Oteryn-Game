use super::player_trade::Offer;

/// The item atlas selects variants by appearance, stack count and subtype.
pub fn offer_artwork(offer: Offer) -> Option<(u16, u32, u32)> {
    Some((offer.appearance_id?.get(), offer.count, offer.sub_type))
}
