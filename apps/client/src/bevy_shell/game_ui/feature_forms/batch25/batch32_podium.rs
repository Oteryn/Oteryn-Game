//! The House podium window: the display it loads, a draft, its artwork, and saving it.
use super::{fits, id, pick, press, press_own, reads};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::{
        feature_forms::native::State,
        live_client_tests::{
            Live,
            batch17_script::{Answer, Played},
        },
    },
};
use oteryn_protocol_oteryn::{
    house_podium::{
        CAPABILITY_HOUSE_PODIUM_FLAGS_V1, CAPABILITY_HOUSE_PODIUM_V1, COMMAND_PROJECTION,
        COMMAND_QUERY, COMMAND_SET, DisplayFlags, Projection, SetRefusal, SetRequest, SetResult,
        preview::{Artwork, COMMAND_PREVIEW, Request},
    },
    house_wrap::{
        Action, CAPABILITY_HOUSE_FURNITURE_WRAP_V1, COMMAND_WRAP, Catalogue, CatalogueEntry,
        decode_catalogue_query,
    },
};

/// Capability 150 requires capability 49; the podiums are named by the furniture list.
const PLAIN: &[u32] = &[
    49,
    CAPABILITY_HOUSE_PODIUM_V1,
    CAPABILITY_HOUSE_FURNITURE_WRAP_V1,
];
const FLAGGED: &[u32] = &[
    49,
    CAPABILITY_HOUSE_PODIUM_V1,
    CAPABILITY_HOUSE_FURNITURE_WRAP_V1,
    CAPABILITY_HOUSE_PODIUM_FLAGS_V1,
];
const PODIUM: [u8; 16] = id(9);
const OUTFIT: &str = "oteryn:content.outfit.arena_champion_outfits";
const LOCKED: &str = "oteryn:content.mount.antelope";
const OWNED: &str = "oteryn:content.mount.arctic_unicorn";
const SOUTH: u8 = 2;
const WEST: u8 = 3;
const NO_MOUNT: DisplayFlags = DisplayFlags {
    show_platform: true,
    show_outfit: true,
    show_mount: false,
};

/// The podium the server holds, and what `house_podium::execute` (`dispatch-house`) answers.
struct Podium {
    display: Projection,
    flags: DisplayFlags,
    flagged: bool,
}

impl Podium {
    fn answer(&mut self, kind: u32, payload: &[u8]) -> Option<Vec<u8>> {
        match kind {
            COMMAND_WRAP => furniture(payload),
            COMMAND_QUERY | COMMAND_PROJECTION if payload == PODIUM => {
                if self.flagged {
                    Projection::encode_flagged(Some((&self.display, self.flags)))
                } else {
                    Projection::encode(Some(&self.display))
                }
            }
            COMMAND_PREVIEW => {
                let request = Request::decode(payload)?;
                Artwork::encode(Some(Artwork {
                    object: false,
                    direction: request.direction,
                    looks: [21, 21],
                }))
            }
            COMMAND_SET => {
                let (set, flags) = SetRequest::decode_selected(self.flagged, payload)?;
                if set.key != OWNED {
                    return Some(SetResult::Refused(SetRefusal::NotOwned).encode());
                }
                self.display.revision += 1;
                self.display.display_kind = set.display_kind;
                self.display.direction = set.direction;
                self.display.key = set.key;
                if let Some(flags) = flags {
                    self.flags = flags;
                }
                let revision = self.display.revision;
                Some(SetResult::Accepted { revision }.encode())
            }
            _ => None,
        }
    }
}

/// The furniture of the house: a chair on the first page and the podium on the second.
fn furniture(payload: &[u8]) -> Option<Vec<u8>> {
    let page = decode_catalogue_query(payload)?;
    let (item, name) = if page == 0 {
        (id(20), "wooden chair")
    } else {
        (PODIUM, "podium of renown")
    };
    Catalogue {
        page,
        more: page == 0,
        acl_revision: 3,
        position: [32_360, 31_780, 7],
        entries: vec![CatalogueEntry {
            item,
            revision: 2,
            action: Action::Wrap,
            name: name.into(),
        }],
    }
    .encode()
}

fn set(key: &str, flagged: bool) -> TestResult<Vec<u8>> {
    let request = SetRequest {
        item: PODIUM,
        expected_revision: 7,
        display_kind: 2,
        direction: WEST,
        key: key.into(),
    };
    let encoded = if flagged {
        request.encode_flagged(NO_MOUNT)
    } else {
        request.encode()
    };
    encoded.ok_or_else(|| "no edit".into())
}

