use crate::{
    combat_input::PlayCommand,
    play::{Outbox, PlayLink, play_channel},
};
use oteryn_client_ui::browse_field::FeedbackTarget;
use oteryn_session::{
    AppliedDelta, CommandStatus, GatedCommandResult, ItemHandle, ItemMoveDestination, SessionEvent,
    browse_field::{BrowseFieldIntent, BrowseFieldPage, encode_browse_field_intent},
    container_tree::{
        ContainerView, ContainerViewIntent as Intent, ContainerViewOutcome as Outcome,
        ContainerViews, encode_container_view_result, encode_container_views_for,
    },
    item_view::WorldTilePosition,
};
use tokio::sync::mpsc::UnboundedReceiver;

type Case = Result<(), Box<dyn std::error::Error>>;
const TILE: WorldTilePosition = WorldTilePosition {
    x: 100,
    y: 200,
    floor: 7,
};
const OTHER: WorldTilePosition = WorldTilePosition { x: 101, ..TILE };
const REFUSAL: &str = "The server refused the field action.";
const STALE: &str = "Container is no longer visible";

fn field(id: u8, tile: WorldTilePosition) -> ContainerView {
    ContainerView {
        view_id: id,
        container_handle: ItemHandle::MIN,
        parent_handle: None,
        capacity: 30,
        entries: vec![],
        browse: Some(BrowseFieldPage {
            position: tile,
            index: 0,
            total: 0,
        }),
    }
}

fn bag(id: u8) -> ContainerView {
    ContainerView {
        browse: None,
        capacity: 20,
        ..field(id, TILE)
    }
}

fn delta(views: Vec<ContainerView>) -> SessionEvent {
    SessionEvent::ContainerViews(AppliedDelta {
        server_sequence: 3,
        base_revision: 2,
        new_revision: 3,
        value: ContainerViews { views },
    })
}

struct Field {
    link: PlayLink,
    commands: UnboundedReceiver<PlayCommand>,
    outbox: Outbox,
}

impl Field {
    fn new() -> Self {
        let (link, commands, outbox) = play_channel();
        outbox.browse_field_initialize(true);
        Self {
            link,
            commands,
            outbox,
        }
    }

    fn views(&self, views: Vec<ContainerView>) {
        self.outbox.push(vec![delta(views)]);
    }

    fn send(&self, intent: BrowseFieldIntent) -> Case {
        self.link.browse_field_request(
            encode_browse_field_intent(&intent).map_err(|e| format!("{e:?}"))?,
        );
        Ok(())
    }

    fn open(&mut self) -> Case {
        self.send(BrowseFieldIntent::Open { position: TILE })?;
        let PlayCommand::ServerMechanic(command) = self.commands.try_recv()? else {
            return Err("Browse Field Open".into());
        };
        assert_eq!((command.capability, command.command_type), (230, 440));
        Ok(())
    }

    fn seek(&mut self, id: u8) -> Case {
        self.send(BrowseFieldIntent::Seek {
            view_id: id,
            index: 30,
        })?;
        let PlayCommand::ServerMechanic(command) = self.commands.try_recv()? else {
            return Err("Browse Field Seek".into());
        };
        assert_eq!((command.capability, command.command_type), (230, 440));
        Ok(())
    }

    fn reply(&self, status: CommandStatus, payload: Vec<u8>) {
        self.outbox.browse_field_result(&GatedCommandResult {
            command_id: 1,
            server_sequence: 2,
            status,
            payload,
        });
    }

    fn typed(&self, outcome: Outcome) {
        self.reply(
            CommandStatus::Accepted,
            encode_container_view_result(outcome),
        );
    }

    fn feedback(&self, expected: Option<&str>) {
        assert_eq!(self.link.browse_field_panel().feedback.as_deref(), expected);
    }

    fn bound(&mut self) -> Case {
        self.views(vec![field(0, TILE), field(1, OTHER)]);
        self.seek(0)?;
        self.typed(Outcome::Stale);
        self.feedback(Some(STALE));
        Ok(())
    }

