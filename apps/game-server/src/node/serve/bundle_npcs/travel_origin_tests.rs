use super::tests::channel_runtime_with;
use super::*;

#[test]
fn captain_bluebear_offers_targuna_at_the_sail_pass_fare() -> Result<(), String> {
    use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};

    let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
    let catalogue = NpcDataCatalogue::load(
        content,
        std::ffi::OsStr::new("world"),
        npc_catalogue_preproduction_limits(),
    )
    .map_err(|error| error.to_string())?;
    let bound = LoadedNpcCatalogue::from_catalogue(&catalogue, &content.join("world"))
        .map_err(|error| error.to_string())?;
    let route = bound
        .talk
        .get("oteryn:npc.captain_bluebear")
        .and_then(|entry| {
            entry
                .travel_routes
                .iter()
                .find(|route| route.matches_keyword("targuna"))
        })
        .ok_or("Captain Bluebear's Targuna passage")?;
    assert!(!route.held, "Captain Bluebear must offer Targuna");
    assert_eq!(route.route.price, 5000);
    assert!(!route.postman);
    assert!(!route.route.premium);
    assert!(route.accepts_sail_pass());
    let return_route = bound
        .talk
        .get("oteryn:npc.captain_indigo")
        .and_then(|entry| {
            entry
                .travel_routes
                .iter()
                .find(|route| route.matches_keyword("passage"))
        })
        .ok_or("Captain Indigo's return passage")?;
    assert!(!return_route.held);
    assert!(return_route.accepts_sail_pass());
    assert!(return_route.matches_keyword("sail"));
    assert!(!return_route.route.premium);
    Ok(())
}

#[test]
fn captain_sinbeard_offers_five_passages_from_ankrahmun() -> Result<(), String> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| check_captain_sinbeard_passages().map_err(|error| error.to_string()))
        .map_err(|error| error.to_string())?
        .join()
        .unwrap_or_else(|failure| std::panic::resume_unwind(failure))
}

fn check_captain_sinbeard_passages() -> Result<(), Box<dyn std::error::Error>> {
    use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};

    let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
    let catalogue = NpcDataCatalogue::load(
        content,
        std::ffi::OsStr::new("world"),
        npc_catalogue_preproduction_limits(),
    )?;
    let bound = LoadedNpcCatalogue::from_catalogue(&catalogue, &content.join("world"))
        .map_err(|error| error.to_string())?;
    let entry = bound
        .talk
        .get("oteryn:npc.captain_sinbeard")
        .ok_or("Captain Sinbeard")?;
    // Crystal 201189f8, data-global/npc/captain_sinbeard.lua:65-100.
    for (keyword, fare) in [
        ("darashia", 100),
        ("edron", 160),
        ("liberty bay", 90),
        ("port hope", 80),
        ("venore", 150),
    ] {
        let route = entry
            .travel_routes
            .iter()
            .find(|route| route.matches_keyword(keyword))
            .ok_or_else(|| format!("Sinbeard has no {keyword} passage"))?;
        assert!(!route.held, "Sinbeard must offer {keyword}");
        assert!(
            route.boat && route.postman && route.route.premium,
            "{keyword}"
        );
        assert_eq!(route.route.price, fare, "{keyword}");
    }
    Ok(())
}

#[test]
fn kendra_offers_nostalgia_only_during_the_anniversary() -> Result<(), String> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| check_kendra_anniversary_passage().map_err(|error| error.to_string()))
        .map_err(|error| error.to_string())?
        .join()
        .unwrap_or_else(|failure| std::panic::resume_unwind(failure))
}