/// Loads the committed display and drafts this mount facing west from it.
fn draft(played: &mut Played, key: &str, flagged: bool) -> TestResult {
    let client = &mut played.client;
    press(client, "Refresh")?;
    let confirmed = format!("Display: {OUTFIT} | kind outfit | facing south | revision 7");
    reads(client, &confirmed)?;
    reads(client, "Projection confirmed by the server")?;
    press(client, "Mount")?;
    let turned = format!("Preview: mount {OUTFIT} facing");
    reads(client, &format!("{turned} south (unsaved)"))?;
    press(client, "Turn clockwise")?;
    reads(client, &format!("{turned} west (unsaved)"))?;
    // The way back is only chosen; the next button of the form takes it along.
    press_own(client, "<")?;
    reads(client, "Facing: south")?;
    press(client, "Turn clockwise")?;
    reads(client, "Facing: west")?;
    if flagged {
        reads(client, "Platform shown | outfit shown | mount shown")?;
        press(client, "Toggle mount")?;
        reads(client, "Platform shown | outfit shown | mount hidden")?;
    }
    // The draft leaves what the server holds as it is.
    reads(client, &confirmed)?;
    // What the character owns is not in this session; the row of the list would fill this.
    client.app.world_mut().resource_mut::<State>().draft(3, key);
    assert_eq!(played.sent(COMMAND_QUERY)?, PODIUM);
    Ok(())
}

#[test]
fn a_podium_display_is_drafted_refused_and_saved_from_the_window() -> TestResult {
    scenario(|| {
        for (size, capabilities, flagged) in [(SIZES[0], PLAIN, false), (SIZES[1], FLAGGED, true)] {
            let mut podium = Podium {
                display: Projection {
                    podium_kind: 1,
                    display_kind: 1,
                    direction: SOUTH,
                    revision: 7,
                    key: OUTFIT.into(),
                },
                flags: DisplayFlags::default(),
                flagged,
            };
            let mut played = Played::new(size, capabilities, &[], move |kind, payload| {
                podium
                    .answer(kind, payload)
                    .map(Answer::accept)
                    .ok_or_else(|| "no podium command".into())
            })?;
            played.client.wait("the podiums of the session", |app| {
                Live::play(app).is_some_and(|play| play.link.house_podium_panel().selected)
            })?;
            played.client.press_chord("Ctrl+Alt+P")?;
            reads(&mut played.client, "House podium")?;
            fits(&mut played.client, 754.)?;
            reads(&mut played.client, "Podiums in this house")?;
            pick(&mut played.client, "podium of renown")?;
            assert!(
                super::row(&mut played.client.app, "wooden chair").is_none(),
                "only podiums are offered"
            );
            press(&mut played.client, "Set")?;
            let unloaded = "Refresh this podium before editing";
            reads(&mut played.client, unloaded)?;

            draft(&mut played, LOCKED, flagged)?;
            press(&mut played.client, "Preview artwork")?;
            let request = Request {
                display_kind: 2,
                direction: WEST,
                key: LOCKED.into(),
            };
            let request = request.encode().ok_or("no preview")?;
            assert_eq!(played.sent(COMMAND_PREVIEW)?, request);
            let loaded = "Artwork preview loaded; this grants no ownership";
            reads(&mut played.client, loaded)?;
            press(&mut played.client, "Set")?;
            assert_eq!(played.sent(COMMAND_SET)?, set(LOCKED, flagged)?);
            reads(&mut played.client, "You have not unlocked this display")?;
            press(&mut played.client, "Set")?;
            reads(&mut played.client, unloaded)?;
            assert!(played.unread(COMMAND_SET).is_empty());

            draft(&mut played, OWNED, flagged)?;
            press(&mut played.client, "Set")?;
            assert_eq!(played.sent(COMMAND_SET)?, set(OWNED, flagged)?);
            reads(&mut played.client, "Display saved.")?;
            press(&mut played.client, "Projection")?;
            assert_eq!(played.sent(COMMAND_PROJECTION)?, PODIUM);
            let saved = format!("Display: {OWNED} | kind mount | facing west | revision 8");
            reads(&mut played.client, &saved)?;
            if flagged {
                let flags = "Platform shown | outfit shown | mount hidden";
                reads(&mut played.client, flags)?;
            }
            for kind in [COMMAND_QUERY, COMMAND_SET, COMMAND_PROJECTION] {
                assert!(played.unread(kind).is_empty(), "{kind}");
            }
        }
        Ok(())
    })
}
