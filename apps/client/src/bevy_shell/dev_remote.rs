//! Developer builds only (`dev-remote`): reads and changes the interface of the running client
//! through the Bevy Remote Protocol. Nothing listens unless [`PORT_ENV`] is set, and then only
//! on 127.0.0.1. See `HUD_PREVIEW.md` and `build_support/live_nodes.py`.
//!
//! The protocol's own method list is replaced by four methods over a fixed list of interface
//! components. They answer only while the game screen is up, because the login form keeps its
//! values in text widgets. No client type implements `Reflect`, and `EditableText` is not listed,
//! so typed text, session material and resources stay out of reach.
use super::owner::{HostOwner, Phase};
use bevy::{
    ecs::entity::Entity,
    log::warn,
    prelude::*,
    reflect::{GetTypeRegistration, TypePath},
    remote::{
        BrpError, BrpResult, RemoteMethodSystemId, RemoteMethods, RemotePlugin, builtin_methods,
        error_codes,
        http::{DEFAULT_ADDR, RemoteHttpPlugin},
    },
    render::RenderApp,
    ui::ComputedNode,
};
use serde::de::DeserializeOwned;
use serde_json::Value;

const PORT_ENV: &str = "OTERYN_DEV_REMOTE_PORT";

/// Paths a request may name; the flag says whether it may also change the component.
#[derive(Resource, Default)]
struct Allowed(Vec<(&'static str, bool)>);

impl Allowed {
    fn has(&self, path: &str, change: bool) -> bool {
        self.0
            .iter()
            .any(|(known, writable)| *known == path && (*writable || !change))
    }
}

fn allow<T: Component + GetTypeRegistration + TypePath>(app: &mut App, writable: bool) {
    app.register_type::<T>()
        .world_mut()
        .get_resource_or_init::<Allowed>()
        .0
        .push((T::type_path(), writable));
}

fn port(value: Option<String>) -> Option<u16> {
    let value = value?;
    let port = value.trim().parse().ok().filter(|port| *port != 0);
    if port.is_none() {
        warn!("{PORT_ENV} is not a port number; the developer remote stays off");
    }
    port
}

pub(super) fn install(app: &mut App, lookup: impl Fn(&str) -> Option<String>) {
    let Some(port) = port(lookup(PORT_ENV)) else {
        return;
    };
    allow::<BackgroundColor>(app, true);
    allow::<BorderColor>(app, true);
    allow::<ChildOf>(app, false);
    allow::<ComputedNode>(app, false);
    allow::<Name>(app, false);
    allow::<Node>(app, true);
    allow::<Text>(app, true);
    allow::<TextColor>(app, true);
    allow::<TextFont>(app, true);
    allow::<Visibility>(app, true);

    // Both plugins also serve the render world on a second port when they find it.
    let render = app.remove_sub_app(RenderApp);
    app.add_plugins((
        RemotePlugin::default(),
        RemoteHttpPlugin::default()
            .with_address(DEFAULT_ADDR)
            .with_port(port),
    ));
    if let Some(render) = render {
        app.insert_sub_app(RenderApp, render);
    }

    let world = app.world_mut();
    let mut methods = RemoteMethods::new();
    for (name, id) in [
        (
            builtin_methods::BRP_GET_COMPONENTS_METHOD,
            world.register_system(get),
        ),
        (
            builtin_methods::BRP_LIST_COMPONENTS_METHOD,
            world.register_system(list),
        ),
        (
            builtin_methods::BRP_MUTATE_COMPONENTS_METHOD,
            world.register_system(mutate),
        ),
        (
            builtin_methods::BRP_QUERY_METHOD,
            world.register_system(query),
        ),
    ] {
        methods.insert(name, RemoteMethodSystemId::Instant(id));
    }
    world.insert_resource(methods);
    warn!("Developer remote is on at {DEFAULT_ADDR}:{port}");
}

fn refuse(code: i16, message: impl Into<String>) -> BrpError {
    BrpError {
        code,
        message: message.into(),
        data: None,
    }
}

/// Refuses everything outside the game screen, then reads the parameters.
fn open<T: DeserializeOwned>(world: &World, params: Option<Value>) -> Result<(T, Value), BrpError> {
    let playing = world
        .get_non_send::<HostOwner>()
        .is_some_and(|owner| owner.phase == Phase::Playing && !owner.login.visible);
    if !playing {
        return Err(refuse(
            error_codes::INVALID_REQUEST,
            "The developer remote answers only while the game screen is up",
        ));
    }
    let params = params.unwrap_or_default();
    let parsed = serde_json::from_value(params.clone())
        .map_err(|error| refuse(error_codes::INVALID_PARAMS, error.to_string()))?;
    Ok((parsed, params))
}

fn check<'a>(
    world: &World,
    paths: impl IntoIterator<Item = &'a String>,
    change: bool,
) -> Result<(), BrpError> {
    let allowed = world.get_resource::<Allowed>();
    for path in paths {
        if !allowed.is_some_and(|allowed| allowed.has(path, change)) {
            return Err(refuse(
                error_codes::COMPONENT_ERROR,
                format!("Not available: {path}"),
            ));
        }
    }
    Ok(())
}

fn exists(world: &World, entity: Entity) -> Result<(), BrpError> {
    world
        .get_entity(entity)
        .map(|_| ())
        .map_err(|_| BrpError::entity_not_found(entity))
}

fn get(In(params): In<Option<Value>>, world: &mut World) -> BrpResult {
    let (request, params) = open::<builtin_methods::BrpGetComponentsParams>(world, params)?;
    check(world, &request.components, false)?;
    builtin_methods::process_remote_get_components_request(In(Some(params)), world)
}

/// Lists the available types, with the ones that accept changes marked.
fn list(In(_): In<Option<Value>>, world: &mut World) -> BrpResult {
    open::<Value>(world, None)?;
    let allowed = world.get_resource::<Allowed>();
    let types: serde_json::Map<String, Value> = allowed
        .into_iter()
        .flat_map(|allowed| &allowed.0)
        .map(|(path, writable)| ((*path).to_owned(), Value::Bool(*writable)))
        .collect();
    Ok(Value::Object(types))
}

fn mutate(In(params): In<Option<Value>>, world: &mut World) -> BrpResult {
    let (request, params) = open::<builtin_methods::BrpMutateComponentsParams>(world, params)?;
    check(world, [&request.component], true)?;
    // The built-in method panics on an entity that is gone.
    exists(world, request.entity)?;
    builtin_methods::process_remote_mutate_components_request(In(Some(params)), world)
}

fn query(In(params): In<Option<Value>>, world: &mut World) -> BrpResult {
    use builtin_methods::{BrpQueryParams, ComponentSelector};
    let (request, params) = open::<BrpQueryParams>(world, params)?;
    let ComponentSelector::Paths(optional) = &request.data.option else {
        return Err(refuse(
            error_codes::INVALID_PARAMS,
            "Name the components to read",
        ));
    };
    let named = (request.data.components.iter())
        .chain(optional)
        .chain(&request.data.has)
        .chain(&request.filter.with)
        .chain(&request.filter.without);
    check(world, named, false)?;
    builtin_methods::process_remote_query_request(In(Some(params)), world)
}

#[cfg(test)]
mod tests;