    fn moving(&mut self, tile: WorldTilePosition) -> Case {
        self.link
            .browse_field_move(ItemHandle::MIN, ItemMoveDestination::Ground(tile));
        assert!(
            self.outbox
                .fixture_item_move(&self.commands.try_recv()?)
                .is_some()
        );
        Ok(())
    }

    fn moved(&self) {
        self.outbox
            .browse_field_moved(Some(oteryn_client_runtime::inventory::MoveResponse {
                outcome: oteryn_session::ItemMoveOutcome::Moved,
                detail: None,
            }));
    }

    fn typed_container(&self, intent: Option<Intent>, outcome: Outcome) {
        self.outbox.container_view_result(intent, Some(outcome));
    }
}

#[test]
fn browse_direct_seek_missing_view_reports_refusal() -> Case {
    let mut case = Field::new();
    case.views(vec![bag(0)]);
    case.seek(0)?;
    case.reply(CommandStatus::Rejected, Vec::new());
    assert_eq!(case.link.browse_field_panel().feedback_target, None);
    case.views(vec![field(0, TILE)]);
    case.feedback(Some(REFUSAL));
    Ok(())
}

#[test]
fn browse_direct_up_uses_the_requested_slot() -> Case {
    let mut case = Field::new();
    case.views(vec![field(0, TILE), field(1, OTHER)]);
    case.link.browse_field_up(1);
    let PlayCommand::ServerMechanic(command) = case.commands.try_recv()? else {
        return Err("Up".into());
    };
    assert_eq!(
        oteryn_session::container_tree::decode_container_view_intent(&command.payload),
        Ok(Intent::Up { view_id: 1 })
    );
    case.typed(Outcome::Stale);
    case.views(vec![field(0, TILE)]);
    case.feedback(None);
    Ok(())
}

#[test]
fn browse_move_binds_unique_source_or_destination() -> Case {
    for from_field in [false, true] {
        let mut case = Field::new();
        let mut source = field(0, TILE);
        if from_field {
            source.entries.push(oteryn_session::ItemEntry {
                handle: ItemHandle::MIN,
                appearance_id: 0,
                item_definition_ref: 42_u32.try_into()?,
                count: 1_u32.try_into()?,
                sub_type: 0,
            });
        }
        case.views(vec![source, field(1, OTHER)]);
        case.moving(if from_field {
            WorldTilePosition { x: 103, ..TILE }
        } else {
            TILE
        })?;
        assert_eq!(
            case.link.browse_field_panel().feedback_target,
            Some(FeedbackTarget::View(0))
        );
        case.moved();
        case.views(vec![field(1, OTHER)]);
        case.feedback(None);
    }
    Ok(())
}

#[test]
fn browse_move_with_no_unique_view_stays_unscoped() -> Case {
    for views in [vec![field(1, OTHER)], vec![field(0, TILE), field(1, TILE)]] {
        let mut case = Field::new();
        case.views(views);
        case.moving(TILE)?;
        assert_eq!(case.link.browse_field_panel().feedback_target, None);
        case.moved();
        case.views(vec![]);
        case.feedback(Some("Item moved"));
    }
    Ok(())
}

#[test]
fn browse_unavailable_or_pending_sends_nothing() -> Case {
    let mut case = Field::new();
    case.outbox.browse_field_initialize(false);
    case.send(BrowseFieldIntent::Open { position: TILE })?;
    assert!(case.commands.is_empty());
    case.outbox.browse_field_initialize(true);
    case.open()?;
    case.send(BrowseFieldIntent::Seek {
        view_id: 0,
        index: 30,
    })?;
    assert!(case.commands.is_empty());
    assert!(case.link.browse_field_panel().pending);
    Ok(())
}

#[test]
fn browse_failed_send_cannot_bind_later_projection() -> Case {
    let mut case = Field::new();
    case.commands.close();
    for open in [true, false] {
        if open {
            case.send(BrowseFieldIntent::Open { position: TILE })?;
        } else {
            case.link.browse_field_up(0);
        }
        case.views(vec![field(0, TILE)]);
        assert!(!case.link.browse_field_panel().pending);
        assert_eq!(case.link.browse_field_panel().feedback_target, None);
        case.feedback(Some("The session has ended"));
        case.views(vec![]);
    }
    Ok(())
}

