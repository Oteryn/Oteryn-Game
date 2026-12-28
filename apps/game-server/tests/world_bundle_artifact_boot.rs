//! BUNDLE-BUILD-1: the committed World pin's real artifact, built by `pin-check`, passes the node's
//! boot checks (`map::boot::check`) with the pins a preproduction `[world_bundle]` carries.
//! Also compile the qualification town and load it with the production generation's Item index.

#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::process::Command;

use oteryn_game_server::foundation::{ChannelId, WorldId};
use oteryn_game_server::map::BundlePins;
use oteryn_game_server::map::boot::{BootPins, check};
use oteryn_game_server::map::overlay::TilePos;
use serde_json::Value;

fn world_compiler(root: &Path) -> Command {
    if let Some(binary) = std::env::var_os("OTERYN_WORLD_COMPILER_BIN") {
        let binary = PathBuf::from(binary);
        assert_eq!(
            binary,
            binary.canonicalize().expect("prebuilt compiler exists"),
            "prebuilt compiler path must be absolute and contain no symlinks"
        );
        assert_eq!(
            binary.file_name().and_then(|name| name.to_str()),
            Some("oteryn-world-bundle-compiler")
        );
        let directory = binary.parent().expect("prebuilt compiler directory");
        assert_eq!(
            directory.file_name().and_then(|name| name.to_str()),
            Some("world-compiler")
        );
        // Reuse the producer's source/workspace/variant/SHA256 verifier immediately
        // before pin-check. A supplied stale artifact must fail, never rebuild silently.
        let verified = Command::new("python3")
            .current_dir(root)
            .arg(root.join("tools/qualification/node_boot/prebuilt.py"))
            .args(["verify", "world-compiler"])
            .arg(directory.parent().expect("prebuilt bundle root"))
            .status()
            .expect("verify prebuilt World compiler");
        assert!(
            verified.success(),
            "prebuilt World compiler source and checksum"
        );
        Command::new(binary)
    } else {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let mut command = Command::new(cargo);
        command.args([
            "run",
            "--locked",
            "--release",
            "-p",
            "oteryn-world-bundle-compiler",
            "--",
        ]);
        command
    }
}

/// The activated generation whose Item index and profiles the node serves.
fn runtime_generation(
    root: &Path,
    world: WorldId,
) -> oteryn_game_server::content::ContentActivationController {
    use oteryn_game_server::content::{
        ContentActivationController, NativeEntryActivationIssuance, NodeBootQuiescence,
        activate_native_entry_room_with_gameplay, native_gameplay::NativeGameplayInput,
        qualify_selected_native_gameplay_room,
    };
    let input = NativeGameplayInput::from_manifest(&root.join("content/spells.manifest.json"))
        .expect("native gameplay manifest");
    let room = qualify_selected_native_gameplay_room(world, &input).expect("native room");
    let issuance = NativeEntryActivationIssuance {
        world_id: world,
        activation_sequence: 1,
        server_artifact_digest: room.compiled().server_digest(),
        client_artifact_digest: room.compiled().client_digest(),
        frame_binding_digest: room.frame_binding().digest(),
    };
    drop(room);
    let mut controller = ContentActivationController::new();
    activate_native_entry_room_with_gameplay(
        &mut controller,
        &NodeBootQuiescence::before_channel_runtime(),
        world,
        &issuance,
        &input,
    )
    .expect("activate the runtime generation");
    controller
}

/// Every World-change encounter boots on the real map with each of its layers, whichever one
/// a reset draws; a layer that contradicts the day's recipe is named instead of served.
fn every_encounter_layer_boots(root: &Path, data: &[u8], pins: &BootPins, world: WorldId) {
    use oteryn_game_server::map::{boot::native_item_definition, daily::DailyMap};
    use oteryn_gameplay_world_change::{daily, owner::encounters, recipes::Selected};
    let channel =
        ChannelId::decode(&[1, 0, 0, 0, 0, 2, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 2]).unwrap();
    let controller = runtime_generation(root, world);
    let native = controller
        .active()
        .and_then(|active| active.native_gameplay())
        .expect("runtime Item index");
    let boot = |epoch: u64, selection: u64, recipes: Selected| {
        let mut day = daily::roll_calendar(world.as_bytes(), epoch, 12, 27);
        day.recipes = recipes;
        day.encounters = selection;
        check(data.to_vec(), pins.clone())
            .expect("the pinned artifact")
            .compose_epoch_admitted_layers(epoch, &day.map_layers(), &day.exit_layers())
            .expect("the day's layers")
            .with_daily_map(DailyMap {
                recipes,
                unavailable_variants: Vec::new(),
                seed: [0; 32],
                fungus: false,
                lumberjack: false,
                thornfire_stage: day.thornfire_stage,
                grimvale_full_moon: false,
                items: Vec::new(),
                seasonal_items: Vec::new(),
                trader: None,
                variants: None,
                rotating_spawns: None,
                lake_state: None,
            })
            .boot(world, channel, |key| {
                native_item_definition(Some(native), key)
            })
            .expect("the day's map")
    };
    // One boot decodes the whole World: every day of the table runs on its own thread.
    let mut days = Vec::new();
    for encounter in encounters::definitions() {
        for open in [true, false] {
            let (epoch, selection, recipes) = (1..=64)
                .find_map(|epoch| {
                    let recipes = Selected::roll(world.as_bytes(), epoch).unwrap();
                    let drawn = daily::roll_calendar(world.as_bytes(), epoch, 12, 27).encounters;
                    let selection = encounters::follow_recipes(drawn, recipes);
                    (encounter.is_open(selection) == open).then_some((epoch, selection, recipes))
                })
                .expect("a day with this layer");
            days.push((epoch, selection, recipes, None));
            if open {
                // The draw of another day, sealed, on a map whose recipe opened the encounter.
                let sealed = (1..=64)
                    .map(|epoch| daily::roll_calendar(world.as_bytes(), epoch, 12, 27).encounters)
                    .find(|drawn| !encounter.is_open(*drawn))
                    .expect("a sealed draw");
                let broken = (encounter.key.as_str(), encounter.sealed_layer.as_str());
                days.push((epoch, sealed, recipes, Some(broken)));
            }
        }
    }
    std::thread::scope(|scope| {
        for (epoch, selection, recipes, broken) in days {
            let boot = &boot;
            std::thread::Builder::new()
                .stack_size(64 << 20)
                .spawn_scoped(scope, move || {
                    assert_eq!(boot(epoch, selection, recipes).broken_encounter(), broken);
                })
                .expect("start a day");
        }
    });
}

