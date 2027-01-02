use super::*;
use serde_json::json;

type Checked = Result<(), Box<dyn std::error::Error>>;

fn app() -> App {
    let mut app = App::new();
    install(&mut app, &mut RemoteMethods::new());
    app
}

/// The app of an offline game screen, without a login.
fn playing() -> Result<App, Box<dyn std::error::Error>> {
    let mut app = app();
    let mut owner = HostOwner::new(None)?;
    let (link, _commands, _events) = crate::play::play_channel();
    owner.preview_hud(link)?;
    app.insert_non_send(owner);
    Ok(app)
}

#[test]
fn the_login_screen_is_not_served() -> Checked {
    let mut app = app();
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
fn unlisted_types_are_refused() -> Checked {
    let mut app = playing()?;
    let world = app.world_mut();
    let entity = world.spawn((Name::new("probe"), Text::new("shown"))).id();
    let other = TextSpan::type_path();
    for request in [
        json!({ "data": { "components": [other] } }),
        json!({ "data": { "option": [other] } }),
        json!({ "data": { "option": "all" } }),
        json!({ "data": { "has": [other] } }),
        json!({ "data": {}, "filter": { "with": [other] } }),
    ] {
        assert!(
            query(In(Some(request.clone())), world).is_err(),
            "{request}"
        );
    }
    let request = json!({ "entity": entity, "components": [other] });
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
