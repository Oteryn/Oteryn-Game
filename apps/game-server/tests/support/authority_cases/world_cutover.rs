//! A World cutover A -> B -> A on a populated World. The operator side runs as the schema
//! owner, the node side as `oteryn_game_runtime`. Everything but Ground stays where it was.
use super::house_podium::placed_podiums;
use crate::durability::DurabilityRoot;
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::runtime_scope_assignment::{
    AssignmentCommand, AssignmentOutcome, AssignmentRequest, ControlActor, OperationKey,
    RuntimeScopeAssignmentWriter,
};
use crate::durability::world_reset::{
    BundleHouseCatalogue, WorldContentTuple, WorldCutover, WorldCutoverOutcome,
};
use crate::foundation::WorldId;
use crate::item_transfer_postgres_cases::{
    CHANNEL, CHARACTER, COIN, Harness, SESSION, STONE, TestResult, WORLD, configured_admin, debug,
    id, runtime, scope, uuid_text,
};
use oteryn_gameplay_content::content::{QualifiedNativeEntryRoom, qualify_native_entry_room};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const HOUSE: &str = "oteryn:content.house.podium_test";
const VACANT: &str = "oteryn:content.house.cutover_vacant";
/// The column of the House tile and of every interior item, on row 0 of floor -7.
const HOUSE_X: u16 = 6;
const BASE: &str = "oteryn:item.tibia.i100";
const INSTALLED: &str = "oteryn:item.tibia.i101";
const PLACEMENT: &str = "1001";
const ABSENT: &str = "absent or retired in the target";
const READY: &str = "World cutover refused: a Channel of the World is ready";

