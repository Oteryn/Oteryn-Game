//! Paid travel corrections and qualified additions to admitted captain services.
//! `travel_routes.json` projects source-correction-check and admission-evidence in
//! docs/reference/content-prep/travel-content-1, plus native S10S/S10T captain additions.
//! Crystal 201189f8 NPC scripts supply the Cormaya return, Nostalgia return,
//! Meluna ferry, Vengoth return, Ingol ferries and Oskayaat passage.
//! Unmapped custom/quest guards stay held.
use super::NpcServiceModel;
use crate::content::{
    ProjectV2DefinitionRef, ProjectV2TravelQuestRequirement, ProjectV2TravelRoute,
};
use serde::Deserialize;
use std::sync::OnceLock;

#[path = "ferry_network.rs"]
pub mod ferry_network;
#[path = "travel_return.rs"]
mod return_policy;
pub use return_policy::TravelReturnRequirement;

/// The donor storage advanced by each settled Postman tour passage.
pub use super::service_bindings::POSTMAN_TOUR_TRACK;

pub use super::service_bindings::TARGUNA_CASH_FARE;

/// A paid ticket's purchase time is a Quest-owned Unix-second track.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TravelTicketRequirement {
    pub track: String,
    pub valid_for_seconds: u32,
}

/// An exact donor transition whose Quest settlement is pending.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartialTravelQuestCallback {
    pub track: String,
    pub stage: i64,
    pub next_stage: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TravelRoute {
    pub service: String,
    pub route: ProjectV2TravelRoute,
    pub keyword: String,
    /// Use Crystal's MsgContains for the route key and confirmation.
    pub crystal_callback: bool,
    pub postman: bool,
    pub carpet: bool,
    pub boat: bool,
    pub held: bool,
    pub yalahar_gate: bool,
    pub yalahar_town_gate: Option<String>,
    pub quest_gate: Option<String>,
    /// Refuse travel unless this track is absent or exactly zero (for example an unpaid fine).
    pub quest_clear_gate: Option<String>,
    pub ticket: Option<TravelTicketRequirement>,
    pub return_origin: Option<TravelReturnRequirement>,
    pub world_changes: Vec<String>,
    pub partial_quest_callback: Option<PartialTravelQuestCallback>,
}

impl TravelRoute {
    /// Each crossing can be paid for with a single Sail Pass instead of cash.
    pub fn accepts_sail_pass(&self) -> bool {
        TRAVEL_PASSES.as_ref().is_ok_and(|data| {
            data.sail
                .iter()
                .any(|(service, route)| *service == self.service && *route == self.route.key)
        }) && self.route.price == TARGUNA_CASH_FARE
            && !self.postman
    }

