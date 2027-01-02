//! The tutorial's five cards submit only a current server offer.
use super::super::{GameModal, modal::ModalGuard};
use super::{cards, popup};
use crate::bevy_shell::game_ui::dialog::{OtuiDialog, dialog_frame};
use crate::bevy_shell::ui::sheet;
use crate::bevy_shell::{owner::HostOwner, ui::Skins};
use bevy::{
    prelude::*,
    ui::ScrollPosition,
    ui_widgets::{Activate, ScrollArea},
};
use oteryn_client_ui::{
    localization::tr,
    tr,
    tutorial_vocation::{VocationPanel, choices},
};
use oteryn_client_ui_bevy as source;
use std::time::Duration;

#[derive(Default, Resource)]
pub(super) struct State {
    generation: u64,
    last_poll: Option<Duration>,
    prompted: bool,
    hint_pending: bool,
    polled_backpack: Option<oteryn_session::ItemHandle>,
    /// The selected offer that waits for its confirmation.
    pub preview: Option<u8>,
    /// The card under the pointer.
    pub over: Option<u8>,
    /// How far the sheet of each vocation's card has come up, from 0 to 1.
    pub slides: [f32; 6],
    /// The confirmed choice and its name until the server has answered it.
    submitted: Option<(u8, String)>,
    panel: Option<Entity>,
    /// The scrolled offers of the panel.
    list: Option<Entity>,
    rendered: Option<VocationPanel>,
}
#[derive(Component)]
pub struct Choice {
    pub(super) generation: u64,
    pub id: u8,
    pub(super) confirming: bool,
}

#[derive(Component)]
struct RetryOffer(u64);

pub(super) fn install(app: &mut App) {
    app.init_resource::<State>().add_systems(
        Update,
        (project, cards::hover, cards::choose, take_preset)
            .chain()
            .after(super::super::project),
    );
}
pub(super) fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    assets: Res<AssetServer>,
    time: Res<Time<Real>>,
    (mut state, steps): (ResMut<State>, Option<Res<super::State>>),
    scrolled: Query<&ScrollPosition>,
) {
    if state.generation != owner.generation() {
        if let Some(panel) = state.panel.take() {
            commands.entity(panel).despawn();
        }
        *state = State {
            generation: owner.generation(),
            ..Default::default()
        };
    }
    let Some(play) = owner.play.as_ref() else {
        if let Some(panel) = state.panel.take() {
            commands.entity(panel).despawn();
        }
        state.rendered = None;
        state.preview = None;
        return;
    };
    let panel = play.link.tutorial_vocation_panel();
    let prompted = play
        .link
        .notices_panel()
        .tutorial_ids
        .back()
        .is_some_and(|id| *id == popup::WELCOME);
    state.hint_pending |= prompted && !state.prompted;
    state.prompted = prompted;
    let backpack = play.link.main_backpack_handle();
    let restored =
        panel.background_poll_refused && backpack.is_some() && backpack != state.polled_backpack;
    let refresh = (panel.needs_background_poll()
        && (!panel.background_poll_refused || backpack.is_some()))
        || ((state.hint_pending || restored) && !panel.observation.is_some_and(|o| o.offered));
    if panel.selected
        && refresh
        && !panel.pending
        && !panel.observation.is_some_and(|o| o.chosen != 0)
        && state
            .last_poll
            .is_none_or(|last| time.elapsed().saturating_sub(last) >= Duration::from_secs(2))
    {
        play.link.tutorial_vocation_request(None);
        state.last_poll = Some(time.elapsed());
        state.polled_backpack = backpack;
        state.hint_pending = false;
    }
    // The cards come after the welcome window, which the hint opens.
    if steps.is_some_and(|steps| steps.welcomes()) {
        if let Some(panel) = state.panel.take() {
            commands.entity(panel).despawn();
        }
        state.rendered = None;
        return;
    }
    if state.rendered.as_ref() == Some(&panel) {
        return;
    }
    let list = state.list.take();
    let scrolled = list.and_then(|list| scrolled.get(list).ok().cloned());
    if let Some(panel) = state.panel.take() {
        commands.entity(panel).despawn();
    }
    let offered = choices(&panel);
    if offered.is_empty() || panel.pending {
        state.preview = None;
    }
    state.rendered = Some(panel.clone());
    if offered.is_empty() && panel.feedback.is_none() {
        return;
    }
    let root = if offered.is_empty() {
        let root = commands
            .spawn((
                dialog_frame(skins.frame.clone()),
                sheet::named("tutorial.vocation.status"),
                GlobalZIndex(150),
            ))
            .id();
        source::dialog_caption(
            &mut commands,
            root,
            tr!("Choose your vocation"),
            skins.font.clone(),
        );
        root
    } else {
        // The original has no title here, and only a choice closes the window.
        commands
            .spawn((
                OtuiDialog,
                source::frame(skins.frame.clone(), [4.; 4]),
                // One pixel at each side, so that a zoomed row of five does not wrap.
                sheet::named("tutorial.vocation"),
                GlobalZIndex(150),
                GameModal,
                popup::Placed {
                    size: Vec2::new(959., 393.),
                    crest: false,
                },
            ))
            .id()
    };
    if !offered.is_empty() {
        // The cards wrap and scroll on a screen that is narrower than the five.
        let list = commands
            .spawn((
                ScrollArea,
                scrolled.unwrap_or_default(),
                Pickable::default(),
                sheet::named("tutorial.vocation.list"),
                ChildOf(root),
            ))
            .id();
        state.list = Some(list);
        for offer in offered {
            let slide = state.slides.get(usize::from(offer.0)).copied();
            let slide = slide.unwrap_or_default();
            cards::spawn(&mut commands, &skins, &assets, list, offer, slide);
        }
    }
    if let Some(feedback) = panel.feedback {
        let feedback = commands
            .spawn(source::text(
                tr(feedback),
                source::font(skins.font.clone(), false),
            ))
            .id();
        commands.entity(root).add_child(feedback);
    }
    if can_retry_offer(&panel) {
        let retry = commands
            .spawn((
                source::button(skins.buttons.clone(), 220.),
                Name::new("Retry vocation offer"),
                RetryOffer(owner.generation()),
            ))
            .observe(retry_offer)
            .id();
        let caption = commands
            .spawn(source::button_caption(tr!("Retry"), skins.font.clone()))
            .id();
        commands.entity(retry).add_child(caption);
        commands.entity(root).add_child(retry);
    }
    if panel.pending && choices(&panel).is_empty() {
        let waiting = commands
            .spawn(source::text(
                tr!("Waiting for the server"),
                source::font(skins.font.clone(), false),
            ))
            .id();
        commands.entity(root).add_child(waiting);
    }
    state.panel = Some(root);
}

