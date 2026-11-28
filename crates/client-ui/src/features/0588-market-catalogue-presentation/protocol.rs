//! Capability 588 adds optional artwork to the existing Market catalogue projection.
use super::Ware;

pub(super) fn retain_negotiated_artwork(items: &mut [Ware], selected: bool) {
    if !selected {
        for item in items {
            item.appearance = None;
        }
    }
}

#[test]
fn gap_0588_market_catalogue_presentation_retains_artwork_only_when_selected()
-> Result<(), &'static str> {
    use oteryn_client_runtime::market::market_details::Artwork;
    use std::num::NonZeroU16;

    let artwork = Artwork {
        catalogue_digest: [7; 32],
        object_appearance_id: NonZeroU16::new(3031).ok_or("object appearance")?,
    };
    let mut items = [Ware {
        definition: 42,
        name: "Gold Coin".into(),
        categories: vec![],
        vocations: None,
        level: None,
        forge_class: None,
        depot_units: 0,
        appearance: Some(artwork.clone()),
    }];
    retain_negotiated_artwork(&mut items, true);
    assert_eq!(items[0].appearance.as_ref(), Some(&artwork));
    retain_negotiated_artwork(&mut items, false);
    assert_eq!(items[0].appearance, None);
    Ok(())
}