    /// Format the authored destination keyword for dialogue, including multiword place names.
    /// A route asked for by a word that names no place ("town") has its place in the content.
    pub fn display_name(&self) -> String {
        let place = TRAVEL_PASSES.as_ref().ok().and_then(|data| {
            data.places
                .iter()
                .find(|(service, route, _)| *service == self.service && *route == self.route.key)
                .map(|(_, _, place)| place.clone())
        });
        if let Some(place) = place {
            return place;
        }
        self.keyword
            .split([' ', '_'])
            .filter(|word| !word.is_empty())
            .map(|word| {
                let mut letters = word.chars();
                let mut name = String::new();
                if let Some(first) = letters.next() {
                    name.extend(first.to_uppercase());
                }
                name.push_str(letters.as_str());
                name
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
}

#[derive(Deserialize)]
struct Correction {
    key: String,
    keyword: String,
    #[serde(default)]
    aliases: Vec<String>,
    price: u64,
    premium: bool,
    x: i32,
    y: i32,
    floor: i16,
    premium_override: Option<bool>,
    #[serde(default)]
    use_authored_fare_and_premium: bool,
    #[serde(default)]
    crystal_callback: bool,
    postman: bool,
    carpet: bool,
    #[serde(default)]
    teleport: bool,
    held: bool,
    #[serde(default)]
    yalahar_gate: bool,
    #[serde(default)]
    yalahar_town_gate: Option<String>,
    #[serde(default)]
    native_addition: bool,
    #[serde(default)]
    quest_tracks: Vec<ProjectV2TravelQuestRequirement>,
    #[serde(default)]
    quest_gate: Option<String>,
    #[serde(default)]
    quest_clear_gate: Option<String>,
    #[serde(default)]
    ticket: Option<TravelTicketRequirement>,
    #[serde(default)]
    return_origin: Option<TravelReturnRequirement>,
    #[serde(default)]
    world_change: Option<String>,
    #[serde(default)]
    world_changes: Vec<String>,
    #[serde(default)]
    partial_quest_callback: Option<PartialTravelQuestCallback>,
}

/// Source-qualified helpers that supersede older held route corrections.
pub const CRYSTAL_HELPERS: &str =
    include_str!("../../../../../../content/services/travel/crystal-helpers.json");

pub const NIMMERSATT_PASSAGE: &str =
    include_str!("../../../../../../content/services/travel/nimmersatt-lair.json");

/// Bind route corrections to the same revision as their production conversation book.
pub fn revision_material() -> &'static str {
    include_str!("travel_routes.json")
}

fn corrections() -> &'static [Correction] {
    static CORRECTIONS: OnceLock<Vec<Correction>> = OnceLock::new();
    CORRECTIONS.get_or_init(|| {
        let Ok(mut historical) = serde_json::from_str::<Vec<Correction>>(revision_material())
        else {
            return Vec::new();
        };
        let Ok(helpers) = serde_json::from_str::<Vec<Correction>>(CRYSTAL_HELPERS) else {
            return historical;
        };
        historical.retain(|row| !helpers.iter().any(|helper| helper.key == row.key));
        historical.extend(helpers);
        if let Ok(routes) = serde_json::from_str::<Vec<Correction>>(NIMMERSATT_PASSAGE) {
            historical.extend(routes);
        }
        return_policy::share_ports(&mut historical);
        historical
    })
}

impl TravelRoute {
    pub fn is_transfer_platform(&self) -> bool {
        self.service == super::service_bindings::TRANSFER_SERVICE
            && self.route.key == super::service_bindings::TRANSFER_ROUTE
    }

    /// The before and after Postman stages for the exact route settled by paid travel.
    pub fn postman_tour_passage(&self) -> Option<(i64, i64)> {
        TRAVEL_PASSES
            .as_ref()
            .ok()?
            .tour
            .iter()
            .find_map(|(service, route, before, after)| {
                (*service == self.service && *route == self.route.key).then_some((*before, *after))
            })
    }