fn can_retry_offer(panel: &VocationPanel) -> bool {
    panel.selected
        && !panel.pending
        && panel.observation.is_none()
        && panel.background_poll_refused
        && panel.background_poll_retried
}

fn retry_offer(
    event: On<Activate>,
    buttons: Query<&RetryOffer>,
    owner: NonSend<HostOwner>,
    guard: ModalGuard,
) {
    if guard.allows(event.entity)
        && let Ok(retry) = buttons.get(event.entity)
        && retry.0 == owner.generation()
        && let Some(play) = &owner.play
        && can_retry_offer(&play.link.tutorial_vocation_panel())
    {
        play.link.tutorial_vocation_request(None);
    }
}

/// The hotkey preset follows only a choice that the server has taken.
fn take_preset(mut owner: NonSendMut<HostOwner>, mut state: ResMut<State>) {
    if state.submitted.is_none() {
        return;
    }
    let panel = owner
        .play
        .as_ref()
        .map(|play| play.link.tutorial_vocation_panel());
    if panel.as_ref().is_some_and(|panel| panel.pending) {
        return;
    }
    let chosen = panel
        .and_then(|panel| panel.observation)
        .map_or(0, |observation| observation.chosen);
    if let Some((id, name)) = state.submitted.take()
        && id == chosen
    {
        select_preset(&mut owner, &name);
    }
}

/// The player's hotkey preset named after the vocation comes with the choice.
fn select_preset(owner: &mut HostOwner, vocation: &str) {
    let mut preferences = owner.settings.preferences.clone();
    if preferences.hotkey_contexts.presets.contains_key(vocation)
        && preferences.hotkey_contexts.selected != vocation
        && preferences.switch_hotkey_preset(vocation).is_ok()
    {
        owner.settings.apply(preferences);
    }
}

