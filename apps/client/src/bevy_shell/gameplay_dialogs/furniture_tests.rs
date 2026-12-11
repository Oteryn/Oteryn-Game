//! Rotate and Wrap/Unwrap on a clicked item reach the house furniture lists (445, 207).
use super::*;
use crate::{
    combat_input::PlayCommand,
    play::{FeatureForm, PlayView, play_channel},
};
use oteryn_client_runtime::raw_feature::{
    CommandStatus, FeatureCommand, GatedCommandResult, house_rotation, house_wrap,
};
use oteryn_session::{ActorPosition, EntityDetail, EntityKind, EntityRef, WorldSpatialEntity};
type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;
type Fixture = (
    App,
    tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    crate::play::Outbox,
);
fn furniture() -> Result<WorldSpatialEntity> {
    Ok(WorldSpatialEntity {
        motion: None,
        display_name: None,
        entity: EntityRef {
            identity: [5; 16],
            generation: 3,
        },
        kind: EntityKind::GroundItem,
        position: ActorPosition {
            x: 101,
            y: 100,
            floor: 7,
        },
        detail: EntityDetail::Object {
            item_definition_ref: 42,
            quantity: 1,
            item_handle: Some(7.try_into()?),
        },
    })
}
fn app() -> Result<Fixture> {
    let mut host = HostOwner::new(None)?;
    let (link, commands, events) = play_channel();
    link.use_shared_frontend();
    host.play = Some(super::super::owner::ActivePlay {
        view: PlayView::new(TileCoord::new(100, 100), 7, &[])?.with_entities(vec![furniture()?])?,
        link,
    });
    host.phase = Phase::Playing;
    let mut app = App::new();
    app.insert_non_send(host)
        .insert_resource(Skin {
            buttons: source::ButtonImages {
                up: Handle::default(),
                down: Handle::default(),
            },
            frame: Handle::default(),
            font: Handle::default(),
            checked: Handle::default(),
            unchecked: Handle::default(),
        })
        .init_resource::<InputFocus>()
        .add_systems(Update, project);
    app.world_mut().spawn((
        Overlay,
        super::super::game_ui::GameModal,
        GlobalZIndex(160),
        Node {
            display: Display::None,
            ..default()
        },
    ));
    Ok((app, commands, events))
}
fn choose(app: &mut App, caption: &str) -> Result {
    let entity = app
        .world_mut()
        .query::<(Entity, &Reply, &Children)>()
        .iter(app.world())
        .find(|(_, _, children)| {
            children.iter().any(|child| {
                app.world()
                    .get::<Text>(child)
                    .is_some_and(|text| text.0 == caption)
            })
        })
        .map(|(entity, _, _)| entity)
        .ok_or_else(|| format!("missing choice: {caption}"))?;
    app.world_mut().trigger(Activate { entity });
    Ok(())
}
fn open_context(app: &mut App) {
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .request_world_context(TileCoord::new(101, 100));
    app.update();
}
fn form(link: &crate::play::PlayLink, title: &str) -> Result<FeatureForm> {
    FeatureForm::all()
        .iter()
        .copied()
        .find(|form| form.title(link) == title)
        .ok_or_else(|| format!("missing form: {title}").into())
}
fn feature(
    commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
) -> Result<FeatureCommand> {
    match commands.try_recv()? {
        PlayCommand::Feature(command) => Ok(command),
        _ => Err("feature command".into()),
    }
}
fn accepted(payload: Vec<u8>) -> GatedCommandResult {
    GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload,
    }
}

#[test]
fn rotate_on_clicked_item_lists_house_furniture_and_rotates_the_chosen_one() -> Result {
    let (mut app, mut commands, outbox) = app()?;
    open_context(&mut app);
    assert!(
        choose(&mut app, "Rotate").is_err(),
        "no Rotate before the session admits capability 445"
    );
    app.world_mut().non_send_mut::<HostOwner>().dialogs.clear();
    app.update();
    outbox.bevy_property_items_selected();
    open_context(&mut app);
    choose(&mut app, "Rotate")?;
    let query = feature(&mut commands)?;
    assert_eq!((query.capability, query.kind), (445, 730));
    assert_eq!(
        house_rotation::Request::decode(&query.payload),
        Some(house_rotation::Request::Query(0))
    );
    let catalogue = house_rotation::Catalogue {
        page: 0,
        more: false,
        entries: vec![house_rotation::Entry {
            label: "Wooden cupboard".into(),
            target: house_rotation::Target::Item {
                item: [1; 16],
                expected_revision: 8,
            },
        }],
    };
    let reply = house_rotation::Reply::Catalogue(catalogue.clone())
        .encode()
        .ok_or("catalogue")?;
    outbox.bevy_properties_result(&query, &accepted(reply));
    let owner = app.world().non_send::<HostOwner>();
    let link = &owner.play.as_ref().ok_or("play")?.link;
    let window = form(link, "Rotate house furniture")?;
    let view = link.feature_form_view(window);
    assert!(view.open);
    assert!(view.text.contains("1. Wooden cupboard — Rotate"));
    link.feature_form_submit(window, 3, vec!["1".into()]);
    let rotate = feature(&mut commands)?;
    assert_eq!(
        house_rotation::Request::decode(&rotate.payload),
        catalogue.rotate(0)
    );
    let reply = house_rotation::Reply::Applied(house_rotation::UseDisposition::Committed)
        .encode()
        .ok_or("applied")?;
    outbox.bevy_properties_result(&rotate, &accepted(reply));
    assert!(
        link.feature_form_view(window)
            .text
            .contains("Furniture rotated. Refresh the list")
    );
    Ok(())
}