#[test]
fn world_cutover_keeps_custody_and_returns_to_the_first_release() -> TestResult {
    run("world_cutover", async |h| {
        let room = room()?;
        let a = Release::new("release-a", &[(HOUSE_X, 42)])?;
        // The same House under another source id: only its catalogue key counts.
        let b = Release::new("release-b", &[(HOUSE_X, 142)])?;
        let other = Release::new("release-c", &[(HOUSE_X, 42)])?;
        let ground = populate(h, &a, &room).await?;
        assert_eq!(record(h).await?, (0, false, a.content(&room)));
        let before = custody(h).await?;
        assert!(
            before["interior"]
                .as_array()
                .is_some_and(|rows| !rows.is_empty())
        );
        assert_eq!(before["visits"][0]["state"], "ACTIVE");
        let publish = async |epoch, release: &Release| -> TestResult<WorldCutoverOutcome> {
            h.root.await_ready().await?;
            Ok(h.root
                .publish_world_cutover(world()?, release.cutover(epoch, &room))
                .await?)
        };

        // A serving Channel stops the cutover; a new assignment closes its guard.
        assert_eq!(
            publish(0, &b).await?,
            WorldCutoverOutcome::Refused(READY.into())
        );
        assert_eq!(h.count("game_world_reset_jobs").await?, 0);
        assert_eq!(evidence(h, &b).await?, None, "a refusal writes no evidence");
        assign(h, 11).await?;
        assert_eq!(publish(0, &b).await?, WorldCutoverOutcome::Published);
        assert_eq!(publish(0, &b).await?, WorldCutoverOutcome::AlreadyPublished);
        assert!(matches!(
            publish(0, &other).await?,
            WorldCutoverOutcome::Refused(_)
        ));
        assert_eq!(record(h).await?, (0, true, b.content(&room)));
        assert_eq!(custody(h).await?, before, "publication moves nothing");

        let seal = h.recovery.seal_current().map_err(debug)?;
        {
            // The Channel must get an owner that is newer than the published cohort.
            let node = runtime_root(h).await?;
            let authority = node.open_character_authority(&seal).await.map_err(debug)?;
            assert_eq!(finish(h, &node, &authority, &room, &b).await?, None);
            assign(h, 12).await?;
            // The process stops after the first retired Ground item.
            for statement in [
                "CREATE FUNCTION cutover_stop_after_one() RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER AS $$ BEGIN IF (SELECT count(*) FROM public.game_item_decay_retire_receipts)>1 THEN RETURN NULL; END IF; RETURN NEW; END $$",
                "CREATE TRIGGER cutover_stop_after_one BEFORE INSERT ON game_item_audit_outbox FOR EACH ROW EXECUTE FUNCTION cutover_stop_after_one()",
            ] {
                sqlx::query(statement).execute(&h.pool).await?;
            }
            assert!(finish(h, &node, &authority, &room, &b).await.is_err());
            assert_eq!(h.count("game_item_decay_retire_receipts").await?, 1);
            assert_eq!(record(h).await?.0, 0);
            sqlx::query("DROP TRIGGER cutover_stop_after_one ON game_item_audit_outbox")
                .execute(&h.pool)
                .await?;
        }
        // The next process resumes, and a repeat after the commit returns the same epoch.
        let node = runtime_root(h).await?;
        let authority = node.open_character_authority(&seal).await.map_err(debug)?;
        let reset = node
            .retiring_world_reset(world()?)
            .await?
            .ok_or("retiring")?;
        for _ in 0..2 {
            node.await_ready().await?;
            let epoch = node
                .finish_bundle_world_reset(&authority, &h.node, &reset, &room, &b.houses)
                .await
                .map_err(debug)?;
            assert_eq!(epoch, Some(1));
        }
        assert_eq!(record(h).await?, (1, false, b.content(&room)));
        for item in ground {
            assert_eq!(h.item_state(item).await?, (0, 2), "Ground is retired");
        }
        assert_eq!(h.count("game_item_ground_locations").await?, 0);
        assert_eq!(custody(h).await?, before);
        assert_eq!(pools(h).await?, vec![(b.digest.to_vec(), 5, 777)]);
        assert_eq!(
            decoration(h, &b).await?,
            Some((INSTALLED.into(), 1, Some(99_000)))
        );
        assert_eq!(publish(0, &b).await?, WorldCutoverOutcome::AlreadyPublished);

        // Back to A. Its evidence predates the House keys and is filled exactly once.
        assert_eq!(evidence(h, &a).await?, Some(Value::Null));
        assign(h, 13).await?;
        assert_eq!(publish(1, &a).await?, WorldCutoverOutcome::Published);
        assert_eq!(evidence(h, &a).await?, Some(json!({"42": HOUSE})));
        for change in [
            "house_keys='{\"1\":\"x\"}'",
            "house_keys=NULL",
            "house_tiles='[]'",
        ] {
            let refused = sqlx::query(sqlx::AssertSqlSafe(format!(
                "UPDATE game_world_reset_bundle_house_catalogues SET {change} WHERE bundle_digest=$1"
            )))
            .bind(a.digest.as_slice())
            .execute(&h.pool)
            .await;
            assert_eq!(code(refused).as_deref(), Some("23514"), "{change}");
        }
        assign(h, 14).await?;
        assert_eq!(finish(h, &node, &authority, &room, &a).await?, Some(2));
        assert_eq!(record(h).await?, (2, false, a.content(&room)));
        assert_eq!(custody(h).await?, before);
        assert_eq!(pools(h).await?, vec![(a.digest.to_vec(), 5, 777)]);
        assert_eq!(
            decoration(h, &a).await?.map(|row| row.0),
            Some(INSTALLED.into())
        );

        // An A->A save of the World still publishes while its Channel is ready.
        set_ready(h, true).await?;
        assert!(republish(h).await?);
        eprintln!("WORLD-CUTOVER-PG verified A->B->A custody, resume and replay");
        Ok(())
    })
}