pub(super) fn activate(
    event: On<Activate>,
    buttons: Query<&Choice>,
    owner: NonSend<HostOwner>,
    guard: ModalGuard,
    mut state: ResMut<State>,
) {
    if !guard.allows(event.entity) {
        return;
    }
    if let Ok(choice) = buttons.get(event.entity)
        && choice.generation == owner.generation()
        && let Some(play) = &owner.play
    {
        if choice.confirming {
            if state.preview.take() == Some(choice.id) {
                let panel = play.link.tutorial_vocation_panel();
                play.link.tutorial_vocation_request(Some(choice.id));
                state.submitted = choices(&panel)
                    .into_iter()
                    .find(|(id, _)| *id == choice.id)
                    .map(|(id, name)| (id, name.to_string()));
            }
        } else {
            state.preview = Some(choice.id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tutorial_vocation_polls_again_when_the_backpack_returns()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut owner = HostOwner::new(None)?;
        let (link, mut rx, outbox) = crate::play::play_channel();
        outbox.bevy_tutorial_vocation_initialize();
        owner.play = Some(crate::bevy_shell::owner::ActivePlay {
            link,
            view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        });
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Font>()
            .insert_non_send(owner)
            .add_systems(Startup, crate::bevy_shell::ui::setup);
        install(&mut app);
        app.update();
        rx.try_recv()?;
        let mut result = oteryn_session::GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_session::CommandStatus::Rejected,
            payload: vec![],
        };
        outbox.bevy_tutorial_vocation_result(&result);
        crate::play::PlayLink::bevy_items_fixture(
            &outbox,
            Some(oteryn_session::CharacterInventory {
                main_backpack: Some(oteryn_session::ItemEntry {
                    appearance_id: 0,
                    handle: 1.try_into()?,
                    item_definition_ref: 1.try_into()?,
                    count: 1.try_into()?,
                    sub_type: 0,
                }),
                ..Default::default()
            }),
            None,
            false,
            false,
        );
        app.update();
        assert!(
            rx.try_recv().is_err(),
            "backpack changes respect the poll interval"
        );
        app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
            Duration::from_secs(2),
        ));
        app.update();
        assert!(
            rx.try_recv().is_ok(),
            "restored backpack must prompt a fresh poll"
        );
        result.command_id = 2;
        result.server_sequence = 2;
        result.status = oteryn_session::CommandStatus::Accepted;
        result.payload = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../crates/client-ui/src/features/0504-tutorial-vocation/fixtures/offer.bin"
        ))
        .to_vec();
        outbox.bevy_tutorial_vocation_result(&result);
        app.update();
        assert_eq!(
            app.world_mut().query::<&Choice>().iter(app.world()).count(),
            5
        );
        assert!(rx.try_recv().is_err());
        Ok(())
    }

    #[test]
    fn tutorial_vocation_retry_recovers_after_two_offer_refusals()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut owner = HostOwner::new(None)?;
        let (link, mut rx, outbox) = crate::play::play_channel();
        outbox.bevy_tutorial_vocation_initialize();
        owner.play = Some(crate::bevy_shell::owner::ActivePlay {
            link,
            view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        });
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Font>()
            .insert_non_send(owner)
            .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
                Duration::from_secs(2),
            ))
            .add_systems(Startup, crate::bevy_shell::ui::setup);
        install(&mut app);
        app.update();
        rx.try_recv()?;
        outbox.bevy_tutorial_vocation_result(&oteryn_session::GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_session::CommandStatus::Rejected,
            payload: Vec::new(),
        });
        crate::play::PlayLink::bevy_items_fixture(
            &outbox,
            Some(oteryn_session::CharacterInventory {
                main_backpack: Some(oteryn_session::ItemEntry {
                    appearance_id: 0,
                    handle: 1.try_into()?,
                    item_definition_ref: 1.try_into()?,
                    count: 1.try_into()?,
                    sub_type: 0,
                }),
                ..Default::default()
            }),
            None,
            false,
            false,
        );
        app.update();
        rx.try_recv()?;
        outbox.bevy_tutorial_vocation_result(&oteryn_session::GatedCommandResult {
            command_id: 2,
            server_sequence: 2,
            status: oteryn_session::CommandStatus::Rejected,
            payload: Vec::new(),
        });
        app.update();
        assert!(
            rx.try_recv().is_err(),
            "second refusal should wait for player action"
        );
        let retry = app
            .world_mut()
            .query::<(Entity, &Name)>()
            .iter(app.world())
            .find_map(|(entity, name)| (name.as_str() == "Retry vocation offer").then_some(entity))
            .ok_or("failed vocation panel lacks a retry action")?;
        app.world_mut().trigger(Activate { entity: retry });
        let crate::combat_input::PlayCommand::Feature(command) = rx.try_recv()? else {
            return Err("expected vocation offer query".into());
        };
        assert_eq!(
            command.kind,
            oteryn_session::tutorial_vocation::COMMAND_TYPE_TUTORIAL_VOCATION
        );
        assert!(command.payload.is_empty());
        outbox.bevy_tutorial_vocation_result(&oteryn_session::GatedCommandResult {
            command_id: 3,
            server_sequence: 3,
            status: oteryn_session::CommandStatus::Accepted,
            payload: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../crates/client-ui/src/features/0504-tutorial-vocation/fixtures/offer.bin"
            ))
            .to_vec(),
        });
        app.update();
        assert_eq!(
            app.world_mut().query::<&Choice>().iter(app.world()).count(),
            5
        );
        Ok(())
    }

    #[test]
    fn a_polish_player_reads_the_offer_in_polish() -> Result<(), Box<dyn std::error::Error>> {
        use oteryn_client_ui::localization::{Language, with_language};
        let mut owner = HostOwner::new(None)?;
        let (link, _rx, outbox) = crate::play::play_channel();
        outbox.bevy_tutorial_vocation_initialize();
        owner.play = Some(crate::bevy_shell::owner::ActivePlay {
            link,
            view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        });
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Font>()
            .insert_non_send(owner)
            .add_systems(Startup, crate::bevy_shell::ui::setup);
        install(&mut app);
        // The test language belongs to this thread.
        app.edit_schedule(Update, |schedule| {
            schedule.set_executor(bevy::ecs::schedule::SingleThreadedExecutor::new());
        });
        app.update();
        outbox.bevy_tutorial_vocation_result(&oteryn_session::GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_session::CommandStatus::Accepted,
            payload: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../crates/client-ui/src/features/0504-tutorial-vocation/fixtures/offer.bin"
            ))
            .to_vec(),
        });
        with_language(Language::Pl, || app.update());
        let world = app.world_mut();
        let texts: Vec<_> = world
            .query::<&Text>()
            .iter(world)
            .map(|text| text.0.clone())
            .collect();
        for told in [
            "Wybierz: Rycerz",
            "Miecz, topór i maczuga",
            "Wytrzymały wojownik walczący wręcz",
        ] {
            assert!(texts.iter().any(|text| text == told), "{told}: {texts:?}");
        }
        Ok(())
    }

    #[test]
    fn offered_choice_survives_poll_interval() -> Result<(), Box<dyn std::error::Error>> {
        let mut owner = HostOwner::new(None)?;
        let hotkeys = &mut owner.settings.preferences;
        hotkeys.add_hotkey_profile("Paladin")?;
        hotkeys.select_hotkey_profile("Default")?;
        let (link, mut rx, outbox) = crate::play::play_channel();
        outbox.bevy_tutorial_vocation_initialize();
        owner.play = Some(crate::bevy_shell::owner::ActivePlay {
            link,
            view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        });
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Font>()
            .insert_non_send(owner)
            .add_systems(Startup, crate::bevy_shell::ui::setup);
        install(&mut app);
        app.update();
        rx.try_recv()?;
        outbox.bevy_tutorial_vocation_result(&oteryn_session::GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_session::CommandStatus::Accepted,
            payload: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../crates/client-ui/src/features/0504-tutorial-vocation/fixtures/offer.bin"
            ))
            .to_vec(),
        });
        app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
            Duration::from_secs(3),
        ));
        app.update();
        let mut icons: Vec<_> = app
            .world_mut()
            .query::<&ImageNode>()
            .iter(app.world())
            .filter_map(|image| {
                image
                    .rect
                    .filter(|rect| rect.size() == Vec2::splat(32.))
                    .map(|rect| (rect.min.x / 32.) as u32)
            })
            .collect();
        for node in app.world_mut().query::<&ImageNode>().iter(app.world()) {
            if let Some(rect) = node.rect {
                let asset = node.image.path().ok_or("missing spell atlas path")?;
                let sheet = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../apps/client/installer/ui-assets")
                    .join(asset.path());
                let bytes = std::fs::read(sheet)?;
                assert_eq!(bytes.get(..8), Some(&b"\x89PNG\r\n\x1a\n"[..]));
                let width = u32::from_be_bytes(bytes[16..20].try_into()?);
                let height = u32::from_be_bytes(bytes[20..24].try_into()?);
                assert!(rect.max.x <= width as f32 && rect.max.y <= height as f32);
            }
        }
        icons.sort_unstable();
        assert_eq!(icons, [19, 21, 38, 41, 46, 102, 153, 155, 169, 177]);
        assert!(
            app.world_mut()
                .query::<&crate::bevy_shell::game_ui::parts::HoverText>()
                .iter(app.world())
                .any(|text| text.0 == "Great Fire Wave"),
            "the installed theme can preview genuine spells without an external atlas"
        );
        let entity = app
            .world_mut()
            .query::<(Entity, &Choice)>()
            .iter(app.world())
            .find(|(_, c)| c.id == 4)
            .ok_or("choice")?
            .0;
        let offers = |app: &mut App| {
            let world = app.world_mut();
            world
                .query_filtered::<(Entity, &Name), With<ScrollArea>>()
                .iter(world)
                .find(|(_, name)| name.as_str() == "tutorial.vocation.list")
                .map(|(entity, _)| entity)
                .ok_or("the list of offers")
        };
        let list = offers(&mut app)?;
        assert!(
            std::iter::successors(Some(entity), |at| {
                app.world().get::<ChildOf>(*at).map(ChildOf::parent)
            })
            .any(|above| above == list),
            "a low window scrolls to the last offer"
        );
        app.world_mut()
            .entity_mut(list)
            .insert(ScrollPosition(Vec2::new(0., 40.)));
        app.world_mut().trigger(Activate { entity });
        assert!(rx.try_recv().is_err(), "preview must await confirmation");
        app.update();
        let list = offers(&mut app)?;
        assert_eq!(
            app.world().get::<ScrollPosition>(list).map(|at| at.0.y),
            Some(40.),
            "picking an offer keeps the place in the list"
        );
        let confirm = app
            .world_mut()
            .query::<(Entity, &Name)>()
            .iter(app.world())
            .find(|(_, name)| name.as_str() == "Confirm vocation")
            .ok_or("confirm button")?
            .0;
        app.world_mut().trigger(Activate { entity: confirm });
        let crate::combat_input::PlayCommand::Feature(command) = rx.try_recv()? else {
            return Err("vocation command".into());
        };
        assert_eq!(command.payload, [4]);
        let preset = |app: &App| {
            let owner = app.world().non_send::<HostOwner>();
            owner.settings.preferences.hotkey_contexts.selected.clone()
        };
        app.update();
        assert_eq!(preset(&app), "Default", "the server has not answered");
        let waiting = tr!("Waiting for the server");
        assert!(
            !(app.world_mut().query::<&Text>())
                .iter(app.world())
                .any(|text| text.0 == waiting),
            "the window grew below the five choices"
        );
        let taken = oteryn_session::tutorial_vocation::Observation {
            offered: false,
            chosen: 4,
        };
        outbox.bevy_tutorial_vocation_result(&oteryn_session::GatedCommandResult {
            command_id: 2,
            server_sequence: 2,
            status: oteryn_session::CommandStatus::Accepted,
            payload: taken.encode().ok_or("choice")?,
        });
        app.update();
        assert_eq!(
            preset(&app),
            "Paladin",
            "the preset named after the vocation comes with it"
        );
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../../features/0504-tutorial-vocation/tests/native_poll.rs"]
mod native_poll;

#[cfg(test)]
mod audit_reconnect_tests {
    use super::*;
    #[test]
    fn eligible_tutorial_reconnect_resumes_committed_vocation_step_once()
    -> Result<(), Box<dyn std::error::Error>> {
        // audit row L12-213
        let (link, mut commands, outbox) = crate::play::play_channel();
        outbox.bevy_tutorial_vocation_initialize();
        link.tutorial_vocation_request(None);
        assert!(commands.try_recv().is_ok());
        // The acknowledgement is lost; re-entry supplies the committed offer snapshot.
        outbox.bevy_tutorial_vocation_initialize();
        link.tutorial_vocation_request(None);
        assert!(commands.try_recv().is_ok());
        outbox.bevy_tutorial_vocation_result(&oteryn_session::GatedCommandResult {
            command_id: 2,
            server_sequence: 2,
            status: oteryn_session::CommandStatus::Accepted,
            payload: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../crates/client-ui/src/features/0504-tutorial-vocation/fixtures/offer.bin"
            ))
            .to_vec(),
        });
        let panel = link.tutorial_vocation_panel();
        assert!(panel.observation.is_some_and(|value| value.offered));
        assert!(!panel.pending);
        assert!(commands.try_recv().is_err());
        Ok(())
    }
}