#[test]
fn wrap_on_clicked_item_lists_house_furniture_and_wraps_the_chosen_one() -> Result {
    let (mut app, mut commands, outbox) = app()?;
    outbox.bevy_property_items_selected();
    open_context(&mut app);
    choose(&mut app, "Wrap/Unwrap")?;
    let query = feature(&mut commands)?;
    assert_eq!((query.capability, query.kind), (207, 402));
    assert_eq!(house_wrap::decode_catalogue_query(&query.payload), Some(0));
    let catalogue = house_wrap::Catalogue {
        page: 0,
        more: false,
        acl_revision: 4,
        position: [101, 100, 7],
        entries: vec![house_wrap::CatalogueEntry {
            item: [7; 16],
            revision: 1,
            action: house_wrap::Action::Wrap,
            name: "oven".into(),
        }],
    };
    outbox.bevy_properties_result(&query, &accepted(catalogue.encode().ok_or("catalogue")?));
    let owner = app.world().non_send::<HostOwner>();
    let link = &owner.play.as_ref().ok_or("play")?.link;
    let window = form(link, "House furniture")?;
    let view = link.feature_form_view(window);
    assert!(view.open);
    assert!(view.text.contains("1. oven — Wrap"));
    // The first press only reviews the exact wrap; the second press confirms and sends it.
    link.feature_form_submit(window, 3, vec!["1".into()]);
    assert!(commands.try_recv().is_err(), "the review sends nothing");
    assert!(
        link.house_furniture_panel()
            .feedback
            .contains("Press Wrap / place again to confirm")
    );
    link.feature_form_submit(window, 3, vec!["1".into()]);
    let wrap = feature(&mut commands)?;
    assert_eq!(
        wrap.payload,
        catalogue.request(0).ok_or("request")?.encode()
    );
    outbox.bevy_properties_result(&wrap, &accepted(house_wrap::Reply::Committed(2).encode()));
    let text = link.feature_form_view(window).text;
    assert!(text.contains("Furniture updated (revision 2)"), "{text}");
    Ok(())
}

#[test]
fn wrap_context_matches_clicked_catalogue_handle_and_reports_stale() -> Result {
    let (mut app, mut commands, outbox) = app()?;
    outbox.bevy_house_extensions_selected();
    open_context(&mut app);
    choose(&mut app, "Wrap/Unwrap")?;
    let query = feature(&mut commands)?;
    let catalogue = house_wrap::Catalogue {
        page: 0,
        more: false,
        acl_revision: 4,
        position: [101, 100, 7],
        entries: vec![
            house_wrap::CatalogueEntry {
                item: [6; 16],
                revision: 5,
                action: house_wrap::Action::Wrap,
                name: "chair".into(),
            },
            house_wrap::CatalogueEntry {
                item: [7; 16],
                revision: 9,
                action: house_wrap::Action::Wrap,
                name: "oven".into(),
            },
        ],
    };
    let handle = oteryn_protocol_oteryn::item_view::ItemHandle::new(7).ok_or("handle")?;
    let payload = catalogue
        .encode_with_handles(|item| (item == [7; 16]).then_some(handle))
        .ok_or("catalogue")?;
    outbox.bevy_properties_result(&query, &accepted(payload));
    let owner = app.world().non_send::<HostOwner>();
    let link = &owner.play.as_ref().ok_or("play")?.link;
    let window = form(link, "House furniture")?;
    assert!(link.feature_form_view(window).text.contains("oven"));
    assert!(
        link.feature_form_view(window)
            .text
            .contains("oven — Wrap (clicked item)")
    );
    link.feature_form_submit(window, 3, vec![]);
    assert!(commands.try_recv().is_err(), "the review sends nothing");
    link.feature_form_submit(window, 3, vec![]);
    let command = feature(&mut commands)?;
    assert_eq!(
        command.payload,
        catalogue
            .request(1)
            .ok_or("oven")?
            .encode_with_handle(handle)
    );
    let refused = GatedCommandResult {
        status: CommandStatus::Rejected,
        ..accepted(house_wrap::Reply::Refused(house_wrap::Refusal::Stale).encode())
    };
    outbox.bevy_properties_result(&command, &refused);
    assert!(
        link.feature_form_view(window)
            .text
            .contains("Furniture or house access changed")
    );
    link.feature_form_submit(window, 0, vec![]);
    let query = feature(&mut commands)?;
    outbox.bevy_properties_result(
        &query,
        &accepted(catalogue.encode_with_handles(|_| None).ok_or("catalogue")?),
    );
    link.feature_form_submit(window, 3, vec![]);
    assert!(
        commands.try_recv().is_err(),
        "an unknown handle sends nothing"
    );
    assert!(
        link.feature_form_view(window)
            .text
            .contains("clicked item is not on this furniture page")
    );
    Ok(())
}

