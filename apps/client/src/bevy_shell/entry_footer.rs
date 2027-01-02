//! Shared entry controls use the live client preferences and the existing title audio worker.
use super::{
    game_ui::GameModal,
    login::{EntryArt, masthead::LoginFooterParent},
    owner::HostOwner,
};
use crate::bevy_shell::ui::sheet;
use bevy::{input_focus::InputFocus, prelude::*, ui_widgets::Activate};
use oteryn_client_ui::localization::set_default;

#[path = "../launcher/footer.rs"]
mod footer;
#[path = "../launcher/language.rs"]
mod language;
#[path = "../launcher/latency.rs"]
mod latency;

pub(super) fn install(app: &mut App) {
    let lang = app
        .world()
        .non_send::<HostOwner>()
        .settings
        .preferences
        .language();
    app.register_required_components_with::<footer::FooterOverlay, GameModal>(|| GameModal);
    app.add_plugins((
        language::LauncherLanguages(lang),
        latency::LoginLatencyPlugin,
        footer::LauncherFooter,
    ))
    .init_resource::<latency::LoginGateway>()
    .init_resource::<music::MusicState>()
    .add_observer(music::toggle)
    .add_systems(PostStartup, spawn)
    .add_systems(Update, (sync, layout))
    .add_systems(
        PostUpdate,
        protect_names
            .before(bevy::ui::UiSystems::Prepare)
            .before(language::Localize),
    );
}

#[derive(Component)]
struct StatusLayer;
fn spawn(
    mut commands: Commands,
    roots: Query<Entity, With<LoginFooterParent>>,
    art: Option<Res<EntryArt>>,
    picker: Query<Entity, With<super::game_ui::CharacterPicker>>,
    alerts: Query<Entity, With<super::login::LoginAlert>>,
) {
    if let (Ok(parent), Some(art)) = (roots.single(), art) {
        let layer = commands
            .spawn((
                StatusLayer,
                sheet::styled(
                    "entry.status",
                    Node {
                        position_type: PositionType::Absolute,
                        width: percent(100.),
                        height: percent(100.),
                        ..default()
                    },
                ),
                Pickable::IGNORE,
                GlobalZIndex(202),
            ))
            .id();
        commands.insert_resource(language::LocaleRoot {
            login: parent,
            footer: layer,
            picker: picker.single().ok(),
            alert: alerts.single().ok(),
            names: default(),
        });
        footer::spawn(&mut commands, layer, &art.sans, None);
    }
}

fn protect_names(
    owner: NonSend<HostOwner>,
    scope: Option<ResMut<language::LocaleRoot>>,
    mut last: Local<Option<u64>>,
) {
    let Some(mut scope) = scope else {
        return;
    };
    let request = owner.selection.pending();
    let id = request.map(|r| r.id);
    if *last == id {
        return;
    }
    *last = id;
    scope.names.clear();
    if let Some(request) = request {
        for row in &request.rows {
            scope.names.insert(row.character.name.clone());
            scope.names.insert(row.world_name.clone());
            scope
                .names
                .extend(row.channels.iter().map(|channel| channel.name.clone()));
        }
    }
}

/// The open world, channel or character choice.
fn choice(owner: &HostOwner) -> Option<u64> {
    let selection = &owner.selection;
    selection
        .pending()
        .map(|request| request.id)
        .or_else(|| selection.topology_pending().map(|request| request.id))
}

fn shown(owner: &HostOwner, external: bool) -> bool {
    !owner.settings.open
        && (choice(owner).is_some()
            || (owner.login.visible
                && !external
                && !owner.login.advanced
                && owner.login.form.alert().is_none()
                && !owner.login.bulletin.visible))
}

fn sync(
    owner: NonSend<HostOwner>,
    mut music: ResMut<music::MusicState>,
    mut gateway: ResMut<latency::LoginGateway>,
    mut lang: ResMut<language::LauncherLanguage>,
) {
    let on_login = owner.login.visible || choice(&owner).is_some();
    let address = on_login.then_some(owner.login.form.settings.gateway_url.as_str());
    if gateway.0.as_deref() != address {
        gateway.0 = address.map(str::to_owned);
    }
    let prefs = &owner.settings.preferences;
    music.0 = !prefs.audio.anthem || !music::audible(prefs.audio);
    if lang.0 != prefs.language() {
        lang.0 = prefs.language();
        set_default(lang.0);
    }
}

mod launcher_ui {
    use super::*;
    pub(super) fn choose(
        event: On<Activate>,
        options: Query<&language::LanguageOption>,
        mut owner: NonSendMut<HostOwner>,
    ) {
        let Ok(option) = options.get(event.entity) else {
            return;
        };
        if !shown(&owner, false) || owner.settings.preferences.language() == option.0 {
            return;
        }
        let mut prefs = owner.settings.preferences.clone();
        prefs.set_language(option.0);
        owner.settings.apply(prefs);
    }
}

