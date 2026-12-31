use super::*;
use bevy::{
    remote::http::{HostAddress, HostPort},
    text::EditableText,
};
use serde_json::json;

type Checked = Result<(), Box<dyn std::error::Error>>;

fn app(port: Option<&str>) -> App {
    let mut app = App::new();
    app.insert_sub_app(RenderApp, SubApp::new());
    install(&mut app, |name| {
        assert_eq!(name, PORT_ENV);
        port.map(str::to_owned)
    });
    app
}

/// The app of an offline game screen, without a login.
fn playing() -> Result<App, Box<dyn std::error::Error>> {
    let mut app = app(Some("4000"));
    let mut owner = HostOwner::new(None)?;
    let (link, _commands, _events) = crate::play::play_channel();
    owner.preview_hud(link)?;
    app.insert_non_send(owner);
    Ok(app)
}

#[test]
fn nothing_listens_without_a_usable_port() {
    for port in [None, Some(""), Some("0"), Some("70000"), Some("0.0.0.0:80")] {
        let app = app(port);
        assert!(!app.is_plugin_added::<RemotePlugin>(), "{port:?}");
        assert!(!app.is_plugin_added::<RemoteHttpPlugin>(), "{port:?}");
        assert!(!app.world().contains_resource::<HostAddress>(), "{port:?}");
    }
}

#[test]
fn only_loopback_and_only_the_main_world_are_served() {
    let app = app(Some("4000"));
    let world = app.world();
    assert!(world.resource::<HostAddress>().0.is_loopback());
    assert_eq!(world.resource::<HostPort>().0, 4000);
    let render = app.sub_app(RenderApp).world();
    assert!(!render.contains_resource::<HostAddress>());
    assert!(!render.contains_resource::<RemoteMethods>());
}

#[test]
fn only_the_interface_methods_are_offered() {
    let app = app(Some("4000"));
    let mut methods = app.world().resource::<RemoteMethods>().methods();
    methods.sort();
    assert_eq!(
        methods,
        [
            "world.get_components",
            "world.list_components",
            "world.mutate_components",
            "world.query"
        ]
    );
}

#[test]
fn the_login_screen_is_not_served() -> Checked {
    let mut app = app(Some("4000"));
    let request = json!({ "data": { "components": [Text::type_path()] } });
    let world = app.world_mut();
    assert!(query(In(Some(request.clone())), world).is_err());
    let mut owner = HostOwner::new(None)?;
    owner.request_login();
    world.insert_non_send(owner);
    assert!(query(In(Some(request)), world).is_err());
    Ok(())
}

#[test]
fn typed_text_and_unlisted_types_are_refused() -> Checked {
    let mut app = playing()?;
    let world = app.world_mut();
    let entity = world.spawn((Name::new("probe"), Text::new("shown"))).id();
    let typed = EditableText::type_path();
    for request in [
        json!({ "data": { "components": [typed] } }),
        json!({ "data": { "option": [typed] } }),
        json!({ "data": { "option": "all" } }),
        json!({ "data": { "has": [typed] } }),
        json!({ "data": {}, "filter": { "with": [typed] } }),
    ] {
        assert!(
            query(In(Some(request.clone())), world).is_err(),
            "{request}"
        );
    }
    let request = json!({ "entity": entity, "components": [typed] });
    assert!(get(In(Some(request)), world).is_err());
    let request = json!({
        "entity": entity, "component": Name::type_path(), "path": "", "value": "other",
    });
    assert!(mutate(In(Some(request)), world).is_err());
    Ok(())
}

#[test]
fn a_node_can_be_read_and_changed() -> Checked {
    let mut app = playing()?;
    let world = app.world_mut();
    let entity = world.spawn((Name::new("probe"), Node::default())).id();
    let request = json!({ "data": { "components": [Name::type_path(), Node::type_path()] } });
    let rows = query(In(Some(request)), world).map_err(|error| error.message)?;
    assert_eq!(rows[0]["components"][Name::type_path()], "probe");
    let change = |entity: Entity| {
        In(Some(json!({
            "entity": entity,
            "component": Node::type_path(),
            "path": ".width",
            "value": { "Px": 321.0 },
        })))
    };
    mutate(change(entity), world).map_err(|error| error.message)?;
    let width = world.get::<Node>(entity).map(|node| node.width);
    assert_eq!(width, Some(Val::Px(321.)));
    world.despawn(entity);
    assert!(mutate(change(entity), world).is_err());
    Ok(())
}
