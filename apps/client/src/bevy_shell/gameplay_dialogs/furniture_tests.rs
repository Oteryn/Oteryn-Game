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
fn rotate_context_submits_the_clicked_ground_handle() -> Result {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> std::result::Result<(), String> {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| e.to_string())?
                .block_on(async {
                    tokio::time::timeout(std::time::Duration::from_secs(5), rotate_context())
                        .await
                        .map_err(|e| e.to_string())?
                        .map_err(|e| e.to_string())
                })
        })?
        .join()
        .map_err(|_| "rotate test thread failed")??;
    Ok(())
}

async fn rotate_context() -> Result {
    use oteryn_protocol_oteryn::{item_rotate, world_object::UseTarget};

    let (mut app, _, _) = app()?;
    let (link, commands, outbox) = play_channel();
    let (sent, mut replies) = tokio::sync::mpsc::unbounded_channel();
    let mut item = furniture()?;
    let handle = 7.try_into()?;
    item.detail = EntityDetail::ObjectWithAppearance {
        item_definition_ref: 42,
        quantity: 1,
        item_handle: Some(handle),
        // The pinned appearance catalogue carries the Rotate flag for this object.
        appearance_id: 2025.try_into()?,
    };
    let mut view = PlayView::new(TileCoord::new(100, 100), 7, &[])?.with_entities(vec![item])?;
    view.prime_icon_assets(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    app.world_mut().non_send_mut::<HostOwner>().play =
        Some(super::super::owner::ActivePlay { view, link });
    let task = tokio::spawn(crate::play::run_session(RotatePeer(sent), commands, outbox));
    loop {
        if app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .is_some_and(|play| play.link.cyclopedia_character_panel().selected)
        {
            break;
        }
        tokio::task::yield_now().await;
    }
    open_context(&mut app);
    choose(&mut app, "Rotate")?;
    let command = replies.recv().await.ok_or("rotation session closed")?;
    assert_eq!(command.capability, item_rotate::CAPABILITY_ITEM_ROTATE_V1);
    assert_eq!(command.kind, item_rotate::COMMAND_TYPE_ITEM_ROTATE);
    assert_eq!(
        item_rotate::decode(&command.payload),
        Ok(UseTarget::Item(handle))
    );
    task.abort();
    Ok(())
}

struct RotatePeer(tokio::sync::mpsc::UnboundedSender<FeatureCommand>);

impl crate::play::Stepper for RotatePeer {
    fn feature_selected(&self, capability: u32) -> bool {
        [
            199,
            oteryn_protocol_oteryn::item_rotate::CAPABILITY_ITEM_ROTATE_V1,
        ]
        .contains(&capability)
    }

    async fn feature(
        &mut self,
        command: &FeatureCommand,
    ) -> std::result::Result<GatedCommandResult, oteryn_session::SessionError> {
        use oteryn_protocol_oteryn::item_rotate::{UseDisposition, encode_use_result};
        self.0
            .send(command.clone())
            .map_err(|_| oteryn_session::SessionError::SessionUnusable)?;
        Ok(accepted(
            encode_use_result(UseDisposition::Committed)
                .map_err(|_| oteryn_session::SessionError::SessionUnusable)?,
        ))
    }

    async fn serve(
        &mut self,
        duration: std::time::Duration,
    ) -> std::result::Result<(), oteryn_session::SessionError> {
        tokio::time::sleep(duration).await;
        Ok(())
    }

    fn drain(&mut self) -> Vec<oteryn_session::SessionEvent> {
        Vec::new()
    }

    async fn step(
        &mut self,
        _: oteryn_session::StepDirection,
    ) -> std::result::Result<oteryn_session::StepOutcome, oteryn_session::SessionError> {
        Err(oteryn_session::SessionError::SessionUnusable)
    }

    async fn combat(
        &mut self,
        _: crate::combat_input::CombatCommand,
    ) -> std::result::Result<crate::combat_input::CombatReport, oteryn_session::SessionError> {
        Err(oteryn_session::SessionError::SessionUnusable)
    }

    async fn logout(
        &mut self,
    ) -> std::result::Result<Option<oteryn_session::LogoutResult>, oteryn_session::SessionError>
    {
        Ok(None)
    }
}
