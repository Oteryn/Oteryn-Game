//! PostgreSQL coverage of the Horse Station Channel boot projection.
use crate::bestiary_postgres_harness::{Harness, TestResult, configured_admin, debug, id, runtime};
use crate::foundation::{ChannelId, ChannelRuntimeV1, NodeId, WorldId};
use crate::map::overlay::TilePos;
use crate::node::serve::daily_world_changes::horse_station;
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_world_bundle_compiler::{compile, compile::KeyResolver, source};
use std::collections::BTreeMap;

#[test]
fn horse_station_postgres_boot_uses_current_world_state_for_both_paddocks() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let run = || -> TestResult {
                runtime()?.block_on(async {
                    let h = Harness::create(admin, "horse_station_boot", false).await?;
                    let result = exercise(&h).await;
                    h.cleanup().await?;
                    result
                })
            };
            run().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Horse Station PostgreSQL thread failed")?
        .map_err(Into::into)
}

async fn exercise(h: &Harness) -> TestResult {
    let world = WorldId::decode(&id(71))?;
    let node = NodeId::decode(&id(74))?;
    let epoch = 41_u64;
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,$2::text::numeric,$3,'horse-station',$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,'2026-11-28T09:00:00Z','2026-11')")
        .bind(world.as_bytes().as_slice()).bind(epoch.to_string()).bind([7_u8;32].as_slice()).execute(&h.pool).await?;
    sqlx::query(
        "INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,$2::text::numeric)",
    )
    .bind(world.as_bytes().as_slice())
    .bind(epoch.to_string())
    .execute(&h.pool)
    .await?;
    // The real reset owner records the event epoch before the calendar.
    sqlx::query("INSERT INTO game_world_event_epochs(world_id,reset_epoch,active,announcement) VALUES(encode($1,'hex')::uuid,$2::text::numeric,false,'')")
        .bind(world.as_bytes().as_slice())
        .bind(epoch.to_string())
        .execute(&h.pool)
        .await?;
    h.root.world_change_calendar(world, epoch).await?;
    let (controller, pin) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
    let gameplay = controller
        .active()
        .and_then(|active| active.native_gameplay())
        .ok_or("native gameplay")?;
    let paddocks = paddocks(world)?;
    let mut first = None;
    for (channel_seed, boot_epoch, escaped) in [
        (72, epoch, false),
        (73, epoch, false),
        (72, epoch, false),
        (72, epoch - 1, false),
        (73, 0, false),
        (72, epoch, true),
    ] {
        if escaped {
            // Arrange the existing World-state projection input. The test drives the real
            // boot reader and spawn owner, independently of the escape producer.
            sqlx::query("INSERT INTO game_world_change_states(world_id,reset_epoch,change_key,active) VALUES(encode($1,'hex')::uuid,$2::text::numeric,'horse_station',true)")
                .bind(world.as_bytes().as_slice()).bind(epoch.to_string()).execute(&h.pool).await?;
        }
        let channel = ChannelId::decode(&id(channel_seed))?;
        let map = paddocks(channel)?;
        let start = map.start();
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            map.frame_binding_digest(world),
            map.map_revision_digest(),
            (
                i32::from(start.x),
                i32::from(start.y),
                -i16::from(start.floor),
            ),
        );
        let mut owner = ChannelRuntimeV1::from_committed_assignment(
            world,
            channel,
            node,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            32,
            channel_pin,
        )
        .map_err(debug)?;
        gameplay
            .install_companion_policies(&mut owner)
            .map_err(debug)?;
        let projected = horse_station::project_boot(&h.root, &mut owner, &map, boot_epoch)
            .await
            .map_err(debug)?;
        if boot_epoch != epoch || escaped {
            assert_eq!(projected, 0);
            assert!(owner.visible_entities().creatures.is_empty());
            continue;
        }
        assert!(
            owner.spawn_point_creatures().is_empty(),
            "the boot cohort has no respawn homes"
        );
        let mut placements = BTreeMap::new();
        let mut counts: BTreeMap<_, usize> = BTreeMap::new();
        for creature in owner.visible_entities().creatures {
            let snapshot = owner.companion_snapshot(creature.actor).map_err(debug)?;
            let at = creature.position;
            let x = u16::try_from(at.x)?;
            let y = u16::try_from(at.y)?;
            let station = horse_station::STABLES
                .iter()
                .position(|stable| stable.contains(x, y))
                .ok_or("horse outside its paddock")?;
            assert_eq!(at.floor, 7);
            let key = snapshot.state.policy.definition_key.as_str().to_owned();
            assert!(placements.insert((x, y), key.clone()).is_none());
            *counts.entry((station, key)).or_insert(0) += 1;
        }
        let expected: BTreeMap<_, _> = horse_station::STABLES
            .iter()
            .enumerate()
            .flat_map(|(station, stable)| {
                stable
                    .cohort()
                    .map(move |(key, count)| ((station, key.to_owned()), count))
            })
            .collect();
        assert_eq!(projected, expected.values().sum::<usize>());
        assert_eq!(counts, expected);
        if let Some(first) = &first {
            assert_eq!(
                &placements, first,
                "one saved placement across Channels and boot"
            );
        } else {
            first = Some(placements);
        }
    }
    eprintln!("HORSE_STATION_BOOT_PG_EXECUTED");
    Ok(())
}

fn paddocks(
    world: WorldId,
) -> TestResult<impl Fn(ChannelId) -> TestResult<crate::map::boot::BundleWorld>> {
    use oteryn_world_bundle::bundle::{BuildClass, Family, Identity};
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let project = source::project_regions(&root, &[(126, 125), (128, 125)])?;
    let (registry, palette) = source::registry(&root, &project)?;
    let compiled = compile::compile(
        &compile::Input {
            regions: &project.regions,
            palette: &palette,
            identity: Identity {
                project_format_version: "OTERYN_WORLD_PROJECT/v2".into(),
                world_schema_version: "world-schema-1".into(),
                content_revision: "horse-station".into(),
                ..Identity::default()
            },
            world: source::world_extent(&root)?,
            build_class: BuildClass::NonProduction,
            draft_areas: Vec::new(),
            families: &project.families,
        },
        &registry,
    )?;
    let pins = crate::map::boot::BootPins {
        map_revision: format!(
            "sha256:{}",
            compiled
                .digest
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        ),
        bundle: crate::map::BundlePins {
            digest: compiled.digest,
            project_format_version: "OTERYN_WORLD_PROJECT/v2".into(),
            world_schema_version: "world-schema-1".into(),
            content_revision: "horse-station".into(),
            production: false,
        },
        // Retained STEP survey anchor, just north of the Palomino paddock.
        start: TilePos {
            x: 32442,
            y: 32229,
            floor: -7,
        },
    };
    Ok(move |channel| {
        let checked = crate::map::boot::check(compiled.bytes.clone(), pins.clone())?;
        Ok(checked.boot(world, channel, |key| {
            let compile::Resolution::Resolved(Family::Item, id) = registry.resolve(key) else {
                return None;
            };
            Some(crate::map::facts::ItemDefinition {
                reference: std::num::NonZeroU32::new(id.checked_add(1)?)?,
                solid: registry.solid_stated(key).then(|| registry.solid(key)),
                blocks_projectile: registry.solid(key),
                pickupable: false,
                door: false,
            })
        })?)
    })
}
