//! Crystal 201189f8 data-global/npc/buddel_{helheim,okolnir,raider_camp,tyrsung}.lua
//! share the mainland service and replace the departure port with the return passage.
use super::{NpcServiceModel, ProjectV2TravelRoute, TravelRoute};
use std::{collections::BTreeMap, sync::LazyLock};

pub const DATA: &str = include_str!("../../../../../../content/services/travel/ferry-network.json");

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Network {
    service: String,
    mainland: String,
    diversion_one_in: u8,
    ports: BTreeMap<String, String>,
    return_route: ProjectV2TravelRoute,
}

static NETWORK: LazyLock<Result<Network, serde_json::Error>> =
    LazyLock::new(|| serde_json::from_str(DATA));

pub fn diversion_one_in(service: &str) -> Option<u8> {
    let network = NETWORK.as_ref().ok()?;
    (network.service == service).then_some(network.diversion_one_in)
}

pub fn dialogue_owner(npc: &str) -> &str {
    match NETWORK.as_ref() {
        Ok(network) if network.ports.contains_key(npc) => &network.mainland,
        _ => npc,
    }
}

pub(super) fn passages(model: &NpcServiceModel, npc: &str) -> Option<Vec<TravelRoute>> {
    let network = NETWORK.as_ref().ok()?;
    let departure = network.ports.get(npc)?;
    let reference = model
        .services()
        .keys()
        .find(|key| key.key == network.service)?;
    let mut routes =
        super::direct_routes(model, &network.mainland, std::slice::from_ref(reference));
    let return_leg = routes
        .iter_mut()
        .find(|route| route.route.key == *departure)?;
    return_leg.route = network.return_route.clone();
    return_leg.keyword = return_leg.route.key.clone();
    return_leg.postman = true;
    Some(routes)
}

#[test]
fn ferry_ports_exclude_departure_and_preserve_guards() -> Result<(), Box<dyn std::error::Error>> {
    let catalogue = crate::content::NpcDataCatalogue::load(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content"),
        std::ffi::OsStr::new("world"),
        crate::content::npc_catalogue_preproduction_limits(),
    )?;
    let model = catalogue.service_model_for_project()?;
    let network = NETWORK.as_ref()?;
    for (npc, departure) in &network.ports {
        let routes = passages(&model, npc).ok_or("missing port")?;
        assert_eq!(routes.len(), network.ports.len());
        assert!(
            routes.iter().all(|route| route.route.key != *departure
                && !route.route.required_quest_tracks.is_empty())
        );
        assert!(
            routes
                .iter()
                .any(|route| route.route == network.return_route)
        );
    }
    Ok(())
}
