//! Capability 804 gives the revision that an appearance change must name.
use super::*;

fn granted(digest: u8) -> wire::Catalogue {
    wire::Catalogue {
        context: wire::Context {
            content_generation: [1; 32],
            cosmetics_digest: [digest; 32],
        },
        root_revision: 4,
        selected: None,
        palette: vec![[255; 3]],
        outfits: vec![wire::OutfitOption {
            key: "knight".into(),
            look_type: 131,
            permitted_addons: 0,
        }],
        mounts: Vec::new(),
    }
}

fn revision(digest: u8, text: &str) -> Result<Vec<u8>, String> {
    ContentRevision {
        context: granted(digest).context,
        content_revision: text.into(),
    }
    .encode()
    .map_err(|error| format!("{error:?}"))
}

fn named(panel: &Panel) -> Result<String, String> {
    let sent = command(panel, Intent::Apply)?;
    wire::Change::decode(&sent.payload)
        .map(|change| change.content_revision)
        .map_err(|error| format!("{error:?}"))
}

#[test]
fn a_change_names_the_revision_of_the_shown_catalogue() -> Result<(), String> {
    for revision_first in [false, true] {
        let mut panel = Panel {
            selected: true,
            ..Panel::default()
        };
        if revision_first {
            content_revision(&mut panel, &revision(2, "r7")?);
            catalogue(&mut panel, granted(2));
        } else {
            catalogue(&mut panel, granted(2));
            assert!(command(&panel, Intent::Apply).is_err());
            content_revision(&mut panel, &revision(2, "r7")?);
        }
        assert_eq!(named(&panel)?, "r7");

        // A catalogue of other content must not borrow the old revision.
        catalogue(&mut panel, granted(3));
        assert!(command(&panel, Intent::Apply).is_err());
        content_revision(&mut panel, &revision(3, "r8")?);
        assert_eq!(named(&panel)?, "r8");

        content_revision(&mut panel, &[0xff]);
        assert!(command(&panel, Intent::Apply).is_err());
    }
    Ok(())
}
