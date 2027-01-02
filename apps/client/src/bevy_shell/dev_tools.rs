//! Optional diagnostics for interactive dev-tools builds only.
//! Ctrl+Shift+F9 toggles the local inspector. OTERYN_DEV_REMOTE=1 opts in
//! to JSON-RPC on localhost:15702: UI counters by method oteryn/ui, and the
//! interface nodes of the game screen by the methods in `nodes`.

mod nodes;

use bevy::prelude::*;
use bevy_inspector_egui::{
    bevy_egui::{EguiGlobalSettings, EguiPlugin, PrimaryEguiContext},
    quick::WorldInspectorPlugin,
};
use bevy_remote::{
    BrpResult, RemoteMethodSystemId, RemoteMethods, RemotePlugin, http::RemoteHttpPlugin,
};
use serde_json::{Value, json};
use std::net::Ipv4Addr;

pub(super) fn install(app: &mut App) {
    // The map and minimap also have cameras. Never attach egui to either.
    app.insert_resource(EguiGlobalSettings {
        auto_create_primary_context: false,
        ..default()
    })
    .add_plugins(EguiPlugin::default())
    .add_plugins(WorldInspectorPlugin::new().run_if(inspector_visible))
    .add_systems(Startup, attach_inspector.after(super::ui::setup));

    install_remote(app, std::env::var("OTERYN_DEV_REMOTE").ok().as_deref());
}

fn install_remote(app: &mut App, switch: Option<&str>) {
    if switch != Some("1") {
        return;
    }
    install_methods(app);
    app.add_plugins(
        RemoteHttpPlugin::default()
            .with_address(Ipv4Addr::LOCALHOST)
            .with_port(15702),
    );
}

fn attach_inspector(mut commands: Commands, camera: Single<Entity, With<IsDefaultUiCamera>>) {
    commands.entity(*camera).insert(PrimaryEguiContext);
}

fn inspector_visible(
    keys: Res<ButtonInput<KeyCode>>,
    capture: super::audit::KeyCapture,
    mut visible: Local<bool>,
) -> bool {
    if keys.just_pressed(KeyCode::F9)
        && (keys.pressed(KeyCode::ControlLeft) || keys.pressed(KeyCode::ControlRight))
        && (keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight))
        && !capture.active()
    {
        *visible = !*visible;
    }
    *visible
}

fn install_methods(app: &mut App) {
    app.add_plugins(RemotePlugin::default());
    // Replace BRP's built-ins *before* installing the HTTP transport. Neither
    // arbitrary component writes and reads nor resources should reach the client.
    let mut methods = RemoteMethods::new();
    methods.insert(
        "oteryn/ui",
        RemoteMethodSystemId::Instant(app.world_mut().register_system(ui_metrics)),
    );
    nodes::install(app, &mut methods);
    app.insert_resource(methods);
}

fn ui_metrics(
    _: In<Option<Value>>,
    nodes: Query<&InheritedVisibility, With<Node>>,
    windows: Query<&Window>,
) -> BrpResult {
    Ok(json!({
        "nodes": nodes.iter().len(),
        "visible_nodes": nodes.iter().filter(|v| v.get()).count(),
        "windows": windows.iter().map(|w| json!({
            "width_px": w.physical_width(),
            "height_px": w.physical_height(),
            "scale_factor": w.scale_factor(),
        })).collect::<Vec<_>>(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_remote::http::{HostAddress, HostPort};

    #[test]
    fn only_ui_metrics_and_interface_nodes_are_exposed() {
        let mut app = App::new();
        install_remote(&mut app, Some("1"));
        let mut methods = app.world().resource::<RemoteMethods>().methods();
        methods.sort();
        assert_eq!(
            methods,
            [
                "oteryn/ui",
                "world.get_components",
                "world.list_components",
                "world.mutate_components",
                "world.query"
            ]
        );
        assert!(app.world().resource::<HostAddress>().0.is_loopback());
        assert_eq!(app.world().resource::<HostPort>().0, 15702);
    }

    #[test]
    fn nothing_listens_without_the_switch() {
        for switch in [None, Some(""), Some("0"), Some("15702")] {
            let mut app = App::new();
            install_remote(&mut app, switch);
            assert!(!app.is_plugin_added::<RemotePlugin>(), "{switch:?}");
            assert!(!app.is_plugin_added::<RemoteHttpPlugin>(), "{switch:?}");
        }
    }
}