#[test]
fn browse_projection_before_reply_binds_once() -> Case {
    let mut case = Field::new();
    case.open()?;
    case.views(vec![field(0, TILE)]);
    assert!(case.link.browse_field_panel().pending);
    assert_eq!(
        case.link.browse_field_panel().feedback_target,
        Some(FeedbackTarget::View(0))
    );
    case.views(vec![field(1, TILE), field(0, TILE)]);
    case.typed(Outcome::Opened);
    case.views(vec![field(1, TILE)]);
    case.feedback(None);
    Ok(())
}

#[test]
fn browse_open_ignores_unrelated_and_preexisting_aliases() -> Case {
    let mut case = Field::new();
    case.views(vec![field(0, TILE)]);
    case.open()?;
    case.views(vec![field(0, TILE), field(1, OTHER)]);
    case.typed(Outcome::Opened);
    case.feedback(None);
    case.views(vec![field(0, TILE), field(1, OTHER), field(2, TILE)]);
    assert_eq!(
        case.link.browse_field_panel().feedback_target,
        Some(FeedbackTarget::View(2))
    );
    case.feedback(Some("Opened"));
    Ok(())
}

#[test]
fn browse_opened_waits_for_projection() -> Case {
    let mut case = Field::new();
    case.open()?;
    case.typed(Outcome::Opened);
    assert!(!case.link.browse_field_panel().pending);
    case.feedback(None);
    case.views(vec![field(0, TILE)]);
    case.feedback(Some("Opened"));
    Ok(())
}

#[test]
fn browse_failed_or_toggled_open_cannot_claim_later_view() -> Case {
    for (status, payload, expected) in [
        (
            CommandStatus::Accepted,
            encode_container_view_result(Outcome::Closed),
            "Closed",
        ),
        (
            CommandStatus::Accepted,
            encode_container_view_result(Outcome::Stale),
            STALE,
        ),
        (
            CommandStatus::Accepted,
            vec![255],
            "The server returned an invalid field result",
        ),
        (CommandStatus::Rejected, vec![], REFUSAL),
        (CommandStatus::DuplicateReplay, vec![], REFUSAL),
        (
            CommandStatus::DuplicateOutcomeExpired,
            vec![],
            "The field action result expired. Reopen the field.",
        ),
    ] {
        for up in [false, true] {
            let mut case = Field::new();
            if up {
                case.link.browse_field_up(0);
                assert!(matches!(
                    case.commands.try_recv()?,
                    PlayCommand::ServerMechanic(_)
                ));
            } else {
                case.open()?;
            }
            case.reply(status, payload.clone());
            case.views(vec![field(0, TILE)]);
            assert_eq!(case.link.browse_field_panel().feedback_target, None);
            case.views(vec![]);
            case.feedback(Some(expected));
        }
    }
    Ok(())
}

#[test]
fn browse_bound_replies_keep_typed_feedback() -> Case {
    let mut case = Field::new();
    case.views(vec![field(0, TILE)]);
    for (status, bytes, expected) in [
        (
            CommandStatus::Accepted,
            encode_container_view_result(Outcome::Stale),
            STALE,
        ),
        (
            CommandStatus::DuplicateReplay,
            encode_container_view_result(Outcome::TooFar),
            "Container is too far away",
        ),
        (CommandStatus::DuplicateReplay, vec![], REFUSAL),
        (
            CommandStatus::DuplicateOutcomeExpired,
            vec![],
            "The field action result expired. Reopen the field.",
        ),
    ] {
        case.seek(0)?;
        case.reply(status, bytes.clone());
        assert!(!case.link.browse_field_panel().pending);
        case.feedback(Some(expected));
        if !bytes.is_empty() {
            assert_eq!(case.link.browse_field_panel().response, bytes);
        }
    }
    Ok(())
}

#[test]
fn browse_move_completion_keeps_inventory_feedback() -> Case {
    let mut case = Field::new();
    case.bound()?;
    case.moving(TILE)?;
    case.feedback(None);
    case.moved();
    assert!(!case.link.browse_field_panel().pending);
    case.feedback(Some("Item moved"));
    Ok(())
}