#[test]
fn world_cutover_to_new_native_content_of_the_same_bundle_keeps_a_held_house() -> TestResult {
    run("world_cutover_native", async |h| {
        let room = room()?;
        let a = Release::new("release-a", &[(HOUSE_X, 42)])?;
        populate(h, &a, &room).await?;
        let before = custody(h).await?;
        assign(h, 11).await?;
        let mut cutover = a.cutover(0, &room);
        cutover.content.server = [9; 32];
        h.root.await_ready().await?;
        assert_eq!(
            h.root.publish_world_cutover(world()?, cutover).await?,
            WorldCutoverOutcome::Published
        );
        assign(h, 12).await?;
        replica(h, "DELETE FROM game_item_ground_locations").await?;

        // Activation judges every held House again.
        let stray = format!(
            "INSERT INTO game_house_tiles VALUES('{}','{HOUSE}',decode('{}','hex'))",
            uuid_text(id(WORLD)),
            position(1)
        );
        replica(h, &stray).await?;
        assert_eq!(code(activate(h).await).as_deref(), Some("23514"));
        replica(
            h,
            &format!(
                "DELETE FROM game_house_tiles WHERE spatial_position=decode('{}','hex')",
                position(1)
            ),
        )
        .await?;
        assert_eq!(activate(h).await?.as_deref(), Some("NEW_EPOCH"));
        assert_eq!(activate(h).await?.as_deref(), Some("HISTORICAL"));
        assert_eq!(custody(h).await?, before);
        assert_eq!(pools(h).await?, vec![(a.digest.to_vec(), 5, 777)]);
        assert_eq!(
            decoration(h, &a).await?,
            Some((INSTALLED.into(), 1, Some(99_000)))
        );
        Ok(())
    })
}

#[test]
fn world_cutover_names_every_house_that_stops_it() -> TestResult {
    run("world_cutover_houses", async |h| {
        let room = room()?;
        let a = Release::new("release-a", &[(HOUSE_X, 42), (2, 77)])?;
        populate(h, &a, &room).await?;
        // A House that was auctioned once is vacant but keeps its tile rows.
        replica(
            h,
            &format!(
                "INSERT INTO game_house_properties(world_id,house_key,kind,state,rent_gold,content_digest) VALUES('{world}','{VACANT}','private_house',1,0,decode(repeat('07',32),'hex')); \
                 INSERT INTO game_house_ownership(world_id,house_key,ownership_revision,acquisition_receipt_ref) VALUES('{world}','{VACANT}',1,game_character_uuid_v7()); \
                 INSERT INTO game_house_tiles VALUES('{world}','{VACANT}',decode('{at}','hex'))",
                world = uuid_text(id(WORLD)),
                at = position(2)
            ),
        )
        .await?;
        assign(h, 11).await?;
        let conflicts = async |cutover: WorldCutover| -> TestResult<Vec<(String, String)>> {
            h.root.await_ready().await?;
            let target = cutover.content.target;
            match h.root.publish_world_cutover(world()?, cutover).await? {
                WorldCutoverOutcome::HouseConflicts(found) => {
                    assert_eq!(h.count("game_world_reset_jobs").await?, 0);
                    let stored: i64 = sqlx::query_scalar(
                        "SELECT count(*) FROM game_world_reset_bundle_house_catalogues WHERE bundle_digest=$1",
                    )
                    .bind(target.as_slice())
                    .fetch_one(&h.pool)
                    .await?;
                    assert_eq!(stored, 0, "a refused cutover stores no evidence");
                    Ok(found)
                }
                other => Err(format!("expected House conflicts, got {other:?}").into()),
            }
        };
        let row = |house: &str, reason: &str| (house.to_owned(), reason.to_owned());
        let absent = Release::new("absent", &[])?;
        assert_eq!(
            conflicts(absent.cutover(0, &room)).await?,
            vec![
                row(VACANT, ABSENT),
                row(HOUSE, ABSENT),
                row(HOUSE, "an interior item is outside the House in the target"),
            ]
        );
        // The file places the House, but the release retired its key.
        let mut retired = Release::new("retired", &[(HOUSE_X, 42), (2, 77)])?.cutover(0, &room);
        retired.house_kinds.remove(HOUSE);
        assert_eq!(conflicts(retired).await?, vec![row(HOUSE, ABSENT)]);

        let mut moved = Release::new("moved", &[(7, 42), (3, 77)])?.cutover(0, &room);
        moved.house_kinds.insert(HOUSE.into(), "guildhall".into());
        moved
            .base_entries
            .insert(PLACEMENT.into(), INSTALLED.into());
        assert_eq!(
            conflicts(moved).await?,
            vec![
                row(VACANT, "vacant, installed tiles differ"),
                row(
                    HOUSE,
                    "an installed decoration has no equal base entry in the target"
                ),
                row(HOUSE, "an interior item is outside the House in the target"),
                row(HOUSE, "installed tiles differ"),
                row(
                    HOUSE,
                    "its kind changes while it is not vacant or its auction is open"
                ),
            ]
        );

        // A vacant House without an open auction may change its kind.
        let mut kept = Release::new("kept", &[(HOUSE_X, 42), (2, 77)])?.cutover(0, &room);
        kept.house_kinds.insert(VACANT.into(), "shop".into());
        h.root.await_ready().await?;
        assert_eq!(
            h.root.publish_world_cutover(world()?, kept).await?,
            WorldCutoverOutcome::Published
        );
        Ok(())
    })
}