fn check_kendra_anniversary_passage() -> Result<(), Box<dyn std::error::Error>> {
    use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
    use oteryn_gameplay_durability::durability::world_event::TIBIA_ANNIVERSARY_WINDOW;

    let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
    let catalogue = NpcDataCatalogue::load(
        content,
        std::ffi::OsStr::new("world"),
        npc_catalogue_preproduction_limits(),
    )?;
    let bound = LoadedNpcCatalogue::from_catalogue(&catalogue, &content.join("world"))
        .map_err(|error| error.to_string())?;
    let entry = bound
        .talk
        .get("oteryn:npc.kendra_thais")
        .ok_or("Kendra in Thais")?;
    let route = entry
        .travel_routes
        .iter()
        .find(|route| route.matches_keyword("nostalgia"))
        .ok_or("Kendra's Nostalgia passage")?;
    assert!(
        !route.held,
        "Kendra must offer Nostalgia during the anniversary"
    );
    assert_eq!(route.world_changes, ["tibia_anniversary"]);
    assert!(!route.route.premium);
    assert_eq!(route.route.price, 180);
    for (day, available) in [(6, false), (7, true), (9, true), (10, false)] {
        assert_eq!(TIBIA_ANNIVERSARY_WINDOW.contains(1, day), available);
    }
    Ok(())
}

#[test]
fn captain_max_offers_yalahar_after_the_way_to_yalahar_starts() -> Result<(), String> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| check_captain_max_yalahar().map_err(|error| error.to_string()))
        .map_err(|error| error.to_string())?
        .join()
        .unwrap_or_else(|failure| std::panic::resume_unwind(failure))
}

fn check_captain_max_yalahar() -> Result<(), Box<dyn std::error::Error>> {
    use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
    use oteryn_world_bundle_compiler::{
        bundle::{BuildClass, Identity},
        compile::{Input, compile},
        project::TravelRoute,
        source,
    };

    const SERVICE: &str = "oteryn:service.travel.captain_max";
    // Crystal 201189f8, data-global/world/world-npc.xml:1078-1079 and
    // data-global/npc/captain_max.lua:66-78.
    let origin = (32298u16, 32895u16, 6u8);
    let arrival = (32804u16, 31270u16, 6u8);
    let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    let regions = [
        (origin.0 / 256, origin.1 / 256),
        (arrival.0 / 256, arrival.1 / 256),
    ];
    let mut project = source::project_regions(root, &regions)?;
    project.families.routes.push(TravelRoute {
        service: SERVICE.into(),
        route: "yalahar".into(),
        destination: arrival,
    });
    let (resolver, palette) = source::registry(root, &project)?;
    let bundle = compile(
        &Input {
            regions: &project.regions,
            palette: &palette,
            identity: Identity::default(),
            world: source::world_extent(root)?,
            build_class: BuildClass::NonProduction,
            draft_areas: Vec::new(),
            families: &project.families,
        },
        &resolver,
    )?;
    assert!(
        !bundle
            .npcs
            .routes_held
            .iter()
            .any(|hold| { hold.service == SERVICE && hold.route == "yalahar" }),
        "Captain Max's Yalahar landing must be enterable"
    );

    let content = root.join("content");
    let catalogue = NpcDataCatalogue::load(
        &content,
        std::ffi::OsStr::new("world"),
        npc_catalogue_preproduction_limits(),
    )?;
    let boot = prepare(
        Some(read(&bundle.bytes).map_err(|error| error.to_string())?),
        Some((&catalogue, &content.join("world"))),
        true,
    )
    .map_err(|error| error.to_string())?;
    let mut runtime = channel_runtime_with(bundle.npcs.written);
    place(&mut runtime, boot.as_ref(), None).map_err(|error| error.to_string())?;
    assert!(
        runtime.visible_entities().npcs.iter().any(|npc| {
            runtime.npc_key(npc.actor) == Some("oteryn:npc.captain_max")
                && (npc.position.x, npc.position.y, npc.position.floor)
                    == (
                        i32::from(origin.0),
                        i32::from(origin.1),
                        i16::from(origin.2),
                    )
        }),
        "Captain Max must be available at Liberty Bay"
    );

    let book = talk_book(boot.as_ref()).ok_or("bound NPC conversation book")?;
    let entry = book.get("oteryn:npc.captain_max").ok_or("Captain Max")?;
    assert!(entry.matches_greeting("hi"));
    let passage = entry
        .travel_routes
        .iter()
        .find(|route| route.matches_keyword("yalahar"))
        .ok_or("Captain Max's Yalahar passage")?;
    assert!(
        !passage.held,
        "Captain Max's Yalahar passage must be available"
    );
    assert_eq!(passage.service, SERVICE);
    assert_eq!(passage.route.key, "yalahar");
    assert_eq!(passage.route.price, 400);
    assert!(!passage.route.premium);
    // TibiaWiki Captain Max (2026-04-25) documents a 400 gp fare without a Postman discount.
    assert!(!passage.postman);
    assert_eq!(
        passage.quest_gate.as_deref(),
        Some("oteryn:quest-progress/quest/u8_4/in_service_of_yalahar/the_way_to_yalahar")
    );
    assert_eq!(
        (
            passage.route.destination.x,
            passage.route.destination.y,
            passage.route.destination.floor
        ),
        (
            i32::from(arrival.0),
            i32::from(arrival.1),
            i16::from(arrival.2)
        )
    );
    Ok(())
}

