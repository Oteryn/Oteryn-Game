//! Optional diagnostics for interactive dev-tools builds only.
//! Ctrl+Shift+F9 toggles the local inspector. OTERYN_DEV_REMOTE=1 opts in
//! to read-only UI counters via JSON-RPC method oteryn/ui on localhost:15702.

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

    if std::env::var("OTERYN_DEV_REMOTE").as_deref() == Ok("1") {
        install_metrics(app);
        app.add_plugins(
            RemoteHttpPlugin::default()
                .with_address(Ipv4Addr::LOCALHOST)
                .with_port(15702),
        );
    }
}

fn attach_inspector(mut commands: Commands, camera: Single<Entity, With<IsDefaultUiCamera>>) {
    commands.entity(*camera).insert(PrimaryEguiContext);
}

fn inspector_visible(keys: Res<ButtonInput<KeyCode>>, mut visible: Local<bool>) -> bool {
    if keys.just_pressed(KeyCode::F9)
        && (keys.pressed(KeyCode::ControlLeft) || keys.pressed(KeyCode::ControlRight))
        && (keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight))
    {
        *visible = !*visible;
    }
    *visible
}

fn install_metrics(app: &mut App) {
    app.add_plugins(RemotePlugin::default());
    // Replace BRP's built-ins *before* installing the HTTP transport. Neither
    // writes nor arbitrary component/resource reads should reach the client.
    let mut methods = RemoteMethods::new();
    methods.insert(
        "oteryn/ui",
        RemoteMethodSystemId::Instant(app.world_mut().register_system(ui_metrics)),
    );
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

    #[test]
    fn only_aggregate_ui_metrics_are_exposed() {
        let mut app = App::new();
        install_metrics(&mut app);
        let methods = app.world().resource::<RemoteMethods>();
        assert_eq!(methods.methods(), ["oteryn/ui"]);
    }
}