#[test]
fn world_cutover_waits_for_instances_and_the_runtime_role_cannot_start_one() -> TestResult {
    run("world_cutover_refusal", async |h| {
        let room = room()?;
        let a = Release::new("release-a", &[(HOUSE_X, 42)])?;
        let b = Release::new("release-b", &[(HOUSE_X, 142)])?;
        populate(h, &a, &room).await?;
        assign(h, 11).await?;

        // The role of the node can neither create an epoch nor publish or store evidence.
        let node = runtime_root(h).await?;
        assert!(
            node.publish_world_cutover(world()?, b.cutover(0, &room))
                .await
                .is_err()
        );
        node.await_ready().await?;
        assert!(
            node.initialize_world_epoch(world()?, a.content(&room))
                .await
                .is_err()
        );
        let rights: Vec<(String, bool)> = sqlx::query_as(
            "SELECT p.proname::text,has_function_privilege('oteryn_game_runtime',p.oid,'EXECUTE') FROM pg_proc p
             WHERE p.pronamespace=current_schema()::regnamespace AND p.proname=ANY($1::text[]) ORDER BY 1",
        )
        .bind(vec![
            "game_world_reset_activate",
            "game_world_reset_carry_decorations",
            "game_world_reset_house_moves",
            "game_world_reset_initialize",
            "game_world_reset_publish",
        ])
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(
            rights
                .iter()
                .map(|(_, granted)| *granted)
                .collect::<Vec<_>>(),
            [true, false, false, false, false],
            "{rights:?}"
        );

        // A Ground item of an Instance is removed only by the content that opened it.
        replica(
            h,
            "UPDATE game_item_ground_locations SET scope_kind=2,channel_id=NULL,instance_id=game_character_uuid_v7() WHERE item_instance_id=(SELECT item_instance_id FROM game_item_ground_locations LIMIT 1)",
        )
        .await?;
        h.root.await_ready().await?;
        assert_eq!(
            h.root
                .publish_world_cutover(world()?, b.cutover(0, &room))
                .await?,
            WorldCutoverOutcome::Refused(
                "World cutover refused: an Instance of the World holds Ground items".into()
            )
        );
        assert_eq!(h.count("game_world_reset_jobs").await?, 0);
        Ok(())
    })
}

struct Release {
    digest: [u8; 32],
    houses: BundleHouseCatalogue,
}

impl Release {
    /// The walkable strip x 1..=7 on floor -7 with `houses` as (x, source House id).
    fn new(revision: &str, houses: &[(u16, u32)]) -> TestResult<Self> {
        use oteryn_world_bundle::{bundle, writer};
        let (bytes, _) = oteryn_gameplay_world::map::boot::tests::bundle();
        let mut base = bundle::read(&bytes)?;
        base.manifest.identity.content_revision = revision.into();
        for tile in base.sectors.iter_mut().flat_map(|sector| &mut sector.tiles) {
            tile.house = houses
                .iter()
                .find(|(x, _)| *x == tile.x)
                .map_or(0, |(_, house)| *house);
        }
        let bytes = writer::write(&base.manifest, &base.sectors, &Default::default())?;
        let digest = bundle::read(&bytes)?.digest;
        Ok(Self {
            digest,
            houses: BundleHouseCatalogue::decode(&bytes, digest)?,
        })
    }

