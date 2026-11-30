//! Validate the request-scoped owned gallery reply before updating the panel.
use oteryn_client_runtime::cyclopedia_character::gallery::{
    Kind,
    owned::{Page, Query, Source},
};

pub(super) fn decode(payload: &[u8], query: Query) -> Option<Page> {
    let page = Page::decode(payload).ok()?;
    (page.gallery.offset == query.offset
        && query.outfit_source.is_none_or(|source| {
            page.gallery
                .entries
                .iter()
                .zip(&page.sources)
                .all(|(entry, mask)| entry.kind == Kind::Outfit && mask & source as u8 != 0)
        }))
    .then_some(page)
}

pub(super) const SOURCES: [(Source, &str); 8] = [
    (Source::Starter, "Starter"),
    (Source::Quest, "Quest"),
    (Source::Store, "Store"),
    (Source::Npc, "NPC"),
    (Source::Taming, "Taming"),
    (Source::Item, "Item"),
    (Source::TaskBoard, "Task Board"),
    (Source::FamiliarGrant, "Familiar Grant"),
];

pub(super) fn ownership_label(mask: u8) -> String {
    let sources = SOURCES
        .into_iter()
        .filter_map(|(source, name)| (mask & source as u8 != 0).then_some(name))
        .collect::<Vec<_>>()
        .join(", ");
    format!("Owned · {sources}")
}

#[cfg(test)]
#[test]
fn gap_0611_owned_gallery_rejects_a_reply_for_another_source_or_page() -> Result<(), &'static str> {
    use oteryn_client_runtime::cyclopedia_character::gallery::{self, Entry, owned::Source};

    let payload = Page {
        gallery: gallery::Page {
            offset: 0,
            total: 1,
            entries: vec![Entry {
                kind: Kind::Outfit,
                key: "knight".into(),
                look_type: 128,
            }],
        },
        sources: vec![Source::Starter as u8 | Source::Quest as u8],
    }
    .encode()
    .map_err(|_| "encode owned page")?;
    let query = Query {
        offset: 0,
        outfit_source: Some(Source::Quest),
    };
    assert!(decode(&payload, query).is_some());
    assert!(decode(&payload, Query { offset: 1, ..query }).is_none());
    assert!(
        decode(
            &payload,
            Query {
                outfit_source: Some(Source::Store),
                ..query
            },
        )
        .is_none()
    );
    Ok(())
}