#[test]
fn podium_form_round_trips_full_projection_and_set() -> Result {
    use oteryn_session::property_services::house_podium as wire;

    let (app, mut commands, outbox) = app()?;
    outbox.bevy_house_extensions_selected();
    let owner = app.world().non_send::<HostOwner>();
    let link = &owner.play.as_ref().ok_or("play")?.link;
    link.house_podium_open();
    let window = form(link, "House podium")?;
    link.feature_form_submit(
        window,
        1,
        vec!["01010101-0101-0101-0101-010101010101".into()],
    );
    let query = feature(&mut commands)?;
    assert_eq!(
        (query.capability, query.kind),
        (150, wire::COMMAND_PROJECTION)
    );
    let renown = wire::RenownAppearance {
        outfit_sex: Some(wire::OutfitSex::Female),
        addons: 3,
        illuminated: true,
        mount_key: Some("war-bear".into()),
    };
    let flags = wire::DisplayFlags {
        show_platform: false,
        ..wire::DisplayFlags::default()
    };
    let projection = wire::FullProjection {
        display: wire::Projection {
            revision: 7,
            podium_kind: 1,
            display_kind: 1,
            direction: 2,
            key: "citizen".into(),
        },
        flags,
        renown: Some(renown.clone()),
    };
    let projection_reply =
        accepted(wire::FullProjection::encode(Some(projection)).ok_or("projection")?);
    outbox.bevy_properties_result(&query, &projection_reply);
    let view = link.feature_form_view(window);
    assert!(view.text.contains("war-bear"));
    assert_eq!(&view.fields[4..], &["1", "3", "1", "war-bear"]);
    let mut edited = view.fields;
    edited[5] = "2".into();
    link.feature_form_submit(window, 2, edited);
    let command = feature(&mut commands)?;
    let (set, sent_flags, sent_renown) =
        wire::SetRequest::decode_full(&command.payload).ok_or("full set")?;
    assert_eq!((command.capability, command.kind), (150, wire::COMMAND_SET));
    assert_eq!(
        (set.item, set.expected_revision, set.key.as_str()),
        ([1; 16], 7, "citizen")
    );
    assert_eq!(
        (sent_flags, sent_renown),
        (
            flags,
            wire::RenownAppearance {
                addons: 2,
                ..renown
            }
        )
    );
    outbox.bevy_properties_result(
        &command,
        &accepted(wire::SetResult::Accepted { revision: 8 }.encode()),
    );
    assert!(
        link.feature_form_view(window)
            .text
            .contains("Display saved")
    );
    for (reason, message) in [
        (
            wire::SetRefusal::StaleSession,
            "The podium session expired. Sign in again",
        ),
        (
            wire::SetRefusal::NoAccess,
            "You cannot edit this house podium",
        ),
        (
            wire::SetRefusal::NotHouseItem,
            "This podium is no longer in the house",
        ),
        (
            wire::SetRefusal::WrongItem,
            "The selected item is not a podium",
        ),
        (
            wire::SetRefusal::WrongDisplay,
            "This podium does not support that display",
        ),
        (
            wire::SetRefusal::UnknownContent,
            "The display content key is unknown",
        ),
        (
            wire::SetRefusal::NotOwned,
            "You have not unlocked this display",
        ),
        (
            wire::SetRefusal::Changed,
            "The podium changed. Refresh before retrying",
        ),
        (
            wire::SetRefusal::InvalidInput,
            "The server rejected the podium display options",
        ),
    ] {
        link.feature_form_submit(window, 0, vec![]);
        let refresh = feature(&mut commands)?;
        assert_eq!(refresh.kind, wire::COMMAND_QUERY);
        outbox.bevy_properties_result(&refresh, &projection_reply);
        link.feature_form_submit(window, 2, vec![]);
        let set = feature(&mut commands)?;
        assert_eq!(set.kind, wire::COMMAND_SET);
        outbox.bevy_properties_result(&set, &accepted(wire::SetResult::Refused(reason).encode()));
        assert!(
            link.feature_form_view(window).text.contains(message),
            "{reason:?}"
        );
    }
    Ok(())
}