    fn content(&self, room: &QualifiedNativeEntryRoom) -> WorldContentTuple {
        WorldContentTuple {
            target: self.digest,
            map_revision: format!("sha256:{}", hex(&self.digest)),
            server: room.compiled().server_digest(),
            client: room.compiled().client_digest(),
            frame: room.frame_binding().digest(),
        }
    }

    fn cutover(&self, epoch: u64, room: &QualifiedNativeEntryRoom) -> WorldCutover {
        let key = |house: u32| if house == 77 { VACANT } else { HOUSE };
        WorldCutover {
            epoch,
            content: self.content(room),
            house_tiles: self.houses.tiles().to_vec(),
            house_keys: self
                .houses
                .tiles()
                .iter()
                .map(|tile| (tile.3.to_string(), key(tile.3).to_owned()))
                .collect(),
            house_kinds: self
                .houses
                .tiles()
                .iter()
                .map(|tile| (key(tile.3).to_owned(), "private_house".to_owned()))
                .collect(),
            base_entries: BTreeMap::from([(PLACEMENT.to_owned(), BASE.to_owned())]),
        }
    }
}

/// A Character in its House with four interior items, one open Grizzly boss visit, one installed
/// decoration, two Ground items, one Cyclopedia pool and epoch 0 of release `a`. Returns the Ground items.
async fn populate(
    h: &Harness,
    a: &Release,
    room: &QualifiedNativeEntryRoom,
) -> TestResult<[[u8; 16]; 2]> {
    placed_podiums(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let ground = [
        h.mint(&authority, STONE, 1).await?,
        h.mint(&authority, COIN, 7).await?,
    ];
    let world_id = uuid_text(id(WORLD));
    sqlx::query("INSERT INTO game_control_scope_grants(control_role,world_id,channel_id,operation) SELECT session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,op FROM unnest(ARRAY[2,4]::smallint[]) op")
        .bind(id(WORLD).as_slice()).bind(id(CHANNEL).as_slice()).execute(&h.pool).await?;
    let content = a.content(room);
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(WORLD).as_slice()).bind(id(CHANNEL).as_slice())
        .bind(content.server.as_slice()).bind(content.client.as_slice()).bind(content.frame.as_slice())
        .execute(&h.pool).await?;
    // The podium fixture uses a synthetic position; a bundle has only map cells. The
    // decoration and the pool are the stored results of owners that this case does not drive.
    // The Character's sessions model a stopped World.
    replica(
        h,
        &format!(
            "UPDATE game_house_tiles SET spatial_position=decode('{at}','hex') WHERE house_key='{HOUSE}'; \
             UPDATE game_item_house_interior_locations SET spatial_position=decode('{at}','hex') WHERE house_key='{HOUSE}'; \
             UPDATE game_durability_reconnect_sessions SET session_state=3; \
             INSERT INTO game_house_base_decoration_receipts(transaction_id,game_session_id,command_id,event_kind,character_id,world_id,house_key,bundle_digest,placement_key,before_key,after_key,before_revision,after_deadline_ms,intent) \
              VALUES('{receipt}','{session}',900,1,'{character}','{world_id}','{HOUSE}',decode('{digest}','hex'),{PLACEMENT},'{BASE}','{INSTALLED}',0,99000,decode('01','hex')); \
             INSERT INTO game_house_base_decorations VALUES('{world_id}','{HOUSE}',decode('{digest}','hex'),{PLACEMENT},'{INSTALLED}',1,99000,'{receipt}'); \
             INSERT INTO game_world_cyclopedia(world_id,bundle_digest,catalogue_digest,area_id,pool) VALUES('{world_id}',decode('{digest}','hex'),decode(repeat('28',32),'hex'),5,777); \
             INSERT INTO game_world_reset_bundle_house_catalogues(bundle_digest,house_tiles) VALUES(decode('{digest}','hex'),'{tiles}'); \
             INSERT INTO game_character_grizzly_boss_entries(character_id,cause_id,cause_ordinal,transition_key,boss_id,boss_track,world_id,channel_id,scope_generation,lease_generation,exit_x,exit_y,exit_floor,content_revision,frame_digest,entered_at,deadline_at) \
              VALUES('{character}','{session}',901,'oteryn:quest-transition/grizzly/enter-boss-1',1,'track','{world_id}','{channel}',1,1,1,0,7,'sha256:{digest}',decode('{digest}','hex'),0,600000)",
            at = position(HOUSE_X),
            channel = uuid_text(id(CHANNEL)),
            receipt = uuid_text(id(120)),
            session = uuid_text(id(SESSION)),
            character = uuid_text(id(CHARACTER)),
            digest = hex(&a.digest),
            tiles = serde_json::to_string(a.houses.tiles())?,
        ),
    )
    .await?;
    h.root.await_ready().await?;
    for created in [true, false] {
        assert_eq!(
            h.root
                .initialize_world_epoch(world()?, content.clone())
                .await?,
            Ok(created)
        );
    }
    Ok(ground)
}