mod music {
    use super::*;
    #[derive(Component)]
    pub(super) struct MusicButton;
    #[derive(Resource, Default)]
    pub(super) struct MusicState(pub(super) bool);
    impl MusicState {
        pub(super) fn is_muted(&self) -> bool {
            self.0
        }
    }
    pub(super) fn audible(settings: crate::play::AudioSettings) -> bool {
        settings.channel_gain(
            oteryn_session::PresentationSource::Global,
            crate::play::SoundChannel::Music,
        ) > 0.
    }
    pub(super) fn toggle(
        event: On<Activate>,
        buttons: Query<(), With<MusicButton>>,
        mut owner: NonSendMut<HostOwner>,
    ) {
        if !buttons.contains(event.entity)
            || !shown(&owner, false)
            || !audible(owner.settings.preferences.audio)
        {
            return;
        }
        let mut prefs = owner.settings.preferences.clone();
        prefs.audio.anthem = !prefs.audio.anthem;
        owner.settings.apply(prefs);
    }
}
#[allow(clippy::too_many_arguments)] // Layout, dialog and focus change together when the entry screen does.
fn layout(
    owner: NonSend<HostOwner>,
    mut layer: Single<&mut Node, With<StatusLayer>>,
    mut parts: Query<
        (&footer::Part, &mut Node, Option<&mut BackgroundColor>),
        Without<StatusLayer>,
    >,
    launcher: Option<Res<super::LauncherLogin>>,
    mut dialog: ResMut<footer::FooterDialog>,
    mut commands: Commands,
    mut focus: ResMut<InputFocus>,
    mut previous: Local<Option<(bool, Option<u64>)>>,
) {
    let choice = choice(&owner);
    let selecting = choice.is_some();
    let visible = shown(&owner, launcher.is_some());
    let route = (visible, choice);
    if *previous != Some(route) || !visible {
        *previous = Some(route);
        dialog.hide(&mut commands, &mut focus);
    }
    let display = if visible {
        Display::Flex
    } else {
        Display::None
    };
    if layer.display != display {
        layer.display = display;
    }
    for (part, mut node, bg) in &mut parts {
        match part {
            footer::Part::Tools => {
                let grow = 1.;
                if node.flex_grow != grow {
                    node.flex_grow = grow;
                }
            }
            footer::Part::Bar => {
                if let Some(mut bg) = bg {
                    let c = if selecting {
                        Color::NONE
                    } else {
                        Color::srgba_u8(40, 42, 50, 255)
                    };
                    if bg.0 != c {
                        bg.0 = c;
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_client_ui::localization::Language;

    fn activate(app: &mut App, name: &str) -> Result<(), Box<dyn std::error::Error>> {
        let entity = app
            .world_mut()
            .query::<(Entity, &Name)>()
            .iter(app.world())
            .find_map(|(id, n)| (n.as_str() == name).then_some(id))
            .ok_or_else(|| format!("missing button {name}"))?;
        app.world_mut().trigger(Activate { entity });
        app.world_mut().flush();
        Ok(())
    }

    #[test]
    fn footer_actions_follow_the_active_entry_page() -> Result<(), Box<dyn std::error::Error>> {
        let mut owner = HostOwner::new(None)?;
        owner.request_login();
        owner.settings.preferences.set_language(Language::Pl);
        let mut app = App::new();
        app.insert_non_send(owner)
            .init_resource::<InputFocus>()
            .init_resource::<footer::FooterDialog>()
            .insert_resource(language::LauncherLanguage(Language::Pl))
            .register_required_components_with::<footer::FooterOverlay, GameModal>(|| GameModal)
            .add_observer(launcher_ui::choose)
            .add_observer(music::toggle)
            .add_systems(Update, layout);
        let root = app.world_mut().spawn((StatusLayer, Node::default())).id();
        footer::spawn(
            &mut app.world_mut().commands(),
            root,
            &Handle::default(),
            None,
        );
        app.update();
        for locale in [Language::En, Language::Pl] {
            activate(&mut app, "Język")?;
            let active = app
                .world_mut()
                .query_filtered::<Entity, (With<GameModal>, With<footer::FooterOverlay>)>()
                .iter(app.world())
                .count();
            assert_eq!(active, 1);
            activate(&mut app, locale.name())?;
            assert_eq!(
                app.world()
                    .non_send::<HostOwner>()
                    .settings
                    .preferences
                    .language(),
                locale
            );
            assert!(!app.world().resource::<footer::FooterDialog>().is_open());
            app.world_mut()
                .resource_mut::<language::LauncherLanguage>()
                .0 = locale;
        }
        let audio = app
            .world()
            .non_send::<HostOwner>()
            .settings
            .preferences
            .audio;
        activate(&mut app, "Muzyka")?;
        assert_eq!(
            app.world()
                .non_send::<HostOwner>()
                .settings
                .preferences
                .audio
                .anthem,
            !audio.anthem
        );
        activate(&mut app, "Historia zmian")?;
        assert!(app.world().resource::<footer::FooterDialog>().is_open());
        crate::bevy_shell::preview_selection::open(
            &mut app.world_mut().non_send_mut::<HostOwner>(),
        );
        app.update();
        assert!(!app.world().resource::<footer::FooterDialog>().is_open());
        assert_eq!(app.world().resource::<InputFocus>().get(), None);
        activate(&mut app, "Muzyka")?;
        assert_eq!(
            app.world()
                .non_send::<HostOwner>()
                .settings
                .preferences
                .audio,
            audio
        );
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .settings
            .preferences
            .audio
            .muted = true;
        activate(&mut app, "Muzyka")?;
        assert_eq!(
            app.world()
                .non_send::<HostOwner>()
                .settings
                .preferences
                .audio
                .anthem,
            audio.anthem
        );
        Ok(())
    }
}
