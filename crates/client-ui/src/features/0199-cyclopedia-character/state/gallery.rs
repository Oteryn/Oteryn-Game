use super::{CyclopediaCharacterPanel, Intent};
use oteryn_client_runtime::{
    cyclopedia_character::gallery::{
        self as wire, Entry, Kind, Page,
        owned::{Query, Source},
    },
    raw_feature::{CommandStatus, FeatureCommand, GatedCommandResult},
};
#[path = "../../0611-cyclopedia-owned-gallery/protocol.rs"]
mod owned;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Gallery {
    pub open: bool,
    pub page: Option<Page>,
    pub filter: Option<Kind>,
    pub search: String,
    pub pending_offset: Option<u16>,
    pub owned_selected: bool,
    pub outfit_source: Option<Source>,
    pub sources: Vec<u8>,
    pub(super) pending_owned: Option<Query>,
}
impl Gallery {
    pub fn cancel_request(&mut self) {
        self.pending_offset = None;
        self.pending_owned = None;
    }

    pub fn source_filters() -> impl Iterator<Item = (Option<Source>, &'static str)> {
        std::iter::once((None, "All")).chain(
            owned::SOURCES
                .into_iter()
                .filter(|(source, _)| *source != Source::FamiliarGrant)
                .map(|(source, name)| (Some(source), name)),
        )
    }

    pub fn ownership_label(&self, entry: &Entry) -> Option<String> {
        let index = self
            .page
            .as_ref()?
            .entries
            .iter()
            .position(|row| row == entry)?;
        self.sources.get(index).copied().map(owned::ownership_label)
    }

    pub fn display_name(entry: &Entry) -> String {
        let slug = entry
            .key
            .rsplit([':', '/', '.'])
            .next()
            .unwrap_or(&entry.key);
        let words: Vec<_> = slug
            .split(|ch: char| ch == '_' || ch == '-' || ch.is_whitespace())
            .filter_map(|word| {
                let mut chars = word.chars();
                let first = chars.next()?;
                Some(format!("{}{}", first.to_uppercase(), chars.as_str()))
            })
            .collect();
        if words.is_empty() {
            format!("Appearance {}", entry.look_type)
        } else {
            words.join(" ")
        }
    }

    pub fn rows(&self) -> Vec<&Entry> {
        let search = self.search.trim().to_lowercase();
        self.page.as_ref().map_or_else(Vec::new, |page| {
            page.entries
                .iter()
                .filter(|entry| {
                    self.filter.is_none_or(|kind| kind == entry.kind)
                        && (entry.key.to_lowercase().contains(&search)
                            || Self::display_name(entry).to_lowercase().contains(&search))
                })
                .collect()
        })
    }
}
pub(super) fn request(p: &mut CyclopediaCharacterPanel, intent: Intent) -> Option<FeatureCommand> {
    let (offset, outfit_source) = match intent {
        Intent::GalleryNext => {
            let page = p.gallery.page.as_ref()?;
            let next = page.offset.checked_add(wire::PAGE_SIZE as u16)?;
            if next >= page.total {
                return None;
            }
            (next, p.gallery.outfit_source)
        }
        Intent::GalleryPrevious if p.gallery.page.as_ref()?.offset == 0 => return None,
        Intent::GalleryPrevious => (
            p.gallery
                .page
                .as_ref()?
                .offset
                .saturating_sub(wire::PAGE_SIZE as u16),
            p.gallery.outfit_source,
        ),
        Intent::GallerySource(source) if p.gallery.owned_selected => (0, source),
        Intent::GallerySource(_) => return None,
        Intent::GalleryRefresh => (
            p.gallery.page.as_ref().map_or(0, |page| page.offset),
            p.gallery.outfit_source,
        ),
        _ => (0, None),
    };
    request_page(p, offset, outfit_source)
}

