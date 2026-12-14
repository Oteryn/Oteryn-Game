use super::{WheelCommand, atelier::v2};

pub fn resolve(offer: v2::ReshapeOffer, take: bool) -> Option<WheelCommand> {
    WheelCommand::new(
        v2::COMMAND_TYPE_RESOLVE_RESHAPE,
        v2::encode_resolve(v2::ResolveReshape {
            offer: offer.id,
            take,
        }),
    )
}
