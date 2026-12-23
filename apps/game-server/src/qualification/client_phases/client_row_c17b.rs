//! Client replay capture for SCENARIO_MATRIX C17b.
use super::*;
use oteryn_dev_client::{DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::actor_spell::SpellTarget;
use oteryn_protocol_oteryn::world_spatial_entities::{
    WorldSpatialEntitiesSnapshot, encode_world_spatial_entities_delta_with_item_handles,
    encode_world_spatial_entities_snapshot_with_item_handles,
};

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    if std::env::var_os("E2E_ALL_CAPTURE_DIR").is_none() {
        return;
    }
    if let Err(error) = verdict::observe(journey(clients)).await {
        evidence(&format!(
            "SEAM_EVIDENCE e2e_all scenario=C17b.client status=FAIL evidence={error}"
        ));
    }
}

fn own(client: &DevClientSession) -> TestResult<oteryn_dev_client::EntityRef> {
    let entities = client
        .world_entities()
        .ok_or("C17b.client entity snapshot absent")?;
    entities
        .iter()
        .find(|entity| &entity.entity.identity == entities.own_identity())
        .map(|entity| entity.entity)
        .ok_or_else(|| "C17b.client own entity absent".into())
}

fn spell_index() -> TestResult<std::num::NonZeroU32> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let input = crate::content::native_gameplay::NativeGameplayInput::from_manifest(
        &root.join("content/spells.manifest.json"),
    )?;
    let catalog =
        crate::spell::executable_catalog::compile(&input.catalog.bytes, &input.catalog.sha256)?;
    let selections = crate::spell::executable_catalog::compile_source_selection(
        &input.source_selection.bytes,
        &input.source_selection.sha256,
        &catalog,
    )?;
    let book = catalog.into_spell_book_with_selections(&selections)?;
    (1..=book.source_len())
        .filter_map(|index| {
            u32::try_from(index)
                .ok()
                .and_then(std::num::NonZeroU32::new)
        })
        .find(|index| {
            book.indexed(*index)
                .is_some_and(|spell| spell.name.eq_ignore_ascii_case("Invisibility"))
        })
        .ok_or_else(|| "C17b.client Invisibility spell absent".into())
}

fn write_capture(name: &str, bytes: &[u8]) {
    let Some(directory) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return;
    };
    if let Err(error) = std::fs::write(Path::new(&directory).join(name), bytes) {
        evidence(&format!(
            "C17b.client capture write failed file={name} error={error}"
        ));
    }
}

pub(super) fn observer_route(
    world: &BundleWorld,
    from: TilePos,
    caster: TilePos,
    caster_available: impl Fn(TilePos) -> bool,
) -> Option<(Option<StepDirection>, Vec<TownAction>)> {
    let approach = |caster: TilePos| {
        town_action_route_avoiding(
            world,
            from,
            |at| at.floor == caster.floor && at.x.abs_diff(caster.x).max(at.y.abs_diff(caster.y)) == 1,
            true,
            |at| at != caster,
        )
    };
    if let Some(path) = approach(caster) {
        return Some((None, path));
    }
    // The caster can be standing on the only sewer landing. Move aside on
    // the same floor before the observer uses the grate.
    CARDINAL_STEPS.into_iter().find_map(|step| {
        let next = destination(world, caster, step)?;
        if next.floor != caster.floor || !caster_available(next) {
            return None;
        }
        approach(next).map(|path| (Some(step), path))
    })
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    // Invisible needs level 35 and 440 mana.
    let (accounts, characters) =
        super::character_prep::dedicated_slots(clients, &[(1, "NODE_BOOT_C17B_CLIENT_ACCOUNT")])
            .await?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    super::character_prep::prepare_build(clients, 1, 100, "sorcerer").await?;
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let mut caster = connect_character(clients, 0xc1, 1).await?;
    let mut observer = connect_character(clients, 0xc2, 0).await?;
    travel_to_spawn(&mut caster, world, &metadata.spawns, "oteryn:creature.rat").await?;
    let occupied = visible_blocking_tiles(&caster);
    let (step, path) = observer_route(
        world,
        tile(observer.world_spatial().actor_position)?,
        tile(caster.world_spatial().actor_position)?,
        |at| !occupied.contains(&at),
    )
    .ok_or("C17b.client observer cannot reach caster")?;
    if let Some(step) = step {
        walk(&mut caster, world, &[step]).await?;
    }
    walk_town_actions(&mut observer, world, &path).await?;
    let caster_ref = own(&caster)?;
    let entities = observer
        .world_entities()
        .ok_or("C17b.client observer entity snapshot absent")?;
    if entities.get(&caster_ref).is_none() {
        return Err("C17b.client caster was not initially visible".into());
    }
    let snapshot = WorldSpatialEntitiesSnapshot {
        content_generation: observer.world_spatial().content_generation,
        actor_position: observer.world_spatial().actor_position,
        own_identity: *entities.own_identity(),
        entities: entities.iter().copied().collect(),
    };
    let snapshot_payload = encode_world_spatial_entities_snapshot_with_item_handles(&snapshot)
        .map_err(|error| format!("C17b.client snapshot encode: {error:?}"))?;
    observer.take_events();
    let cast = caster
        .cast_spell(spell_index()?, SpellTarget::None, false)
        .await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut priors = Vec::new();
    let removed = 'found: loop {
        observer.service_liveness(Duration::from_millis(50)).await?;
        for event in observer.take_events() {
            if let SessionEvent::WorldSpatialEntities(delta) = event {
                if delta.value.leave.contains(&caster_ref) {
                    break 'found delta;
                }
                let payload = encode_world_spatial_entities_delta_with_item_handles(&delta.value)
                    .map_err(|error| format!("C17b.client prior encode: {error:?}"))?;
                priors.push((delta.base_revision, delta.new_revision, payload));
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("C17b.client visibility leave delta absent".into());
        }
    };
    let delta_payload = encode_world_spatial_entities_delta_with_item_handles(&removed.value)
        .map_err(|error| format!("C17b.client delta encode: {error:?}"))?;
    super::client_row_m07::write_priors("c17b", &priors)?;
    write_capture("c17b-snapshot.bin", &snapshot_payload);
    write_capture("c17b-invisible.bin", &delta_payload);
    write_capture(
        "c17b-expected.txt",
        format!(
            "{} {} {} {} {}\n",
            removed.base_revision,
            removed.new_revision,
            removed.server_sequence,
            caster_ref
                .identity
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>(),
            caster_ref.generation
        )
        .as_bytes(),
    );
    // Both at once: an idle client must not wait out the other's logout block.
    tokio::try_join!(
        super::full_row_p05::logout_after_combat(&mut caster),
        super::full_row_p05::logout_after_combat(&mut observer),
    )?;
    evidence(&format!(
        "SEAM_EVIDENCE e2e_all scenario=C17b.client status=PASS cast_sequence={} leave_sequence={}",
        cast.result_server_sequence, removed.server_sequence
    ));
    Ok(())
}