fn request_page(
    p: &mut CyclopediaCharacterPanel,
    offset: u16,
    outfit_source: Option<Source>,
) -> Option<FeatureCommand> {
    if p.target.is_some() {
        return None;
    }
    let owned = p.gallery.owned_selected.then_some(Query {
        offset,
        outfit_source,
    });
    p.gallery.pending_owned = owned;
    p.pending = true;
    p.gallery.pending_offset = Some(offset);
    p.command_kind = 388;
    p.feedback = None;
    Some(FeatureCommand {
        capability: 199,
        kind: 388,
        payload: owned.map_or_else(|| wire::request(offset), |query| query.encode().into()),
    })
}
pub(super) fn apply(p: &mut CyclopediaCharacterPanel, result: &GatedCommandResult) -> bool {
    let wanted = p.gallery.pending_offset.take();
    let query = p.gallery.pending_owned.take();
    if !p.pending {
        return false;
    }
    let Some(offset) = wanted else { return false };
    apply_reply(p, offset, query, result, false)
}

pub(super) fn apply_reply(
    p: &mut CyclopediaCharacterPanel,
    offset: u16,
    query: Option<Query>,
    result: &GatedCommandResult,
    keep_page_on_refusal: bool,
) -> bool {
    p.gallery.cancel_request();
    p.pending = false;
    let accepted = matches!(
        result.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    );
    let page = accepted
        .then(|| match query {
            Some(query) => {
                owned::decode(&result.payload, query).map(|page| (page.gallery, page.sources))
            }
            None => Page::decode(&result.payload)
                .ok()
                .map(|page| (page, Vec::new())),
        })
        .flatten()
        .filter(|(page, _)| page.offset == offset);
    let Some((page, sources)) = page else {
        if accepted || !keep_page_on_refusal {
            p.gallery.page = None;
            p.gallery.sources.clear();
        }
        p.feedback = Some(if accepted {
            "The server returned an invalid appearance gallery"
        } else {
            "The server refused the appearance gallery request"
        });
        return false;
    };
    p.gallery.page = Some(page);
    p.gallery.sources = sources;
    p.gallery.outfit_source = query.and_then(|query| query.outfit_source);
    p.feedback = None;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use wire::owned::Page as OwnedPage;

    #[test]
    fn failed_owned_gallery_reply_clears_stale_page_and_labels() -> Result<(), &'static str> {
        let confirmed = Page {
            offset: 0,
            total: wire::PAGE_SIZE as u16 + 1,
            entries: vec![
                Entry {
                    kind: Kind::Outfit,
                    key: "knight".into(),
                    look_type: 128,
                };
                wire::PAGE_SIZE
            ],
        };
        let payload = OwnedPage {
            gallery: confirmed.clone(),
            sources: vec![Source::Quest as u8; wire::PAGE_SIZE],
        }
        .encode()
        .map_err(|_| "encode first page")?;
        for (status, returned, feedback) in [
            (
                CommandStatus::Rejected,
                Vec::new(),
                "The server refused the appearance gallery request",
            ),
            (
                CommandStatus::Accepted,
                Vec::new(),
                "The server returned an invalid appearance gallery",
            ),
            (
                CommandStatus::Accepted,
                payload.clone(),
                "The server returned an invalid appearance gallery",
            ),
        ] {
            let mut panel = CyclopediaCharacterPanel {
                selected: true,
                ..Default::default()
            };
            panel.gallery.owned_selected = true;
            crate::cyclopedia_character::request(&mut panel, Intent::Appearances)
                .ok_or("gallery request")?;
            assert!(crate::cyclopedia_character::apply_result(
                &mut panel,
                &GatedCommandResult {
                    command_id: 1,
                    server_sequence: 1,
                    status: CommandStatus::Accepted,
                    payload: payload.clone(),
                },
            ));
            assert!(!panel.gallery.sources.is_empty());
            crate::cyclopedia_character::request(&mut panel, Intent::GalleryNext)
                .ok_or("next gallery page request")?;
            assert!(!crate::cyclopedia_character::apply_result(
                &mut panel,
                &GatedCommandResult {
                    command_id: 2,
                    server_sequence: 2,
                    status,
                    payload: returned,
                },
            ));
            assert_eq!(panel.feedback, Some(feedback));
            assert!(!panel.pending);
            assert!(panel.gallery.page.is_none());
            assert!(panel.gallery.sources.is_empty());
        }
        Ok(())
    }

    #[test]
    fn gap_0611_owned_gallery_keeps_the_servers_acquisition_sources() -> Result<(), &'static str> {
        let mut panel = CyclopediaCharacterPanel {
            selected: true,
            ..Default::default()
        };
        panel.gallery.owned_selected = true;
        let command = crate::cyclopedia_character::request(&mut panel, Intent::Appearances)
            .ok_or("gallery request")?;
        let page = Page {
            offset: 0,
            total: 1,
            entries: vec![Entry {
                kind: Kind::Outfit,
                key: "knight".into(),
                look_type: 128,
            }],
        };
        let payload = OwnedPage {
            gallery: page.clone(),
            sources: vec![Source::Starter as u8 | Source::Quest as u8],
        }
        .encode()
        .map_err(|_| "encode owned page")?;
        assert_eq!((command.capability, command.kind), (199, 388));
        assert!(crate::cyclopedia_character::apply_result(
            &mut panel,
            &GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload,
            }
        ));
        assert_eq!(panel.gallery.page, Some(page));
        assert_eq!(command.payload, [136, 0, 0, 0]);
        assert_eq!(
            panel.gallery.sources,
            [Source::Starter as u8 | Source::Quest as u8]
        );
        let source = Source::Quest;
        let filtered =
            crate::cyclopedia_character::request(&mut panel, Intent::GallerySource(Some(source)))
                .ok_or("source request")?;
        assert_eq!(filtered.payload, [136, 0, 0, source as u8]);
        let payload = OwnedPage {
            gallery: panel.gallery.page.clone().ok_or("confirmed page")?,
            sources: panel.gallery.sources.clone(),
        }
        .encode()
        .map_err(|_| "encode filtered page")?;
        assert!(crate::cyclopedia_character::apply_result(
            &mut panel,
            &GatedCommandResult {
                command_id: 2,
                server_sequence: 2,
                status: CommandStatus::DuplicateReplay,
                payload,
            }
        ));
        assert_eq!(panel.gallery.outfit_source, Some(source));
        Ok(())
    }

    #[test]
    fn familiar_ownership_requires_a_grant_from_the_owned_gallery() -> Result<(), &'static str> {
        let familiar = Entry {
            kind: Kind::Familiar,
            key: "oteryn:content.familiar.skullfrost".into(),
            look_type: 128,
        };
        let page = Page {
            offset: 0,
            total: 1,
            entries: vec![familiar.clone()],
        };
        for selected in [false, true] {
            let mut panel = CyclopediaCharacterPanel {
                selected: true,
                ..Default::default()
            };
            panel.gallery.owned_selected = selected;
            crate::cyclopedia_character::request(&mut panel, Intent::Appearances)
                .ok_or("gallery request")?;
            let payload = if selected {
                OwnedPage {
                    gallery: page.clone(),
                    sources: vec![Source::FamiliarGrant as u8],
                }
                .encode()
            } else {
                page.encode()
            }
            .map_err(|_| "encode familiar")?;
            assert!(crate::cyclopedia_character::apply_result(
                &mut panel,
                &GatedCommandResult {
                    command_id: 1,
                    server_sequence: 1,
                    status: CommandStatus::Accepted,
                    payload,
                }
            ));
            let label = panel.gallery.ownership_label(&familiar);
            if selected {
                let label = label.ok_or("missing ownership")?;
                assert!(label.contains("Owned") && label.contains("Familiar Grant"));
            } else {
                assert!(label.is_none());
            }
        }
        Ok(())
    }
}