#[test]
fn the_pinned_artifact_passes_the_node_boot_checks() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = std::env::temp_dir().join(format!("wb-artifact-boot-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    let mut compiler = world_compiler(&root);
    let status = compiler
        .current_dir(&root)
        .args(["pin-check", "."])
        .arg(&out)
        .status()
        .expect("pin-check runs");
    assert!(status.success(), "pin-check");
    let pin: Value = serde_json::from_slice(
        &std::fs::read(root.join("content/world/pins/oteryn.json")).unwrap(),
    )
    .unwrap();
    let hex = pin["digest"].as_str().unwrap();
    let mut digest = [0u8; 32];
    for (i, byte) in digest.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap();
    }
    let data = std::fs::read(out.join(format!("oteryn-{hex}.otwb"))).unwrap();
    let text = |key: &str| pin[key].as_str().unwrap().to_owned();
    let start = &pin["entry_start"];
    let pins = BootPins {
        bundle: BundlePins {
            digest,
            project_format_version: text("project_format_version"),
            world_schema_version: text("world_schema_version"),
            content_revision: text("content_revision"),
            production: false,
        },
        map_revision: format!("sha256:{hex}"),
        start: TilePos {
            x: start["x"].as_u64().unwrap() as u16,
            y: start["y"].as_u64().unwrap() as u16,
            floor: -(start["floor"].as_i64().unwrap() as i8).abs(),
        },
    };
    // `check` compares `map_revision` with the bundle's own `sha256:<digest>` and the start tile.
    let checked =
        check(data.clone(), pins.clone()).expect("the pinned artifact passes the boot checks");
    let world = WorldId::decode(&[1, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1]).unwrap();
    let channel =
        ChannelId::decode(&[1, 0, 0, 0, 0, 2, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 2]).unwrap();
    // With no served Item definitions the boot result names the precondition that is missing.
    eprintln!(
        "boot without Item definitions: {:?}",
        checked.boot(world, channel, |_| None).map(|_| ())
    );
    let _ = std::fs::remove_dir_all(&out);
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn_scoped(scope, || {
                every_encounter_layer_boots(&root, &data, &pins, world)
            })
            .expect("start encounter boot thread");
    });
}

#[test]
fn compiled_town_bundle_loads_with_the_runtime_item_index() {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            use oteryn_game_server::map::boot::native_item_definition;

            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
            let dir = tempfile::TempDir::new().expect("town artifact directory");
            let out = dir.path().join("town.otwb");
            let mut regions = std::fs::read_to_string(
                root.join("tools/qualification/node_boot/town-regions.txt"),
            )
            .expect("town regions")
            .trim()
            .to_owned();
            if !regions.split(';').any(|region| region == "125,124") {
                regions.push_str(";125,124");
            }
            let output = world_compiler(&root)
                .current_dir(&root)
                .args([
                    "compile-town-qualification",
                    ".",
                    "content/world/pins/oteryn.identity.json",
                ])
                .arg(&out)
                .arg(regions.trim())
                .output()
                .expect("run town compiler");
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let report: Value = serde_json::from_slice(&output.stdout).expect("compiler report");
            let data = std::fs::read(&out).expect("compiled town");
            drop(dir);
            let key = "oteryn:world-object.tibia.i20661";
            let visited = oteryn_world_bundle::bundle::visit(&data, |_, _| Ok(()))
                .expect("read town manifest");
            assert!(
                visited
                    .manifest
                    .palette
                    .iter()
                    .any(|entry| entry.key == key)
            );
            let identity = visited.manifest.identity;
            let start = TilePos {
                x: 32369,
                y: 32238,
                floor: -7,
            };
            let checked = check(
                data,
                BootPins {
                    bundle: BundlePins {
                        digest: visited.digest,
                        project_format_version: identity.project_format_version,
                        world_schema_version: identity.world_schema_version,
                        content_revision: identity.content_revision,
                        production: false,
                    },
                    map_revision: format!(
                        "sha256:{}",
                        report["digest"].as_str().expect("town digest")
                    ),
                    start,
                },
            )
            .expect("town pins and geometry");

            let world = WorldId::decode(&[1, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1])
                .expect("world id");
            let channel =
                ChannelId::decode(&[1, 0, 0, 0, 0, 2, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 2])
                    .expect("channel id");
            let controller = runtime_generation(&root, world);
            let native = controller
                .active()
                .and_then(|active| active.native_gameplay())
                .expect("runtime Item index");
            let town = checked
                .boot(world, channel, |key| {
                    native_item_definition(Some(native), key)
                })
                .expect("compiler palette must load through the runtime");
            assert!(town.enterable(start));
        })
        .expect("start town boot thread")
        .join()
        .expect("town boot thread passes");
}