/// Rows of owners outside this case, written without their triggers.
async fn replica(h: &Harness, statements: &str) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "SET LOCAL session_replication_role=replica; {statements}"
    )))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

async fn set_ready(h: &Harness, ready: bool) -> TestResult {
    replica(
        h,
        &format!("UPDATE game_durability_admission_runtime_guards SET ready={ready}"),
    )
    .await
}

/// Give the Channel to its node again, at the next generation. This closes its guard.
async fn assign(h: &Harness, operation: u8) -> TestResult {
    let scope = scope()?;
    h.root.await_ready().await?;
    let writer = RuntimeScopeAssignmentWriter::open(h.root.clone(), "item-transfer-writer")
        .await
        .map_err(debug)?;
    let predecessor = h
        .root
        .read_runtime_scope_predecessor(scope)
        .await
        .map_err(debug)?
        .ok_or("predecessor")?;
    let outcome = writer
        .submit(&AssignmentRequest {
            operation_key: OperationKey::from_bytes([operation; 32]),
            actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
            command: AssignmentCommand::Replace {
                scope,
                predecessor,
                target: h.node.fact(),
            },
        })
        .await
        .map_err(debug)?;
    assert!(matches!(outcome, AssignmentOutcome::Committed(_)));
    Ok(())
}

async fn finish(
    h: &Harness,
    node: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    room: &QualifiedNativeEntryRoom,
    release: &Release,
) -> TestResult<Option<u64>> {
    node.await_ready().await?;
    let reset = node
        .retiring_world_reset(world()?)
        .await?
        .ok_or("retiring reset")?;
    Ok(node
        .finish_bundle_world_reset(authority, &h.node, &reset, room, &release.houses)
        .await
        .map_err(debug)?)
}

async fn activate(h: &Harness) -> Result<Option<String>, sqlx::Error> {
    let fact = h.node.fact();
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
        .execute(&mut *tx)
        .await?;
    let outcome = sqlx::query_scalar(
        "SELECT game_world_reset_activate(world_id,reset_epoch,retirement_binding,target_digest,target_map_revision,
         target_server_digest,target_client_digest,target_frame_digest,encode($2,'hex')::uuid,$3::text::numeric)
         FROM game_world_reset_jobs WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=0",
    )
    .bind(id(WORLD).as_slice())
    .bind(fact.node_id().as_bytes().as_slice())
    .bind(fact.registration_revision().to_string())
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(outcome)
}

/// The Server Save of the active content.
async fn republish(h: &Harness) -> TestResult<bool> {
    Ok(sqlx::query_scalar(
        "SELECT game_world_reset_publish(e.world_id,e.reset_epoch,e.target_digest,e.map_revision,e.server_digest,e.client_digest,e.frame_digest,c.house_tiles,e.calendar_revision)
         FROM game_world_reset_active a JOIN game_world_reset_epochs e USING(world_id,reset_epoch)
         JOIN game_world_reset_bundle_house_catalogues c ON c.bundle_digest=e.target_digest",
    )
    .fetch_one(&h.pool)
    .await?)
}

async fn record(h: &Harness) -> TestResult<(u64, bool, WorldContentTuple)> {
    h.root.await_ready().await?;
    let record = h
        .root
        .world_epoch_record(world()?)
        .await?
        .ok_or("World epoch")?;
    Ok((record.epoch, record.retiring, record.content))
}

