//! Offline training from the player's click on a bed to the end of the session, over a real
//! session.
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault, visible_texts},
    },
    owner::{HostOwner, Phase},
};
use bevy::prelude::*;
use oteryn_renderer::TileCoord;
use oteryn_session::{
    ActorPosition,
    test_support::wire::{
        DomainSnapshot, item_view,
        server_modal::{
            self as modal, COMMAND_TYPE_SERVER_MODAL_ANSWER, COMMAND_TYPE_SERVER_MODAL_QUERY,
            Dialog, Reply,
        },
        world_map::{
            CAPABILITY_WORLD_MAP_VIEW_V1, MapDefinition, MapItem, MapOrigin, MapTile,
            MapViewHeader, SNAPSHOT_TYPE_WORLD_MAP_VIEW_SNAPSHOT_V1, STATE_DOMAIN_WORLD_MAP_VIEW,
            WorldMapViewSnapshot, encode_world_map_snapshot,
        },
        world_object::{
            COMMAND_TYPE_USE_INTENT, UseDisposition, WorldObjectTarget, encode_use_intent,
            encode_use_result,
        },
        zones_nologout::{SERVER_MESSAGES_EMPTY_SNAPSHOT, STATE_DOMAIN_SERVER_MESSAGES},
    },
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// The admitted player stands at (100, 100, 7), the bed is west of him.
const OWN: ActorPosition = ActorPosition {
    x: 100,
    y: 100,
    floor: 7,
};
const BED: ActorPosition = ActorPosition { x: 99, ..OWN };
/// The object "bed" of the item data.
const BED_OBJECT: u16 = 694;
const REVISION: u64 = 3;
const BUNDLE: [u8; 32] = [2; 32];
const REFUSED: &str = "The server refused the dialog action";

fn map() -> TestResult<Vec<u8>> {
    let snapshot = WorldMapViewSnapshot {
        header: MapViewHeader {
            content_generation: [17; 32],
            bundle_digest: BUNDLE,
            reset_epoch: 1,
            origin: OWN,
            first_visible_floor: 7,
        },
        tiles: vec![MapTile {
            position: BED,
            items: vec![MapItem {
                definition: MapDefinition::Item(u32::from(BED_OBJECT).try_into()?),
                count: 1,
                sub_type: 0,
                origin: MapOrigin::BaseOrdinal {
                    ordinal: 0,
                    object_revision: REVISION,
                },
                appearance_id: BED_OBJECT,
            }],
            more: false,
            ground_speed: 0,
        }],
    };
    Ok(encode_world_map_snapshot(&snapshot).map_err(fault)?)
}

/// The bed as the use names it: bundle, x, y, floor and place in the stack.
fn bed() -> TestResult<Vec<u8>> {
    let mut placement = BUNDLE.to_vec();
    placement.extend(0x0063_0064_0700_u64.to_be_bytes());
    Ok(encode_use_intent(&WorldObjectTarget {
        placement,
        expected_revision: REVISION,
    })
    .map_err(fault)?)
}

/// The dialog of `bed_dialog` in the dispatch.
fn skills() -> Reply {
    let rows = |rows: &[(u8, &str)]| {
        rows.iter()
            .map(|(id, label)| (*id, (*label).to_owned()))
            .collect()
    };
    Reply::Dialog(Dialog {
        id: 1,
        title: "Choose a Skill".into(),
        message: "Please choose a skill for offline training:".into(),
        choices: rows(&[
            (4, "Axe Fighting and Shielding"),
            (2, "Club Fighting and Shielding"),
            (5, "Distance Fighting and Shielding"),
            (1, "Fist Fighting and Shielding"),
            (6, "Magic Level and Shielding"),
            (3, "Sword Fighting and Shielding"),
        ]),
        buttons: rows(&[(1, "Okay"), (2, "Cancel")]),
        default_button: Some(1),
        cancel_button: Some(2),
        image: None,
    })
}

/// Answers as `offer_bed_modal` and `complete` of the house dispatch do: the dialog is open from
/// the use of the free bed on, a refused answer leaves it open and an accepted one logs out.
fn server(used: &AtomicBool, answers: &mut u32, kind: u32, sent: &[u8]) -> Result<Answer, String> {
    let reply = match kind {
        COMMAND_TYPE_USE_INTENT => {
            used.store(true, Ordering::SeqCst);
            return encode_use_result(UseDisposition::BedChooseSkill)
                .map(Answer::accept)
                .map_err(fault);
        }
        COMMAND_TYPE_SERVER_MODAL_QUERY if used.load(Ordering::SeqCst) => skills(),
        COMMAND_TYPE_SERVER_MODAL_QUERY => Reply::None,
        COMMAND_TYPE_SERVER_MODAL_ANSWER => {
            *answers += 1;
            if *answers == 1 {
                return Ok(Answer::reject(Vec::new()));
            }
            Reply::AnsweredAndLoggedOut(modal::Answer::decode(sent).map_err(fault)?)
        }
        _ => return Ok(Answer::reject(Vec::new())),
    };
    reply.encode().map(Answer::accept).map_err(fault)
}

/// The dialog is asked for every five seconds, which is also the patience of one wait.
fn wait_for_dialog(played: &mut Played) -> TestResult {
    let open = |texts: &[String]| texts.iter().any(|text| text == "Choose a Skill");
    played
        .texts("the skill dialog", open)
        .or_else(|_| played.texts("the skill dialog", open))
}

/// The status of the frame in which the session ended. The logout starts the next sign-in at once;
/// without login settings, as here, that fails and its text replaces the status.
#[derive(Resource, Default)]
struct EndStatus(Option<String>);

fn keep_end_status(owner: NonSend<HostOwner>, mut end: ResMut<EndStatus>) {
    if owner.play.is_none() && end.0.is_none() {
        end.0 = Some(owner.status.clone());
    }
}

#[test]
fn a_used_bed_asks_for_the_skill_and_the_accepted_one_ends_the_session() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let map = map()?;
            let inventory =
                item_view::encode_character_inventory(&item_view::CharacterInventory::default())
                    .map_err(fault)?;
            let container = item_view::encode_open_container(&item_view::OpenContainer::default())
                .map_err(fault)?;
            let used = Arc::new(AtomicBool::new(false));
            let seen = Arc::clone(&used);
            let mut answers = 0;
            let mut played = Played::new(
                size,
                // The dialog and the use of the bed with all that they require.
                &[
                    4,
                    6,
                    11,
                    15,
                    CAPABILITY_WORLD_MAP_VIEW_V1,
                    92,
                    modal::CAPABILITY_SERVER_MODAL_V1,
                    modal::CAPABILITY_SERVER_MODAL_DEFAULTS_V1,
                ],
                &[
                    DomainSnapshot {
                        domain_id: item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
                        revision: 1,
                        snapshot_type: item_view::SNAPSHOT_TYPE_CHARACTER_INVENTORY_V1,
                        payload: &inventory,
                    },
                    DomainSnapshot {
                        domain_id: item_view::STATE_DOMAIN_OPEN_CONTAINER,
                        revision: 1,
                        snapshot_type: item_view::SNAPSHOT_TYPE_OPEN_CONTAINER_V1,
                        payload: &container,
                    },
                    DomainSnapshot {
                        domain_id: STATE_DOMAIN_WORLD_MAP_VIEW,
                        revision: 1,
                        snapshot_type: SNAPSHOT_TYPE_WORLD_MAP_VIEW_SNAPSHOT_V1,
                        payload: &map,
                    },
                    DomainSnapshot {
                        domain_id: STATE_DOMAIN_SERVER_MESSAGES,
                        revision: 1,
                        snapshot_type: 1,
                        payload: SERVER_MESSAGES_EMPTY_SNAPSHOT,
                    },
                ],
                move |kind, sent| server(&seen, &mut answers, kind, sent),
            )?;
            assert_eq!(
                played.sent(COMMAND_TYPE_SERVER_MODAL_QUERY)?,
                modal::QUERY_WITH_TERMINAL_REPLY
            );
            assert!(
                !visible_texts(&mut played.client.app).contains(&"Choose a Skill".to_owned()),
                "no bed was used"
            );

            played
                .client
                .right_click_tile(TileCoord::new(BED.x, BED.y))?;
            let rows = played.client.menu_rows();
            assert_eq!(
                rows.iter()
                    .filter(|row| matches!(row.as_str(), "Use" | "Bed"))
                    .collect::<Vec<_>>(),
                ["Use"],
                "a bed is used like every other object: {rows:?}"
            );
            played.client.choose("Use")?;
            assert_eq!(played.sent(COMMAND_TYPE_USE_INTENT)?, bed()?);
            wait_for_dialog(&mut played)?;
            for skill in ["Axe", "Club", "Distance", "Fist", "Sword"] {
                played.reads(&format!("{skill} Fighting and Shielding"))?;
            }
            played.reads("Magic Level and Shielding")?;

            // The refused answer keeps the dialog, the player and his choice.
            let chosen = modal::Answer {
                dialog_id: 1,
                button_id: 1,
                choice_id: Some(3),
            }
            .encode()
            .map_err(fault)?;
            played.press("Sword Fighting and Shielding")?;
            played.press("Okay")?;
            assert_eq!(played.sent(COMMAND_TYPE_SERVER_MODAL_ANSWER)?, chosen);
            played.reads(REFUSED)?;
            played.client.wait("the dialog asked for again", |app| {
                Live::play(app)
                    .and_then(|play| play.link.server_modal_panel())
                    .is_some_and(|modal| modal.panel.pending.is_none() && !modal.panel.recheck)
            })?;

            played
                .client
                .app
                .init_resource::<EndStatus>()
                .add_systems(Last, keep_end_status);
            played.press("Okay")?;
            assert_eq!(played.sent(COMMAND_TYPE_SERVER_MODAL_ANSWER)?, chosen);
            played.client.wait("the end of the session", |app| {
                let owner = app.world().non_send::<HostOwner>();
                owner.play.is_none() && owner.phase == Phase::Offline && owner.login.visible
            })?;
            let status = &played.client.app.world().resource::<EndStatus>().0;
            assert!(
                status
                    .as_ref()
                    .is_some_and(|status| status.contains("Logged out.")),
                "{status:?}"
            );
        }
        Ok(())
    })
}