#[test]
fn reference_travel_origins_boot_with_their_source_routes() -> Result<(), String> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| check_reference_travel_origins().map_err(|error| error.to_string()))
        .map_err(|error| error.to_string())?
        .join()
        .unwrap_or_else(|failure| std::panic::resume_unwind(failure))
}

fn check_reference_travel_origins() -> Result<(), Box<dyn std::error::Error>> {
    use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
    use oteryn_world_bundle_compiler::{
        bundle::{BuildClass, Identity},
        compile::{Input, compile},
        project::TravelRoute,
        source,
    };

    // Crystal 201189f8, Global world-npc.xml. Brodrosch and Harava stand one
    // cell from their donor anchors to keep the authored landings clear.
    let origins = [
        (
            "anderson",
            (32127u16, 31660u16, 7u8),
            &["folda", "tibia", "vega"][..],
        ),
        ("brodrosch", (32659, 31958, 15), &["gnomprona"]),
        (
            "captain_bluebear",
            (32310, 32209, 6),
            &[
                "ab_dendriel",
                "edron",
                "krailos",
                "liberty_bay",
                "oramond",
                "port_hope",
                "roshamuul",
                "svargrond",
                "targuna",
                "venore",
            ],
        ),
        (
            "captain_breezelda",
            (32341, 31109, 6),
            &["carlin", "thais", "venore"],
        ),
        ("captain_chelop", (33494, 32568, 7), &["thais", "town"]),
        (
            "captain_cookie",
            (32804, 31277, 6),
            &["liberty_bay", "passage"],
        ),
        ("captain_corsarah", (34010, 32475, 6), &["venore"]),
        (
            "captain_fearless",
            (32957, 32021, 6),
            &[
                "ab_dendriel",
                "ankrahmun",
                "carlin",
                "edron",
                "gray_island",
                "issavi",
                "krailos",
                "liberty_bay",
                "port_hope",
                "svargrond",
                "thais",
            ],
        ),
        (
            "captain_greyhound",
            (32387, 31822, 6),
            &["ab_dendriel", "edron", "svargrond", "thais", "venore"],
        ),
        ("captain_gulliver", (33479, 31986, 7), &["issavi", "thais"]),
        (
            "captain_harava",
            (33902, 31463, 6),
            &["darashia", "krailos", "oramond", "venore"],
        ),
        ("captain_indigo", (31973, 31892, 6), &["thais"]),
        ("captain_max_calassa", (31915, 32710, 6), &["liberty_bay"]),
        (
            "captain_pelagia",
            (33491, 31710, 6),
            &["darashia", "edron", "issavi", "oramond", "thais", "venore"],
        ),
        (
            "captain_seagull",
            (32735, 31670, 6),
            &["carlin", "edron", "gray_island", "thais", "venore"],
        ),
        (
            "captain_sinbeard",
            (33091, 32883, 6),
            &["darashia", "edron", "liberty_bay", "port_hope", "venore"],
        ),
        ("kendra_thais", (32261, 32262, 7), &["nostalgia"]),
    ];
    let arrivals = [
        (32659, 31957, 15),
        (33494, 31059, 7),
        (33902, 31462, 6),
        (31974, 31893, 6),
        (32312, 32208, 6),
    ];
    let regions: BTreeSet<_> = origins
        .iter()
        .map(|(_, (x, y, _), _)| (x / 256, y / 256))
        .chain(arrivals.map(|(x, y, _)| (x / 256, y / 256)))
        .collect();
    let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    let mut project = source::project_regions(root, &regions.into_iter().collect::<Vec<_>>())?;
    for (service, route, destination) in [
        ("captain_bluebear", "targuna", (31974, 31893, 6)),
        ("captain_indigo", "thais", (32312, 32208, 6)),
    ] {
        let service = format!("oteryn:service.travel.{service}");
        if let Some(entry) = project
            .families
            .routes
            .iter_mut()
            .find(|entry| entry.service == service && entry.route == route)
        {
            entry.destination = destination;
        } else {
            project.families.routes.push(TravelRoute {
                service,
                route: route.into(),
                destination,
            });
        }
    }
    let (resolver, palette) = source::registry(root, &project)?;
    let bundle = compile(
        &Input {
            regions: &project.regions,
            palette: &palette,
            identity: Identity::default(),
            world: source::world_extent(root)?,
            build_class: BuildClass::NonProduction,
            draft_areas: Vec::new(),
            families: &project.families,
        },
        &resolver,
    )?;
    let content = root.join("content");
    let catalogue = NpcDataCatalogue::load(
        &content,
        std::ffi::OsStr::new("world"),
        npc_catalogue_preproduction_limits(),
    )?;
    let world = content.join("world");
    let boot = prepare(
        Some(read(&bundle.bytes).map_err(|error| error.to_string())?),
        Some((&catalogue, &world)),
        true,
    )
    .map_err(|error| error.to_string())?;
    let mut runtime = channel_runtime_with(bundle.npcs.written);
    place(&mut runtime, boot.as_ref(), None).map_err(|error| error.to_string())?;
    let actors = runtime.visible_entities();
    let absent: Vec<_> = origins
        .iter()
        .filter(|(stem, (x, y, z), _)| {
            let key = format!("oteryn:npc.{stem}");
            !actors.npcs.iter().any(|actor| {
                runtime.npc_key(actor.actor) == Some(key.as_str())
                    && (actor.position.x, actor.position.y, actor.position.floor)
                        == (i32::from(*x), i32::from(*y), i16::from(*z))
            })
        })
        .map(|(stem, _, _)| *stem)
        .collect();
    assert!(
        absent.is_empty(),
        "travel NPCs missing at their authored cells: {absent:?}; compiler holds: {:?}",
        bundle
            .npcs
            .held
            .iter()
            .filter(|hold| absent.contains(&hold.npc.trim_start_matches("oteryn:npc.")))
            .collect::<Vec<_>>()
    );
    for arrival in arrivals {
        assert!(
            !bundle
                .npcs
                .routes_held
                .iter()
                .any(|hold| hold.destination == arrival),
            "travel landing {arrival:?} must remain usable"
        );
    }
    let book = talk_book(boot.as_ref()).ok_or("bound NPC conversation book")?;
    for (stem, _, routes) in origins {
        let key = format!("oteryn:npc.{stem}");
        let service = format!("oteryn:service.travel.{stem}");
        let entry = book
            .get(&key)
            .ok_or_else(|| format!("missing {key} in talk book"))?;
        for route in routes {
            assert!(
                entry.travel_routes.iter().any(|entry| {
                    entry.service == service && entry.route.key == *route && !entry.held
                }),
                "missing available travel route {service}/{route}"
            );
        }
    }
    Ok(())
}