/// The stored House keys of `release`; `None` without an evidence row.
async fn evidence(h: &Harness, release: &Release) -> TestResult<Option<Value>> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(house_keys,'null'::jsonb) FROM game_world_reset_bundle_house_catalogues WHERE bundle_digest=$1",
    )
    .bind(release.digest.as_slice())
    .fetch_optional(&h.pool)
    .await?)
}

async fn pools(h: &Harness) -> TestResult<Vec<(Vec<u8>, i64, i64)>> {
    Ok(sqlx::query_as(
        "SELECT bundle_digest,area_id,pool FROM game_world_cyclopedia WHERE area_id>0 ORDER BY area_id",
    )
    .fetch_all(&h.pool)
    .await?)
}

async fn decoration(
    h: &Harness,
    release: &Release,
) -> TestResult<Option<(String, i64, Option<i64>)>> {
    Ok(sqlx::query_as(
        "SELECT definition_key,revision::bigint,decay_deadline_ms FROM game_house_base_decorations WHERE bundle_digest=$1",
    )
    .bind(release.digest.as_slice())
    .fetch_optional(&h.pool)
    .await?)
}

/// Every row that a cutover may not touch.
async fn custody(h: &Harness) -> TestResult<Value> {
    Ok(sqlx::query_scalar(
        "SELECT jsonb_build_object(
           'characters',(SELECT jsonb_agg(to_jsonb(c) ORDER BY character_id) FROM game_character_roots c),
           'ownership',(SELECT jsonb_agg(to_jsonb(o) ORDER BY house_key) FROM game_house_ownership o),
           'properties',(SELECT jsonb_agg(to_jsonb(p) ORDER BY house_key) FROM game_house_properties p),
           'interior',(SELECT jsonb_agg(to_jsonb(l) ORDER BY item_instance_id) FROM game_item_house_interior_locations l),
           'provenance',(SELECT jsonb_agg(to_jsonb(r) ORDER BY item_instance_id) FROM game_item_house_reclaim_provenance r),
           'visits',(SELECT jsonb_agg(to_jsonb(v)) FROM game_character_grizzly_boss_entries v),
           'slots',(SELECT jsonb_agg(to_jsonb(s) ORDER BY to_jsonb(s)::text) FROM game_item_container_slots s),
           'items',(SELECT jsonb_agg(to_jsonb(i) ORDER BY item_instance_id) FROM game_item_instances i
             WHERE item_instance_id IN (SELECT item_instance_id FROM game_item_house_interior_locations)))",
    )
    .fetch_one(&h.pool)
    .await?)
}

fn code<T>(result: Result<T, sqlx::Error>) -> Option<String> {
    let error = result.err()?;
    Some(error.as_database_error()?.code()?.into_owned())
}

/// The stored cell (x, 0, -7) as hexadecimal text.
fn position(x: u16) -> String {
    format!("{:08x}{:08x}{:04x}", i32::from(x), 0, -7_i16)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn world() -> TestResult<WorldId> {
    Ok(WorldId::decode(&id(WORLD)).map_err(debug)?)
}

fn room() -> TestResult<QualifiedNativeEntryRoom> {
    Ok(qualify_native_entry_room(world()?)?)
}

async fn runtime_root(h: &Harness) -> TestResult<DurabilityRoot> {
    let root = DurabilityRoot::connect_test_runtime(&format!(
        "{}?options=-c%20role%3Doteryn_game_runtime",
        h.database.url
    ))?;
    assert!(root.maintain_ready_once().await?);
    Ok(root)
}

fn run(
    name: &'static str,
    exercise: impl AsyncFnOnce(&Harness) -> TestResult + Send + 'static,
) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .name(name.into())
        .stack_size(64 << 20)
        .spawn(move || {
            let result: TestResult = (|| {
                runtime()?.block_on(async {
                    let harness = Harness::create(admin, name).await?;
                    let result = exercise(&harness).await;
                    harness.cleanup().await?;
                    result
                })
            })();
            result.map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "World cutover PostgreSQL thread panicked")??;
    Ok(())
}