    /// Existing routes retain both their spoken destination and their route key.
    pub fn matches_keyword(&self, text: &str) -> bool {
        let matches = |word: &str| {
            if self.service == super::service_bindings::SUBSTRING_SERVICE {
                text.contains(word)
            } else {
                text == word
            }
        };
        matches(&self.keyword)
            || matches(&self.route.key.replace('_', " "))
            || corrections().iter().any(|row| {
                !row.aliases.is_empty()
                    && row.key.split_once('/')
                        == Some((self.service.as_str(), self.route.key.as_str()))
                    && row.aliases.iter().any(|alias| matches(alias))
            })
    }
}

/// The complete service and route key persisted by the paid travel owner.
pub fn is_carpet_route(key: &str) -> bool {
    corrections()
        .iter()
        .any(|route| route.key == key && route.carpet && !route.held)
}

pub fn resolve(
    model: &NpcServiceModel,
    npc_key: &str,
    services: &[ProjectV2DefinitionRef],
) -> Vec<TravelRoute> {
    ferry_network::passages(model, npc_key)
        .unwrap_or_else(|| direct_routes(model, npc_key, services))
}

fn direct_routes(
    model: &NpcServiceModel,
    npc_key: &str,
    services: &[ProjectV2DefinitionRef],
) -> Vec<TravelRoute> {
    let corrections = corrections();
    let native_service = format!(
        "oteryn:service.travel.{}",
        npc_key.trim_start_matches("oteryn:npc.")
    );
    let corrected = corrections
        .iter()
        .filter(|correction| {
            services
                .iter()
                .any(|service| correction.key.starts_with(&format!("{}/", service.key)))
                || (correction.native_addition
                    && correction.key.starts_with(&format!("{native_service}/")))
        })
        .filter_map(|correction| {
            let (service, key) = correction.key.rsplit_once('/')?;
            let template = services
                .iter()
                .find(|reference| reference.key == service)
                .and_then(|reference| model.services().get(reference))
                .and_then(|entry| {
                    entry
                        .routes
                        .iter()
                        .find(|route| route.key == key)
                        .or_else(|| entry.routes.first().filter(|_| correction.native_addition))
                });
            if template.is_none() && !correction.native_addition {
                return None;
            }
            let (x, y, floor) = (correction.x, correction.y, correction.floor);
            let (price, premium) = template
                .filter(|_| correction.use_authored_fare_and_premium)
                .map_or((correction.price, correction.premium), |route| {
                    (route.price, route.premium)
                });
            let premium = correction.premium_override.unwrap_or(premium);
            let mut route = template.cloned().unwrap_or(ProjectV2TravelRoute {
                key: key.to_owned(),
                destination: crate::content::ProjectV2TravelDestination {
                    coordinate_frame: "global-target-2026-09-27".to_owned(),
                    x,
                    y,
                    floor,
                },
                price,
                premium,
                min_level: None,
                required_quest_tracks: Vec::new(),
            });
            route.key = key.to_owned();
            route.price = price;
            route.premium = premium;
            route.min_level = None;
            route.destination.x = x;
            route.destination.y = y;
            route.destination.floor = floor;
            route
                .required_quest_tracks
                .extend(correction.quest_tracks.iter().cloned());
            Some(TravelRoute {
                service: service.to_owned(),
                route,
                keyword: correction.keyword.clone(),
                crystal_callback: correction.crystal_callback,
                postman: correction.postman,
                carpet: correction.carpet,
                boat: !correction.carpet && !correction.teleport,
                held: correction.held,
                yalahar_gate: correction.yalahar_gate,
                yalahar_town_gate: correction.yalahar_town_gate.clone(),
                quest_gate: correction.quest_gate.clone(),
                quest_clear_gate: correction.quest_clear_gate.clone(),
                ticket: correction.ticket.clone(),
                return_origin: correction.return_origin.clone(),
                world_changes: correction
                    .world_change
                    .iter()
                    .chain(&correction.world_changes)
                    .cloned()
                    .collect(),
                partial_quest_callback: correction.partial_quest_callback.clone(),
            })
        });
    let authored = services
        .iter()
        .filter_map(|reference| {
            model
                .services()
                .get(reference)
                .map(|entry| (reference, entry))
        })
        .flat_map(|(reference, entry)| {
            entry.routes.iter().filter_map(move |route| {
                if route.required_quest_tracks.is_empty() {
                    return None;
                }
                let key = format!("{}/{}", reference.key, route.key);
                if corrections.iter().any(|correction| correction.key == key) {
                    return None;
                }
                Some(TravelRoute {
                    service: reference.key.clone(),
                    route: route.clone(),
                    keyword: route.key.replace('_', " "),
                    crystal_callback: false,
                    postman: false,
                    carpet: false,
                    boat: true,
                    held: false,
                    yalahar_gate: false,
                    yalahar_town_gate: None,
                    quest_gate: None,
                    quest_clear_gate: None,
                    ticket: None,
                    return_origin: None,
                    world_changes: Vec::new(),
                    partial_quest_callback: None,
                })
            })
        });
    corrected.chain(authored).collect()
}

#[cfg(test)]
mod tests;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TravelPasses {
    /// The service, the route and the place it goes to.
    places: Vec<(String, String, String)>,
    sail: Vec<(String, String)>,
    tour: Vec<(String, String, i64, i64)>,
}

static TRAVEL_PASSES: std::sync::LazyLock<Result<TravelPasses, serde_json::Error>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/npcs/travel-passes.json"
        ))
    });

#[test]
fn travel_passes_loads() -> Result<(), &'static serde_json::Error> {
    let data = TRAVEL_PASSES.as_ref()?;
    assert!(!data.sail.is_empty());
    // Every named place belongs to a route that exists.
    for (service, route, _) in &data.places {
        let key = format!("{service}/{route}");
        assert!(corrections().iter().any(|row| row.key == key), "{key}");
    }
    assert!(data.tour.iter().all(|(_, _, before, after)| before < after));
    Ok(())
}