#[test]
fn browse_same_view_survives_page_and_row_changes() -> Case {
    let mut case = Field::new();
    case.bound()?;
    let mut next = field(0, TILE);
    let page = next.browse.as_mut().ok_or("field page")?;
    page.index = 30;
    page.total = 31;
    next.entries.push(oteryn_session::ItemEntry {
        handle: ItemHandle::MIN,
        appearance_id: 0,
        item_definition_ref: 42_u32.try_into()?,
        count: 1_u32.try_into()?,
        sub_type: 0,
    });
    case.views(vec![bag(2), next, field(1, OTHER)]);
    case.feedback(Some(STALE));
    case.seek(0)?;
    case.views(vec![field(0, TILE)]);
    assert!(case.link.browse_field_panel().pending);
    case.typed(Outcome::Stale);
    case.feedback(Some(STALE));
    Ok(())
}

#[test]
fn browse_projection_retires_feedback_on_same_id_new_tile() -> Case {
    let mut case = Field::new();
    case.bound()?;
    case.views(vec![field(0, OTHER)]);
    case.feedback(None);
    case.views(vec![field(0, TILE)]);
    case.feedback(None);
    assert_eq!(case.link.browse_field_panel().view_id, 0);
    Ok(())
}

#[test]
fn browse_late_seek_and_move_replies_cannot_restore_feedback() -> Case {
    for moving in [false, true] {
        let mut case = Field::new();
        case.bound()?;
        if moving {
            case.moving(TILE)?;
        } else {
            case.seek(0)?;
        }
        case.views(vec![bag(0)]);
        case.views(vec![field(0, TILE)]);
        case.feedback(None);
        assert!(case.link.browse_field_panel().pending);
        case.send(BrowseFieldIntent::Open { position: OTHER })?;
        assert!(case.commands.is_empty());
        if moving {
            case.moved();
        } else {
            case.typed(Outcome::Opened);
        }
        assert!(!case.link.browse_field_panel().pending);
        case.feedback(None);
    }
    Ok(())
}

#[test]
fn browse_unsolicited_result_keeps_existing_feedback() -> Case {
    let mut case = Field::new();
    case.bound()?;
    case.typed(Outcome::Opened);
    case.moved();
    case.feedback(Some(STALE));
    Ok(())
}

#[test]
fn browse_unrelated_or_refused_close_keeps_feedback() -> Case {
    let mut case = Field::new();
    case.bound()?;
    case.typed_container(Some(Intent::Close { view_id: 0 }), Outcome::Stale);
    case.typed_container(Some(Intent::Close { view_id: 1 }), Outcome::Closed);
    case.views(vec![field(0, TILE), bag(1)]);
    case.typed_container(Some(Intent::Close { view_id: 1 }), Outcome::Closed);
    case.feedback(Some(STALE));
    Ok(())
}

#[test]
fn ordinary_container_results_preserve_browse_feedback() -> Case {
    let mut case = Field::new();
    case.bound()?;
    case.outbox.container_result(Some(Outcome::Closed));
    case.outbox.container_result(Some(Outcome::Opened));
    case.feedback(Some(STALE));
    Ok(())
}

#[test]
fn browse_encoded_snapshot_retires_replaced_field() -> Case {
    let mut case = Field::new();
    let first = encode_container_views_for(
        &ContainerViews {
            views: vec![field(0, TILE)],
        },
        true,
    )
    .map_err(|e| format!("{e:?}"))?;
    case.outbox.browse_field_views(&first, false);
    case.seek(0)?;
    case.typed(Outcome::Stale);
    let second = encode_container_views_for(
        &ContainerViews {
            views: vec![bag(0)],
        },
        true,
    )
    .map_err(|e| format!("{e:?}"))?;
    case.outbox.browse_field_views(&second, false);
    case.feedback(None);
    assert_eq!(case.link.browse_field_panel().views.views, vec![bag(0)]);
    Ok(())
}

#[test]
fn browse_invalid_snapshot_keeps_last_valid_views() -> Case {
    let mut case = Field::new();
    case.bound()?;
    case.seek(0)?;
    let original = case.link.browse_field_panel().views;
    case.outbox.browse_field_views(&[255], false);
    assert_eq!(case.link.browse_field_panel().views, original);
    case.feedback(Some("Invalid container view"));
    case.typed(Outcome::Opened);
    case.feedback(Some("Invalid container view"));
    assert!(!case.link.browse_field_panel().pending);
    Ok(())
}

