use super::fixture::debug;

use super::{Dependencies, TestResult};

use oteryn_world_bundle_compiler::{Error, bundle, compile, project::Families};

struct Ground(u32);

impl compile::KeyResolver for Ground {
    fn resolve(&self, _: &str) -> compile::Resolution {
        compile::Resolution::Resolved(bundle::Family::Item, self.0)
    }
    fn terrain(&self, _: &str) -> Result<Option<bundle::Terrain>, Error> {
        Ok(Some(bundle::Terrain {
            kind: bundle::TerrainKind::Ground,
            walkable: Some(true),
            ground_speed: Some(150),
            blocks_projectile: None,
        }))
    }
    fn floor_change(&self, _: &str) -> bool {
        false
    }
}

pub(super) fn world(
    deps: &Dependencies,
    generation: &crate::content::ActiveGeneration,
) -> TestResult<crate::map::boot::BundleWorld> {
    world_with_city(deps, generation, false)
}

pub(super) fn world_with_city(
    deps: &Dependencies,
    generation: &crate::content::ActiveGeneration,
    city: bool,
) -> TestResult<crate::map::boot::BundleWorld> {
    let index = generation
        .native_gameplay()
        .and_then(|n| n.item_index())
        .ok_or("item index")?;
    let key = "oteryn:item.tibia.i100";
    let ground = index
        .definition_ref("Item", key, "definition-r1")
        .ok_or("ground ref")?;
    let (_, mut pins) = crate::map::boot::tests::bundle();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let families = Families {
        subareas: compile::subareas::Source::load(&root)?,
        ..Families::default()
    };
    let input = compile::Input {
        regions: &[include_bytes!(
            "../../../../../../../tools/world-bundle-compiler/tests/fixtures/subarea-z07-x126-y121.b3"
        )
        .to_vec()],
        palette: &[key.into()],
        identity: bundle::Identity {
            project_format_version: pins.project_format_version.clone(),
            world_schema_version: pins.world_schema_version.clone(),
            content_revision: pins.content_revision.clone(),
            ..bundle::Identity::default()
        },
        world: bundle::Extent {
            min_x: 32000,
            min_y: 31000,
            max_x: 33000,
            max_y: 32000,
            floors: vec![-7],
        },
        build_class: bundle::BuildClass::Production,
        draft_areas: vec![],
        families: &families,
    };
    let compiled = compile::compile(&input, &Ground(ground.get() - 1))?;
    let bytes = if city {
        let mut source = oteryn_world_bundle::bundle::read(&compiled.bytes).map_err(debug)?;
        let (_, id) = source
            .manifest
            .subareas
            .resolve(32362, 31009, -7)
            .ok_or("city fixture mask")?;
        let areas = &mut source.manifest.subareas.areas;
        let index = areas
            .iter()
            .position(|area| area.id == id)
            .ok_or("city fixture area")?;
        let thais = "oteryn:content.area.city.thais";
        let old = std::mem::replace(&mut areas[index].key, thais.into());
        if let Some((_, area)) = areas
            .iter_mut()
            .enumerate()
            .find(|(i, area)| *i != index && area.key == thais)
        {
            area.key = old;
        }
        oteryn_world_bundle::writer::write_with_npcs(
            &source.manifest,
            &source.sectors,
            &source.spawns,
            &source.npcs,
        )
        .map_err(debug)?
    } else {
        compiled.bytes
    };
    pins.digest = oteryn_world_bundle::bundle::read(&bytes)
        .map_err(debug)?
        .digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    assert_eq!(
        base.subareas.resolve(32348, 31010, -7),
        None,
        "inaccessible mask pixel was filtered before boot"
    );
    crate::map::boot::boot(
        &bytes,
        &crate::map::boot::BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start: crate::map::overlay::TilePos {
                x: 32362,
                y: 31009,
                floor: -7,
            },
        },
        deps.admitted.world_id,
        deps.admitted.channel_id,
        |key| {
            Some(crate::map::facts::ItemDefinition {
                reference: index.definition_ref("Item", key, "definition-r1")?,
                solid: Some(false),
                blocks_projectile: false,
                pickupable: false,
                door: false,
            })
        },
    )
    .map_err(debug)
}
