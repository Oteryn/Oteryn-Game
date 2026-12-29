//! Offer only the composed appearance path with admitted cosmetics available.

use oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::OfferedCapability;
use oteryn_protocol_oteryn::appearance::content_revision::CAPABILITY_APPEARANCE_CONTENT_REVISION_V1;
use oteryn_protocol_oteryn::appearance::familiar::CAPABILITY_FAMILIAR_APPEARANCE_V1;
use oteryn_protocol_oteryn::appearance::{
    CAPABILITY_APPEARANCE_V1, CAPABILITY_EMPTY_OUTFIT_V1, CAPABILITY_FORGE_CREATURE_V1,
};
use oteryn_protocol_oteryn::cyclopedia_character::CAPABILITY_CYCLOPEDIA_CHARACTER_V1;
use oteryn_protocol_oteryn::cyclopedia_character::gallery::owned::CAPABILITY as GALLERY_CAPABILITY;

pub fn offered(base: &[OfferedCapability], available: bool) -> Vec<OfferedCapability> {
    let mut result: Vec<_> = base
        .iter()
        .copied()
        .filter(|c| {
            c.id != CAPABILITY_APPEARANCE_V1
                && c.id != CAPABILITY_FAMILIAR_APPEARANCE_V1
                && c.id != CAPABILITY_APPEARANCE_CONTENT_REVISION_V1
                && c.id != CAPABILITY_FORGE_CREATURE_V1
                && c.id != CAPABILITY_EMPTY_OUTFIT_V1
                && c.id != GALLERY_CAPABILITY
                && c.id != oteryn_protocol_oteryn::actor_motion::CAPABILITY_ACTOR_MOTION_V1
        })
        .collect();
    if available {
        let at = result.partition_point(|c| c.id < CAPABILITY_APPEARANCE_V1);
        result.insert(
            at,
            OfferedCapability {
                id: CAPABILITY_APPEARANCE_V1,
                requires: &[6],
            },
        );
    }
    if available {
        let at = result.partition_point(|c| c.id < CAPABILITY_FORGE_CREATURE_V1);
        result.insert(
            at,
            OfferedCapability {
                id: CAPABILITY_FORGE_CREATURE_V1,
                requires: &[6, 25],
            },
        );
    }
    if available {
        let at = result.partition_point(|c| c.id < CAPABILITY_EMPTY_OUTFIT_V1);
        result.insert(
            at,
            OfferedCapability {
                id: CAPABILITY_EMPTY_OUTFIT_V1,
                requires: &[6, 25],
            },
        );
    }
    if available {
        let id = oteryn_protocol_oteryn::actor_motion::CAPABILITY_ACTOR_MOTION_V1;
        let at = result.partition_point(|c| c.id < id);
        result.insert(
            at,
            OfferedCapability {
                id,
                requires: &[6, 13, 25],
            },
        );
    }
    if available
        && result
            .iter()
            .any(|offer| offer.id == CAPABILITY_CYCLOPEDIA_CHARACTER_V1)
    {
        let at = result.partition_point(|c| c.id < GALLERY_CAPABILITY);
        result.insert(
            at,
            OfferedCapability {
                id: GALLERY_CAPABILITY,
                requires: &[CAPABILITY_CYCLOPEDIA_CHARACTER_V1],
            },
        );
    }
    if available {
        let at = result.partition_point(|c| c.id < CAPABILITY_FAMILIAR_APPEARANCE_V1);
        result.insert(
            at,
            OfferedCapability {
                id: CAPABILITY_FAMILIAR_APPEARANCE_V1,
                requires: &[CAPABILITY_APPEARANCE_V1],
            },
        );
    }
    if available {
        let at = result.partition_point(|c| c.id < CAPABILITY_APPEARANCE_CONTENT_REVISION_V1);
        result.insert(
            at,
            OfferedCapability {
                id: CAPABILITY_APPEARANCE_CONTENT_REVISION_V1,
                requires: &[CAPABILITY_APPEARANCE_V1],
            },
        );
    }
    result
}
