//! C20d: Character citizenship determines the durable temple and refill.
use super::character_home_town_fixtures::towns;
use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_pin};
use super::fixture::{Harness, debug, fence, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ChannelContentPin, CharacterId, CharacterLease, MovementLocalPosition};
use crate::map::{self, boot, overlay};
use oteryn_gameplay_combat::ability::creature_bite::CreatureBiteVitals;
use oteryn_world_bundle::subarea::Temple;

#[test]
fn default_and_changed_home_towns_respawn_at_their_own_temples() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async |admin| {
                scenario(admin.clone(), None).await?;
                scenario(admin, Some(6)).await?;
                eprintln!("POSTGRES_CASE_COMPLETED default_and_changed_home_towns_respawn_at_their_own_temples");
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "temple citizenship thread panicked")?
        .map_err(Into::into)
}

fn temple_position(temple: Temple) -> MovementLocalPosition {
    MovementLocalPosition {
        x: i32::from(temple.x),
        y: i32::from(temple.y),
        floor: -i16::from(temple.floor),
    }
}

async fn scenario(admin: String, citizenship: Option<u32>) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, "c20d_citizenship", false, false).await?;
    prepare_current_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let scope = fence(1)?.runtime_scope;
    let world = scope.world_id();
    let channel = crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?;
    let table = towns();
    let default = table.default_town.ok_or("default fixture town")?;
    let start = table
        .town(default)
        .and_then(|town| town.temple)
        .ok_or("default fixture temple")?;
    let selected = table
        .town(citizenship.unwrap_or(default))
        .and_then(|town| town.temple)
        .ok_or("selected fixture temple")?;
    let (controller, pin) = production_generation_with_pin(world, "content-1")?;
    let active = controller.active().ok_or("active generation")?;
    let (bytes, mut pins) = boot::tests::bundle();
    let mut fixture = oteryn_world_bundle::bundle::read(&bytes)?;
    let mut cells: Vec<_> = table
        .areas
        .iter()
        .filter_map(|area| area.temple)
        .flat_map(|temple| [temple.x, temple.x + 1])
        .collect();
    cells.sort_unstable();
    cells.dedup();
    fixture.manifest.subareas = table;
    fixture.manifest.palette.truncate(1);
    let sector = fixture.sectors.first_mut().ok_or("fixture sector")?;
    let ground = sector.tiles.first().ok_or("fixture ground")?.clone();
    sector.tiles = cells
        .into_iter()
        .map(|x| oteryn_world_bundle::sector::Tile {
            x,
            y: start.y,
            ..ground.clone()
        })
        .collect();
    let bytes = oteryn_world_bundle::writer::write(
        &fixture.manifest,
        &fixture.sectors,
        &Default::default(),
    )?;
    pins.digest = oteryn_world_bundle::bundle::read(&bytes)?.digest;
    let start_tile = overlay::TilePos {
        x: start.x,
        y: start.y,
        floor: start.floor,
    };
    let base = map::load(&bytes, &pins).map_err(debug)?;
    let bundle = boot::boot(
        &bytes,
        &boot::BootPins {
            bundle: pins,
            map_revision: overlay::map_revision(&base),
            start: start_tile,
        },
        world,
        channel,
        |_| None,
    )
    .map_err(debug)?;
    let cells = bundle
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let entry = crate::content::NativeEntryStart {
        x: i32::from(start.x),
        y: i32::from(start.y),
        floor: -i16::from(start.floor),
    };
    let room = pin
        .qualified_room()
        .bundle_view(
            cells.clone(),
            bundle.frame_binding_digest(world),
            bundle.map_revision_digest(),
            entry,
        )
        .ok_or("temple room")?;
    let channel_pin = ChannelContentPin::from_activation(
        world,
        1,
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (entry.x, entry.y, entry.floor),
    );
    let mut deps = Dependencies::with_content(
        channel_pin,
        room,
        active
            .native_gameplay()
            .ok_or("native gameplay")?
            .spell_book()
            .clone(),
    )?;
    deps.combat_room = Some(deps.room.clone());
    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    let (actor, session) = (deps.actor, deps.admitted.game_session_id);
    let mut admitted = deps.admitted;
    owner.admit_progression_session(&mut admitted).await;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(CharacterId::decode(&id(41)).map_err(debug)?, 2)
                    .map_err(debug)?,
            )
            .map_err(debug)?;
    }
    deps.initialize(&owner).await;
    assert_eq!(
        owner.home_temple(session).await,
        Some(temple_position(start))
    );
    if let Some(town) = citizenship {
        assert_eq!(
            owner.home_town(session, Some((actor, town))).await,
            Some(town)
        );
    }
    let expected = temple_position(selected);
    let death = {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .place_respawned_player(
                actor,
                session,
                MovementLocalPosition {
                    x: expected.x + 1,
                    ..expected
                },
            )
            .map_err(debug)?;
        let mut states = owner.states.spell_states.lock().await;
        let hit = states
            .apply_creature_damage(
                &mut runtime,
                actor,
                session,
                100_000,
                crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                    owner.owner_now().get(),
                ),
            )
            .ok_or("lethal hit")?;
        assert_eq!(hit.damage.health_after, 0);
        states
            .player_death(&runtime, actor, session)
            .ok_or("recorded death")?
    };
    // Crystal 201189f8 data-global/scripts/movements/teleport/citizen.lua:46-49
    // sets citizenship and uses that town's temple. TibiaWiki Death
    // (https://tibia.fandom.com/wiki/Death) describes the home-temple respawn.
    let (_, vitals) = owner
        .respawn_after_death(actor, session, death)
        .await
        .ok_or("temple refill")?;
    assert_eq!(
        (vitals.health, vitals.mana),
        (vitals.max_health, vitals.max_mana)
    );
    assert_eq!(
        deps.runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        expected
    );
    let saved = h
        .root
        .read_character_last_position(&authority, &h.node, current_fence(&owner, session).await?)
        .await
        .map_err(debug)?
        .ok_or("durable temple")?;
    assert_eq!(
        (
            saved.record.cell.x,
            saved.record.cell.y,
            saved.record.cell.floor
        ),
        (expected.x, expected.y, expected.floor)
    );
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}