#[test]
fn generic_rotate_on_world_item_sends_live_handle() -> Result {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> std::result::Result<(), String> {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())?
                .block_on(rotate_world_item())
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "generic rotate test panicked")??;
    Ok(())
}

async fn rotate_world_item() -> Result {
    use oteryn_protocol_oteryn::{item_rotate as wire, world_object::UseTarget};
    use oteryn_session::{LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome};
    use std::time::Duration;
    use tokio::sync::{mpsc, oneshot};

    struct Peer {
        ready: Option<oneshot::Sender<()>>,
        requests: mpsc::UnboundedSender<FeatureCommand>,
    }

    impl crate::play::Stepper for Peer {
        fn feature_selected(&self, capability: u32) -> bool {
            matches!(capability, 4 | 11 | 14 | wire::CAPABILITY_ITEM_ROTATE_V1)
        }

        async fn feature(
            &mut self,
            command: &FeatureCommand,
        ) -> std::result::Result<GatedCommandResult, SessionError> {
            self.requests
                .send(command.clone())
                .map_err(|_| SessionError::SessionUnusable)?;
            Ok(accepted(
                wire::encode_use_result(wire::UseDisposition::Committed)
                    .map_err(|_| SessionError::SessionUnusable)?,
            ))
        }

        async fn serve(&mut self, duration: Duration) -> std::result::Result<(), SessionError> {
            if let Some(ready) = self.ready.take() {
                let _ = ready.send(());
            }
            tokio::time::sleep(duration).await;
            Ok(())
        }

        fn drain(&mut self) -> Vec<SessionEvent> {
            Vec::new()
        }

        async fn step(
            &mut self,
            _: StepDirection,
        ) -> std::result::Result<StepOutcome, SessionError> {
            Err(SessionError::SessionUnusable)
        }

        async fn combat(
            &mut self,
            _: crate::combat_input::CombatCommand,
        ) -> std::result::Result<crate::combat_input::CombatReport, SessionError> {
            Err(SessionError::SessionUnusable)
        }

        async fn logout(&mut self) -> std::result::Result<Option<LogoutResult>, SessionError> {
            Ok(None)
        }
    }

    let (mut app, commands, outbox) = app()?;
    let mut item = furniture()?;
    let handle = 7.try_into()?;
    item.detail = EntityDetail::ObjectWithAppearance {
        item_definition_ref: 42,
        quantity: 1,
        item_handle: Some(handle),
        // Object 2025 in the pinned appearances has the rotate flag.
        appearance_id: 2025.try_into()?,
    };
    let actor = WorldSpatialEntity {
        entity: EntityRef {
            identity: [8; 16],
            generation: 1,
        },
        kind: EntityKind::Player,
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
        ..item
    };
    let mut view =
        PlayView::new(TileCoord::new(100, 100), 7, &[])?.with_entities(vec![item, actor])?;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    view.prime_icon_assets(root);
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("play")?
        .view = view;

    let (ready, initialized) = oneshot::channel();
    let (requests, mut received) = mpsc::unbounded_channel();
    let peer = Peer {
        ready: Some(ready),
        requests,
    };
    let task = tokio::spawn(crate::play::run_session(peer, commands, outbox));
    let timeout = Duration::from_secs(3);
    tokio::time::timeout(timeout, initialized).await??;
    open_context(&mut app);
    choose(&mut app, "Rotate")?;
    let command = tokio::time::timeout(timeout, received.recv())
        .await?
        .ok_or("Rotate command")?;
    assert_eq!(
        (command.capability, command.kind),
        (
            wire::CAPABILITY_ITEM_ROTATE_V1,
            wire::COMMAND_TYPE_ITEM_ROTATE
        )
    );
    assert_eq!(wire::decode(&command.payload), Ok(UseTarget::Item(handle)));
    task.abort();
    Ok(())
}
