//! Row 155: the Sound page selects the audio output device; empty means the system default.
use super::*;
use bevy::ui_widgets::Activate;

#[derive(Component)]
pub struct Device(pub String);

/// The system default, then the host's devices; a saved device that is missing stays listed.
pub fn choices(saved: &str, mut names: Vec<String>) -> Vec<String> {
    if !saved.is_empty() && !names.iter().any(|name| name == saved) {
        names.push(saved.to_owned());
    }
    std::iter::once(String::new()).chain(names).collect()
}

pub fn build(
    commands: &mut Commands,
    parent: Entity,
    skins: &Skins,
    draft: &crate::play::ReferencePreferences,
) {
    widgets::help::heading(
        commands,
        parent,
        skins,
        "Audio Output Device",
        "sound.device",
    );
    let bar = section::bar(commands, parent);
    add_choices(commands, bar, skins, &draft.audio_device, vec![]);
    let task = bevy_tasks::IoTaskPool::get().spawn(async { crate::play::audio_device_names() });
    commands.entity(bar).try_insert(DeviceList {
        task,
        saved: draft.audio_device.clone(),
    });
}

#[derive(Component)]
pub(super) struct DeviceList {
    task: bevy_tasks::Task<Vec<String>>,
    saved: String,
}

pub(super) fn finish(
    mut commands: Commands,
    skins: Res<Skins>,
    mut lists: Query<(Entity, &mut DeviceList)>,
) {
    for (bar, mut list) in &mut lists {
        if let Some(names) = bevy_tasks::futures::check_ready(&mut list.task) {
            commands
                .entity(bar)
                .despawn_children()
                .remove::<DeviceList>();
            add_choices(&mut commands, bar, &skins, &list.saved, names);
        }
    }
}

fn add_choices(
    commands: &mut Commands,
    bar: Entity,
    skins: &Skins,
    saved: &str,
    names: Vec<String>,
) {
    for name in choices(saved, names) {
        let caption = if name.is_empty() {
            "System default"
        } else {
            name.as_str()
        };
        let button = section::action(
            commands,
            bar,
            skins,
            caption,
            300.,
            &format!("sound.device.{caption}"),
            name == saved,
        );
        commands
            .entity(button)
            .try_insert(Device(name))
            .observe(select);
    }
}

pub fn select(
    event: On<Activate>,
    devices: Query<&Device>,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<OptionsState>,
    guard: ModalGuard,
) {
    if !section::editable(&owner, &state, &guard, event.entity, Page::Sound) {
        return;
    }
    let Ok(device) = devices.get(event.entity) else {
        return;
    };
    let name = device.0.clone();
    owner.edit_preferences(|draft| draft.audio_device = name);
    state.revision = state.revision.wrapping_add(1);
}

#[cfg(test)]
#[test]
fn rv3404_device_list_never_enumerates_on_the_frame() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .add_systems(Startup, crate::bevy_shell::ui::setup)
        .add_systems(Update, |mut commands: Commands, skins: Res<Skins>| {
            let parent = commands.spawn_empty().id();
            build(&mut commands, parent, &skins, &Default::default());
        });
    crate::play::check_audio_frame(|| app.update());
}