#[test]
fn browse_scope_reinitialization_retires_old_field() -> Case {
    let mut case = Field::new();
    case.bound()?;
    case.seek(0)?;
    crate::play::mailbox::lock(&case.outbox.0).reset_scope_state();
    case.outbox.browse_field_initialize(true);
    let payload = encode_container_views_for(
        &ContainerViews {
            views: vec![field(0, TILE)],
        },
        true,
    )
    .map_err(|e| format!("{e:?}"))?;
    case.outbox.browse_field_views(&payload, false);
    case.typed(Outcome::Opened);
    case.feedback(None);
    assert_eq!(
        case.link.browse_field_panel().views.views,
        vec![field(0, TILE)]
    );
    Ok(())
}

#[test]
fn browse_end_and_logout_clear_feedback() -> Case {
    for logout in [false, true] {
        let mut case = Field::new();
        case.bound()?;
        if logout {
            case.outbox.logged_out();
        } else {
            case.outbox
                .end(oteryn_platform_client::native_login::PublicClass::SessionUnavailable);
        }
        let panel = case.link.browse_field_panel();
        assert!(panel.feedback.is_none() && panel.views.views.is_empty());
    }
    Ok(())
}

struct RemovalPeer {
    ready: Option<SessionEvent>,
}

impl crate::play::Stepper for RemovalPeer {
    fn feature_selected(&self, capability: u32) -> bool {
        capability == 230
    }

    async fn serve(
        &mut self,
        duration: std::time::Duration,
    ) -> Result<(), oteryn_session::SessionError> {
        tokio::time::sleep(duration).await;
        Ok(())
    }

    fn drain(&mut self) -> Vec<SessionEvent> {
        self.ready.take().into_iter().collect()
    }

    async fn step(
        &mut self,
        _: oteryn_session::StepDirection,
    ) -> Result<oteryn_session::StepOutcome, oteryn_session::SessionError> {
        Err(oteryn_session::SessionError::SessionUnusable)
    }

    async fn combat(
        &mut self,
        command: crate::combat_input::CombatCommand,
    ) -> Result<crate::combat_input::CombatReport, oteryn_session::SessionError> {
        assert!(matches!(command, crate::combat_input::CombatCommand::Stop));
        self.ready = Some(delta(vec![]));
        Ok(crate::combat_input::CombatReport::Stop(
            oteryn_session::AttackIntentDisposition::Ok,
        ))
    }

    async fn logout(
        &mut self,
    ) -> Result<Option<oteryn_session::LogoutResult>, oteryn_session::SessionError> {
        Ok(None)
    }
}

#[test]
fn browse_scope_publish_drains_container_views() -> Case {
    let mut case = Field::new();
    case.bound()?;
    crate::play::mailbox::lock(&case.outbox.0).scope_pending = true;
    assert!(case.outbox.scope_publish(&mut RemovalPeer {
        ready: Some(delta(vec![]))
    }));
    assert!(case.link.browse_field_panel().views.views.is_empty());
    case.feedback(None);
    Ok(())
}

#[test]
fn browse_walk_away_clears_feedback_on_bar_drain() -> Case {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| e.to_string())?;
            runtime.block_on(async {
                let mut case = Field::new();
                case.bound().map_err(|e| e.to_string())?;
                let fallback = {
                    let mailbox = crate::play::mailbox::lock(&case.outbox.0);
                    crate::combat_input::BarFallback {
                        slot: 0,
                        next: 1,
                        scope: mailbox.bar_actions.scope,
                        action: mailbox.bar_actions.saved.0.get(&0).cloned(),
                        cursor: None,
                        cursor_place: Default::default(),
                        tab: None,
                    }
                };
                case.link
                    .commands
                    .send(PlayCommand::BarCast(
                        crate::combat_input::CombatCommand::Stop,
                        Box::new(fallback),
                    ))
                    .map_err(|e| e.to_string())?;
                let task = tokio::spawn(crate::play::run_session(
                    RemovalPeer { ready: None },
                    case.commands,
                    case.outbox,
                ));
                tokio::time::timeout(std::time::Duration::from_secs(3), async {
                    while !case.link.browse_field_panel().views.views.is_empty() {
                        tokio::task::yield_now().await;
                    }
                })
                .await
                .map_err(|e| e.to_string())?;
                assert!(
                    case.link.browse_field_panel().feedback.is_none(),
                    "field feedback survived the action-bar drain"
                );
                task.abort();
                Ok::<(), String>(())
            })
        })?
        .join()
        .map_err(|_| "Browse Field action-bar test failed")??;
    Ok(())
}

fn backpack_case(case: &mut Field) -> Case {
    case.bound()?;
    let item = oteryn_session::ItemEntry {
        handle: 20_u64.try_into()?,
        appearance_id: 0,
        item_definition_ref: 42_u32.try_into()?,
        count: 1_u32.try_into()?,
        sub_type: 0,
    };
    case.outbox.inventory_initialize(
        Some(oteryn_session::CharacterInventory {
            main_backpack: Some(item),
            ..Default::default()
        }),
        true,
    );
    Ok(())
}

fn apply_other_open(case: &mut Field) -> Case {
    let intent = Intent::Open {
        handle: 20_u64.try_into()?,
        replace_view: None,
    };
    assert_eq!(
        case.commands.try_recv()?,
        PlayCommand::ContainerView(intent)
    );
    case.typed_container(Some(intent), Outcome::Opened);
    let mut backpack = bag(2);
    backpack.container_handle = 20_u64.try_into()?;
    case.views(vec![backpack, field(0, TILE), field(1, OTHER)]);
    case.feedback(Some(STALE));
    assert_eq!(
        case.link.browse_field_panel().feedback_target,
        Some(FeedbackTarget::View(0))
    );
    Ok(())
}

#[test]
fn browse_survives_quick_loot_main_open() -> Case {
    let mut case = Field::new();
    backpack_case(&mut case)?;
    assert!(case.link.quick_loot_control(7, &[], 0));
    assert!(case.link.quick_loot_control(9, &[], 0));
    apply_other_open(&mut case)
}

#[test]
fn browse_survives_quick_loot_form_main_open() -> Case {
    let mut case = Field::new();
    backpack_case(&mut case)?;
    case.link.discovery_open(98);
    assert!(case.link.quick_loot_control(7, &[], 0));
    assert!(case.link.discovery_action(98, 9, &[], 0));
    apply_other_open(&mut case)
}

#[test]
fn browse_survives_bar_container_toggle() -> Case {
    use crate::play::feature_local_spell_action_bar::view::BarAction;
    let mut case = Field::new();
    backpack_case(&mut case)?;
    assert!(case.link.assign_bar_action(
        0,
        BarAction::ToggleContainer {
            definition: 42_u32.try_into()?
        }
    ));
    case.link.cast_spell_slot(1_u32.try_into()?);
    apply_other_open(&mut case)
}

#[test]
fn browse_survives_direct_container_open_up_and_other_close() -> Case {
    let mut case = Field::new();
    backpack_case(&mut case)?;
    let handle = 20_u64.try_into()?;
    assert!(case.link.container_open(handle));
    apply_other_open(&mut case)?;
    let mut child = bag(2);
    child.container_handle = handle;
    child.parent_handle = Some(21_u64.try_into()?);
    case.views(vec![child, field(0, TILE)]);
    assert!(case.link.container_up_bound(2, handle));
    let up = Intent::Up { view_id: 2 };
    assert_eq!(case.commands.try_recv()?, PlayCommand::ContainerView(up));
    case.typed_container(Some(up), Outcome::Opened);
    case.views(vec![field(0, TILE), bag(2)]);
    assert!(case.link.container_close_bound(2, ItemHandle::MIN));
    let close = Intent::Close { view_id: 2 };
    assert_eq!(case.commands.try_recv()?, PlayCommand::ContainerView(close));
    case.typed_container(Some(close), Outcome::Closed);
    case.views(vec![field(0, TILE)]);
    case.feedback(Some(STALE));
    Ok(())
}
