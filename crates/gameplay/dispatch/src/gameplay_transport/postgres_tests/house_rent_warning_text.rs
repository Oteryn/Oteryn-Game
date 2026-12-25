//! A due rent warning is readable by its owner at a depot locker.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::admission_authority_guards::AdmissionGuardStore;
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::character_command::account_deletion::{Config, Intent};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::native_admission_source::{
    DescriptorRegistration, FreshStoreProvenance, NativeSourceOperation, NativeSourceSubject,
    SourceObservation,
};
use crate::durability::public_projections::house_catalogue::{
    PublicHouseCatalogue, PublicHouseMetadata,
};
use crate::foundation::admission_authority_publication::{
    AdmissionAuthorityGuardKeyV1, AdmissionAuthorityPublicationChangeV1,
    AdmissionAuthorityPublicationV1,
};
use crate::foundation::fresh_admission_durability::FreshAdmissionDurableOutcomeV1;
use crate::foundation::{MovementLocalPosition, RuntimeScopeRefV1};
use crate::gameplay_transport::item_view::ItemKey;
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::SelectedCapabilities,
    connection::{
        AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority, LivenessPolicy, serve_admitted,
    },
    tcp_tls::{read_frame, write_frame},
};
use crate::map::{
    boot::{BootPins, boot, tests::bundle_with_item_ids},
    facts::ItemDefinition,
};
use crate::native_admission_source::{
    account_closure::{LifecycleObservation, LifecycleRequest},
    character_commands::{Decision, Input},
};
use oteryn_gameplay_durability::GAME_MIGRATOR;
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, MessageType, container_tree as tree, decode_command_result,
    decode_state_delta, decode_wire_envelope, depot_search as depot, encode_client_command,
    item_inscription as inscription, item_view as items,
};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, DuplexStream};

const HOUSE: &str = "oteryn:content.house.rent_warning_text";
const OTHER_HOUSE: &str = "oteryn:content.house.rent_warning_other";
const HOUSE_NAME: &str = "Admiral's Avenue 1";

#[derive(Clone, Copy)]
enum Case {
    Fresh,
    RetrieveAll { with_legacy: bool },
    DetachedInbox,
    RestoredInbox(Option<WarningMove>),
    LegacyInscription,
    ClosingCatalogue,
}

#[derive(Clone, Copy)]
enum WarningMove {
    InboxWithdrawal,
    DepotRetrieve,
}

#[test]
fn owner_opens_monthly_rent_warning_in_inbox_postgres() -> TestResult {
    run_case(Case::Fresh)
}

#[test]
fn rent_warning_upgrade_skips_detached_inbox_postgres() -> TestResult {
    run_case(Case::DetachedInbox)
}

#[test]
fn owner_opens_legacy_rent_warning_after_closure_cancel_postgres() -> TestResult {
    run_case(Case::RestoredInbox(None))
}

#[test]
fn owner_withdraws_legacy_rent_warning_after_closure_cancel_postgres() -> TestResult {
    run_case(Case::RestoredInbox(Some(WarningMove::InboxWithdrawal)))
}

#[test]
fn owner_retrieves_legacy_rent_warning_after_closure_cancel_postgres() -> TestResult {
    run_case(Case::RestoredInbox(Some(WarningMove::DepotRetrieve)))
}

#[test]
fn owner_opens_backfilled_rent_warning_in_inbox_postgres() -> TestResult {
    run_case(Case::LegacyInscription)
}

#[test]
fn rent_warning_catalogue_refresh_skips_closing_house_postgres() -> TestResult {
    run_case(Case::ClosingCatalogue)
}

#[test]
fn rent_warning_letter_is_readable_after_inbox_claim_postgres() -> TestResult {
    run_case(Case::RetrieveAll { with_legacy: false })
}

#[test]
fn retrieve_all_claims_legacy_and_new_house_rent_letters_postgres() -> TestResult {
    run_case(Case::RetrieveAll { with_legacy: true })
}

fn run_case(case: Case) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| {
                let h = Harness::create_with_admission_seed(
                    admin,
                    "house_rent_warning_text",
                    true,
                    false,
                )
                .await?;
                let result = exercise(&h, case).await;
                let cleanup = h.cleanup().await;
                result.and(cleanup)
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "house rent warning PG worker panicked")??;
    Ok(())
}

async fn exercise(h: &Harness, case: Case) -> TestResult {
    let offline_runtime = match case {
        Case::ClosingCatalogue => None,
        Case::RestoredInbox(_) => {
            // Rent must run while the owner is offline so the closure can
            // detach custody without any session or connection to drain.
            let now =
                sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
                    .fetch_one(&h.pool)
                    .await?;
            let mut source = super::fresh_fixture::fresh::Source::new(now)?;
            source
                .rows
                .retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
            let publication =
                AdmissionAuthorityPublicationV1::prepare(&source, now).map_err(debug)?;
            h.root
                .publish_runtime_readiness(&h.node, &publication)
                .await
                .map_err(debug)?;
            Some(
                publication
                    .changes()
                    .first()
                    .ok_or("runtime publication")?
                    .clone(),
            )
        }
        _ => {
            prepare_current_session(h).await?;
            None
        }
    };
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let world = deps.admitted.world_id;
    let channel = deps.admitted.channel_id;
    let (controller, activated_pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    let generation = controller.active().ok_or("active generation")?;
    let index = generation
        .native_gameplay()
        .and_then(|native| native.item_index())
        .ok_or("item index")?;
    let locker = "oteryn:item.tibia.i2854";
    let coin = "oteryn:item.tibia.i3031";
    let definition = |key: &str| index.definition_ref("Item", key, "definition-r1");
    let (bytes, mut pins) = bundle_with_item_ids(
        (
            locker,
            definition(locker).ok_or("locker definition")?.get() - 1,
        ),
        (coin, definition(coin).ok_or("coin definition")?.get() - 1),
    );
    let mut bundle = oteryn_world_bundle::bundle::read(&bytes).map_err(debug)?;
    let tile = bundle
        .sectors
        .iter_mut()
        .flat_map(|s| &mut s.tiles)
        .find(|tile| tile.x == 6)
        .ok_or("locker tile")?;
    tile.items.get_mut(1).ok_or("locker item")?.attrs.depot = Some(0);
    let bytes =
        oteryn_world_bundle::writer::write(&bundle.manifest, &bundle.sectors, &bundle.spawns)
            .map_err(debug)?;
    pins.digest = oteryn_world_bundle::bundle::read(&bytes)
        .map_err(debug)?
        .digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    let map_revision = crate::map::overlay::map_revision(&base);
    let map = boot(
        &bytes,
        &BootPins {
            map_revision: map_revision.clone(),
            bundle: pins,
            start: crate::map::overlay::TilePos {
                x: 7,
                y: 0,
                floor: -7,
            },
        },
        world,
        channel,
        |key| {
            Some(ItemDefinition {
                reference: definition(key)?,
                solid: Some(key == locker),
                blocks_projectile: false,
                pickupable: key == coin,
                door: false,
            })
        },
    )
    .map_err(debug)?;
    let frame = map.frame_binding_digest(world);
    let server = generation.identity().server_artifact_digest();
    let client = generation.identity().client_artifact_digest();
    let pin = ChannelContentPin::from_activation(
        world,
        1,
        server,
        client,
        frame,
        map.map_revision_digest(),
        (7, 0, 7),
    );
    let deps =
        Dependencies::with_content(pin, activated_pin.qualified_room().clone(), deps.spells)?;
    let cells = map
        .movement_cells(deps.room.movement_cells())
        .map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();

    // Admit the authored name through the same checked catalogue as a running World.
    sqlx::query(
        "INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) \
         VALUES(encode($1,'hex')::uuid,0,$2,$3,$2,$4,$5,'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp(123),'1970-01')",
    ).bind(world.as_bytes().as_slice()).bind(server.as_slice()).bind(&map_revision)
        .bind(client.as_slice()).bind(frame.as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,0)")
        .bind(world.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
    let catalogue = |houses| PublicHouseCatalogue {
        world,
        channel,
        generation: 1,
        reset_epoch: 0,
        map_revision: map_revision.clone(),
        houses: Some(houses),
    };
    let house = |key: &str, name: &str| PublicHouseMetadata {
        house_key: key.into(),
        name: name.into(),
        kind: "private_house".into(),
        town: "oteryn:content.area.city.thais".into(),
        size_sqm: 35,
        beds: 1,
        rent_gold: 100,
        content_digest: "01".repeat(32),
    };
    let mut houses = vec![house(HOUSE, HOUSE_NAME)];
    if matches!(case, Case::ClosingCatalogue) {
        houses.push(house(OTHER_HOUSE, "Old Shop Name"));
    }
    h.root
        .admit_world_house_properties(&authority, &h.node, catalogue(houses.clone()))
        .await
        .map_err(debug)?;
    seed_owner(h).await?;

    if matches!(case, Case::ClosingCatalogue) {
        seed_closure(h, false).await?;
        let before = house_name_and_revision(h, HOUSE).await?;
        let neighbor = house_name_and_revision(h, OTHER_HOUSE).await?;
        houses[0].name = "Frozen House Renamed".into();
        houses[1].name = "New Shop Name".into();
        h.root
            .admit_world_house_properties(&authority, &h.node, catalogue(houses))
            .await
            .map_err(|error| format!("refresh beside a closing house: {error:?}"))?;
        assert_eq!(house_name_and_revision(h, HOUSE).await?, before);
        assert_eq!(
            house_name_and_revision(h, OTHER_HOUSE).await?,
            ("New Shop Name".to_owned(), neighbor.1 + 1),
        );
        eprintln!("catalogue refresh preserved the closing owner's house and renamed its neighbor");
        return Ok(());
    }

    let legacy_claim = matches!(case, Case::RetrieveAll { with_legacy: true });
    let current_tick: Option<String> = if legacy_claim {
        Some(sqlx::query_scalar(
            "SELECT pg_get_functiondef('game_house_rent_tick(uuid,uuid,numeric,bytea)'::regprocedure)",
        ).fetch_one(&h.pool).await?)
    } else {
        None
    };
    if !matches!(case, Case::Fresh | Case::RetrieveAll { with_legacy: false }) {
        h.root
            .sync_public_house_catalogue(&authority, &h.node, catalogue(houses))
            .await
            .map_err(debug)?;
        rewind_rent_warning_schema(h).await?;
    }
    let overdue = matches!(case, Case::LegacyInscription | Case::RestoredInbox(_));
    if overdue {
        // Seed a third warning two days overdue. Using current property rent (changed
        // after the mint) or starting the deadline at upgrade would both read wrong.
        sqlx::query("UPDATE game_house_rent_state SET warnings=2, next_rent_at=statement_timestamp()-interval '2 days 1 second' WHERE house_key=$1")
            .bind(HOUSE).execute(&h.pool).await?;
    }
    if matches!(case, Case::RetrieveAll { .. }) {
        let privileges: (bool, bool, bool) = sqlx::query_as(
            "SELECT has_table_privilege('oteryn_game_runtime','game_house_rent_state','SELECT'),
                    has_table_privilege('oteryn_game_runtime','game_house_rent_state','INSERT'),
                    has_table_privilege('oteryn_game_runtime','game_house_rent_state','UPDATE')",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(
            privileges,
            (true, false, false),
            "the runtime reads state and writes through the fenced tick"
        );
    }
    let scope = RuntimeScopeRefV1::channel(world, channel);
    assert!(
        h.root
            .advance_house_rent(&authority, &h.node, scope, 1)
            .await?
    );
    if let Some(current_tick) = current_tick {
        assert_eq!(legacy_custody(h).await?.2, "house-rent-warning");
        apply_warning_migration(h).await?;
        let mut tx = h.pool.begin().await?;
        sqlx::query("DROP FUNCTION game_house_rent_tick(UUID,UUID,NUMERIC,BYTEA)")
            .execute(&mut *tx)
            .await?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(current_tick))
            .execute(&mut *tx)
            .await?;
        sqlx::raw_sql(
            "REVOKE ALL ON FUNCTION game_house_rent_tick(UUID,UUID,NUMERIC,BYTEA) FROM PUBLIC;
             GRANT EXECUTE ON FUNCTION game_house_rent_tick(UUID,UUID,NUMERIC,BYTEA) TO oteryn_game_runtime;",
        ).execute(&mut *tx).await?;
        // The next unpaid period is due while the historical letter is still in the Inbox.
        sqlx::query(
            "UPDATE game_house_properties
             SET paid_until=statement_timestamp()-interval '1 hour',revision=revision+1
             WHERE house_key=$1",
        )
        .bind(HOUSE)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE game_house_rent_state SET warnings=0,next_rent_at=statement_timestamp()
             WHERE house_key=$1",
        )
        .bind(HOUSE)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        assert!(
            h.root
                .advance_house_rent(&authority, &h.node, scope, 1)
                .await?
        );
    }
    if matches!(case, Case::RetrieveAll { .. }) {
        assert!(
            !h.root
                .advance_house_rent(&authority, &h.node, scope, 1)
                .await?
        );
    }
    let warning = if overdue { 3_i16 } else { 1 };
    let delivered: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_house_rent_inbox_letters r \
         JOIN game_item_character_inbox_locations i ON i.item_instance_id=r.letter_id \
           AND i.world_id=r.world_id AND i.character_id=r.owner_character_id \
         WHERE r.world_id=encode($1,'hex')::uuid AND r.house_key=$2 AND r.warning=$3)",
    )
    .bind(world.as_bytes().as_slice())
    .bind(HOUSE)
    .bind(warning)
    .fetch_one(&h.pool)
    .await?;
    assert!(
        delivered,
        "the tick delivered the warning to the owner's Inbox"
    );

    if matches!(case, Case::DetachedInbox) {
        let ended = sqlx::query(
            "UPDATE game_durability_reconnect_sessions
             SET session_state=3,current_transport_ref=NULL,prepared_attempt_ref=NULL
             WHERE game_session_id=encode($1,'hex')::uuid AND session_state IN (1,2)",
        )
        .bind(deps.admitted.game_session_id.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
        assert_eq!(
            ended.rows_affected(),
            1,
            "end the owner session before detaching custody"
        );
        seed_closure(h, true).await?;
        let before = legacy_custody(h).await?;
        assert_eq!(before.2, "house-rent-warning");
        apply_warning_migration(h).await?;
        assert_eq!(legacy_custody(h).await?, before);
        let texts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_text_revisions")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(texts, 0, "the upgrade must not write frozen text custody");
        eprintln!("warning upgrade preserved detached Inbox custody");
        return Ok(());
    }

    let days = if overdue {
        assert_eq!(legacy_custody(h).await?.2, "house-rent-warning");
        let texts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_texts")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(
            texts, 0,
            "the old tick minted a letter without an inscription"
        );
        sqlx::query(
            "UPDATE game_house_properties SET rent_gold=250,revision=revision+1 WHERE house_key=$1",
        )
        .bind(HOUSE)
        .execute(&h.pool)
        .await?;
        if let Some(runtime) = offline_runtime {
            seed_closure(h, true).await?;
            let before = legacy_custody(h).await?;
            apply_warning_migration(h).await?;
            assert_eq!(legacy_custody(h).await?, before);
            let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_texts")
                .fetch_one(&h.pool)
                .await?;
            assert_eq!(count, 0, "the warning was frozen during migration 3611");
            cancel_seeded_closure(h, &authority).await?;
            admit_restored_owner(h, runtime).await?;
        } else {
            apply_warning_migration(h).await?;
        }
        148
    } else {
        7
    };

    if matches!(case, Case::RetrieveAll { .. }) {
        super::item_look_fixtures::seed_main_backpack(h, &[]).await?;
    }
    let movement = if let Case::RestoredInbox(Some(movement)) = case {
        super::item_look_fixtures::seed_main_backpack(h, &[]).await?;
        Some(movement)
    } else {
        None
    };
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice()).bind(server.as_slice())
        .bind(client.as_slice()).bind(frame.as_slice()).execute(&h.pool).await?;
    let mut admitted = deps.admitted;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(admitted.game_session_id)
        .await?
        .0;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: 7,
                    y: 0,
                    floor: 7,
                },
            )
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                deps.actor,
                admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
    }
    deps.initialize(&owner).await;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence =
        Some(crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?);
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[
            4,
            6,
            12,
            14,
            18,
            37,
            62,
            115,
            153,
            499,
            inscription::CAPABILITY_ITEM_INSCRIPTION_READ_V1,
            tree::CAPABILITY_INBOX_CONTAINER_V1,
        ],
    )
    .ok_or("Inbox and inscription capabilities")?;
    let expected = warning_copy(days);
    if let Case::RetrieveAll { with_legacy } = case {
        return retrieve_all_warnings(h, &owner, admitted, &expected, with_legacy).await;
    }
    read_inbox_letter(&owner, admitted, &expected, movement.map(|m| (m, &h.pool))).await?;
    eprintln!("house rent warning opened through the Inbox and inscription commands");
    Ok(())
}

fn warning_copy(days: usize) -> String {
    format!(
        "Warning! \nThe monthly rent of 100 gold for your house \"{HOUSE_NAME}\" is payable. Have it within {days} days or you will lose this house."
    )
}

async fn retrieve_all_warnings(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    expected: &str,
    with_legacy: bool,
) -> TestResult {
    let letters: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT uuid_send(letter_id) FROM game_house_rent_inbox_letters
         WHERE house_key=$1 ORDER BY delivered_at,letter_id",
    )
    .bind(HOUSE)
    .fetch_all(&h.pool)
    .await?;
    let count = if with_legacy { 2 } else { 1 };
    assert_eq!(letters.len(), count, "each due period issued one warning");
    for letter in &letters {
        let item = ItemKey::Instance(letter.as_slice().try_into()?);
        assert_eq!(
            owner
                .item_inscription_read(admitted, Some(item), false)
                .await,
            None
        );
    }
    let payload = depot::encode_request(depot::Request::Retrieve {
        client_id: 3506,
        all: true,
    })
    .map_err(debug)?;
    let command = admitted.continuity.next_command_id;
    let (status, result) = super::guild_wire_fixtures::exchange(
        owner,
        &mut admitted,
        command,
        depot::COMMAND_TYPE_DEPOT_SEARCH,
        &payload,
    )
    .await?;
    assert_eq!(status, CommandStatus::Accepted);
    let reply = depot::decode_reply(&result).map_err(debug)?;
    assert_eq!(
        (reply.outcome, reply.retrieved),
        (depot::Outcome::Retrieved, u32::try_from(count)?)
    );
    for (index, letter) in letters.iter().enumerate() {
        let item = ItemKey::Instance(letter.as_slice().try_into()?);
        let bytes = owner
            .item_inscription_read(admitted, Some(item), false)
            .await
            .ok_or("claimed warning inscription")?;
        let reply = inscription::LegacyReply::decode(&bytes).ok_or("warning inscription reply")?;
        let copy = if with_legacy && index == 0 {
            // The historical first warning used the monthly rent cycle.
            warning_copy(210)
        } else {
            expected.to_owned()
        };
        assert_eq!(
            reply,
            inscription::LegacyReply {
                text: copy,
                max_length: 1_999,
                writable: false
            }
        );
    }
    eprintln!("PG_MARKER retrieved and read {count} rent warning letters");
    Ok(())
}

async fn seed_owner(h: &Harness) -> TestResult {
    // Only ownership and the already-due cycle are fixtures. The actual tick mints and delivers.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "WITH owned AS (UPDATE game_house_properties p SET state=3, owner_character_id=r.character_id, \
          owner_account_id=r.account_id, ownership_generation=2, revision=revision+1, \
          acquisition_receipt_ref=game_character_uuid_v7(), paid_until=statement_timestamp()-interval '1 second' \
          FROM game_character_roots r WHERE r.character_id=encode($2,'hex')::uuid AND r.world_id=p.world_id \
          AND p.house_key=$1 RETURNING p.*), \
         ownership AS (UPDATE game_house_ownership o SET owner_character_id=p.owner_character_id, \
          ownership_revision=p.ownership_generation, acquisition_receipt_ref=p.acquisition_receipt_ref \
          FROM owned p WHERE o.world_id=p.world_id AND o.house_key=p.house_key), \
         slot AS (INSERT INTO game_account_housing_slots(account_id,world_id,house_key) \
          SELECT owner_account_id,world_id,house_key FROM owned) \
         INSERT INTO game_house_rent_state(world_id,house_key,warnings,next_rent_at) \
         SELECT world_id,house_key,0,paid_until FROM owned",
    ).bind(HOUSE).bind(id(41).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn house_name_and_revision(h: &Harness, house: &str) -> TestResult<(String, i64)> {
    Ok(sqlx::query_as(
        "SELECT display_name, revision::bigint FROM game_house_properties WHERE house_key=$1",
    )
    .bind(house)
    .fetch_one(&h.pool)
    .await?)
}

async fn seed_closure(h: &Harness, detached: bool) -> TestResult {
    sqlx::query(
        "WITH closed AS (
             INSERT INTO game_account_closures(account_id,termination_id,close_operation_id,lifecycle_generation,
                 close_generation,state,recovery_generation,closed_at,manifest,manifest_count)
             SELECT account_id,game_character_uuid_v7(),game_character_uuid_v7(),1,1,
                 CASE WHEN $2 THEN 'CLOSED_DETACHED' ELSE 'CLOSING' END,1,game_account_closure_now(),
                 convert_to(jsonb_build_array(jsonb_build_object('character_id',character_id,
                     'disposition','PRESERVED_PRIVATE'))::text,'UTF8'),1
             FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid
             RETURNING account_id,close_operation_id
         )
         INSERT INTO game_account_closure_members(close_operation_id,character_id,account_id,root_revision,step,
             custody_sha256,verified_recovery_generation)
         SELECT c.close_operation_id,r.character_id,c.account_id,r.character_revision,CASE WHEN $2 THEN 1 ELSE 0 END,
             CASE WHEN $2 THEN game_account_closure_custody_hash(r.character_id) END,CASE WHEN $2 THEN 1 END
         FROM closed c JOIN game_character_roots r USING(account_id)
         WHERE r.character_id=encode($1,'hex')::uuid",
    ).bind(id(41).as_slice()).bind(detached).execute(&h.pool).await?;
    let state: (bool, bool) = sqlx::query_as(
        "SELECT game_account_closure_closed(account_id),game_account_closure_detached(character_id)
         FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(state, (true, detached));
    Ok(())
}

async fn cancel_seeded_closure(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
) -> TestResult {
    // The Resolution command also validates the retained original Close job.
    let (account, termination, close_operation, scheduled_for): (String, String, String, i64) =
        sqlx::query_as(
            "WITH closed AS (SELECT * FROM game_account_closures), job AS (
                 INSERT INTO game_account_closure_jobs(operation_id,command,command_binding,intent,account_id,
                     termination_id,lifecycle_generation,source_revision,recovery_generation,scheduled_for_source,created_at)
                 SELECT close_operation_id,'CloseAccount',decode(repeat('00',33),'hex'),convert_to('{}','UTF8'),
                     account_id,termination_id,close_generation,1,recovery_generation,closed_at,closed_at FROM closed
             )
             SELECT account_id::text,termination_id::text,close_operation_id::text,closed_at FROM closed",
        ).fetch_one(&h.pool).await?;
    let provenance = FreshStoreProvenance {
        namespace: "closure-rent-warning".into(),
        authorization: "test-owner".into(),
        source_authority: "platform".into(),
        initialized_at: 10,
    };
    let descriptor = DescriptorRegistration {
        revision: 1,
        facts: vec![1],
        installed_at: 10,
    };
    assert!(
        h.root
            .record_native_source_descriptor_issuance(
                "platform",
                descriptor.clone(),
                Some(provenance.clone()),
            )
            .await
            .map_err(debug)?
    );
    h.root
        .initialize_native_admission_source(&h.node, provenance, descriptor)
        .await
        .map_err(debug)?;
    let now: i64 = sqlx::query_scalar("SELECT game_account_closure_now()")
        .fetch_one(&h.pool)
        .await?;
    let facts = format!(
        r#"{{"version":1,"operation":"ReadAccountSecurityV1","result":"observed","source_authority":"platform","source_revision":"1","decision_identity":"1","source_observed_at":"{now}","clock_uncertainty_seconds":"0","account_id":"{account}","purpose":"platform_security","scope":"fresh_admission","allowed":true,"minimum_valid_generation":"1"}}"#
    );
    h.root
        .accept_native_source_observation(
            &h.node,
            SourceObservation {
                source_authority: "platform".into(),
                operation: NativeSourceOperation::ReadAccountSecurityV1,
                subject: NativeSourceSubject::account_security(&account).map_err(debug)?,
                source_revision: 1,
                decision_identity: "1".into(),
                observed_at: now,
                semantic_facts: facts.into_bytes(),
            },
        )
        .await
        .map_err(debug)?;
    let cancel = Intent {
        contract_version: 2,
        command: "ResolveAccountClosure".into(),
        variant: "PLATFORM_ACCOUNT_CLOSE_RESOLUTION".into(),
        issuer_authority: "OTERYN_PLATFORM_CHARACTER_AUTHORITY".into(),
        issuer_decision_id: crate::gameplay_transport::canonical_uuid(&id(182)),
        source_revision: "2".into(),
        operation_id: crate::gameplay_transport::canonical_uuid(&id(183)),
        account_id: account,
        termination_id: termination,
        lifecycle_generation: "2".into(),
        expected_recovery_generation: "1".into(),
        close_operation_id: Some(close_operation),
        decision: Some("CANCEL".into()),
        scheduled_for: scheduled_for.to_string(),
        issued_at_source: (now - 1).to_string(),
        expires_at_source: (now + 120).to_string(),
        audience: "OTERYN_GAME_CHARACTER_AUTHORITY".into(),
    };
    let raw = serde_json::to_vec(&cancel)?;
    let source = "oteryn:character-authority:primary";
    let request = LifecycleRequest::from_intent(source, &raw, 1)?;
    let observation = LifecycleObservation {
        contract_version: 2,
        operation: "ReadAccountClosureLifecycleV1".into(),
        source_authority: cancel.issuer_authority.clone(),
        account_id: cancel.account_id.clone(),
        termination_id: cancel.termination_id.clone(),
        lifecycle_generation: cancel.lifecycle_generation.clone(),
        source_revision: cancel.source_revision.clone(),
        phase: "CANCEL".into(),
        financial_obligations_clear: true,
        recovery_generation: "1".into(),
        observed_at: now.to_string(),
        valid_until: (now + 5).to_string(),
    };
    h.root
        .observe_account_closure_lifecycle(
            authority,
            &h.node,
            &request,
            &serde_json::to_vec(&observation)?,
        )
        .await
        .map_err(debug)?;
    let config = Config::default();
    let decide = async || {
        h.root
            .decide_character_command_configured(
                authority,
                &h.node,
                source,
                (&cancel.command, &cancel.operation_id),
                Input::Intent(&raw),
                &config,
            )
            .await
    };
    assert_eq!(decide().await, Decision::Transient);
    let restored = decide().await;
    assert!(
        matches!(restored, Decision::Publish {ref result_code, ..} if result_code == "CHAR_CMD_OK"),
        "{restored:?}"
    );
    let detached: bool =
        sqlx::query_scalar("SELECT game_account_closure_detached(encode($1,'hex')::uuid)")
            .bind(id(41).as_slice())
            .fetch_one(&h.pool)
            .await?;
    assert!(!detached, "the cancellation reattached character custody");
    Ok(())
}

async fn admit_restored_owner(
    h: &Harness,
    published_runtime: AdmissionAuthorityPublicationChangeV1,
) -> TestResult {
    let now = sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
        .fetch_one(&h.pool)
        .await?;
    let mut source = super::fresh_fixture::fresh::Source::appearance_observer(
        now,
        crate::gameplay_transport::canonical_uuid(&id(40)),
        crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
    )?;
    let runtime = source
        .rows
        .iter_mut()
        .find(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)))
        .ok_or("runtime observation")?;
    // Keep the original runtime proof while refreshing the Platform evidence.
    *runtime = published_runtime;
    let request = source.request()?;
    source
        .rows
        .retain(|row| !matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
    let publication = AdmissionAuthorityPublicationV1::prepare(&source, now).map_err(debug)?;
    AdmissionGuardStore::from_root(h.root.clone())
        .publish(&publication)
        .await?;
    let outcome = FreshAdmissionStore::from_root(h.root.clone())
        .commit(&request)
        .await?;
    assert!(
        matches!(outcome, FreshAdmissionDurableOutcomeV1::Committed(_)),
        "{outcome:?}"
    );
    Ok(())
}

async fn rewind_rent_warning_schema(h: &Harness) -> TestResult {
    // The fixture starts fully migrated. Restore exactly the old tick and
    // remove the new property column before minting the legacy letter.
    let old = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../apps/game-server/migrations/0941_house_rent_parity.sql"
    ));
    let start = old
        .find("CREATE OR REPLACE FUNCTION game_house_rent_tick")
        .ok_or("old rent tick")?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("ALTER TABLE game_house_properties DROP COLUMN display_name")
        .execute(&mut *tx)
        .await?;
    sqlx::query("DROP FUNCTION game_house_rent_tick(UUID,UUID,NUMERIC,BYTEA)")
        .execute(&mut *tx)
        .await?;
    sqlx::raw_sql(&old[start..]).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn apply_warning_migration(h: &Harness) -> TestResult {
    let migration = GAME_MIGRATOR
        .iter()
        .find(|m| m.version == 3611)
        .ok_or("rent warning migration 3611")?;
    let mut tx = h.pool.begin().await?;
    sqlx::raw_sql(migration.sql.clone())
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

async fn legacy_custody(h: &Harness) -> TestResult<(String, String, String)> {
    Ok(sqlx::query_as(
        "SELECT i.item_instance_id::text,to_jsonb(l)::text,i.definition_revision_ref
         FROM game_house_rent_inbox_letters r JOIN game_item_instances i ON i.item_instance_id=r.letter_id
         JOIN game_item_character_inbox_locations l USING(item_instance_id)
         WHERE r.house_key=$1",
    ).bind(HOUSE).fetch_one(&h.pool).await?)
}

async fn read_inbox_letter(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    expected: &str,
    movement: Option<(WarningMove, &sqlx::PgPool)>,
) -> TestResult {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        serve_admitted(
            &mut server,
            admitted,
            owner,
            LivenessPolicy {
                interval: Duration::from_secs(60),
                missed_limit: 3,
            },
        )
        .await;
        drop(server);
    };
    let driving = async move {
        while decode_wire_envelope(&read_frame(&mut client).await?)
            .map_err(debug)?
            .message_type()
            != MessageType::SnapshotCommit
        {}
        let id = admitted.continuity.next_command_id;
        let opened = command(
            &mut client,
            admitted,
            id,
            tree::COMMAND_TYPE_INBOX_CONTAINER_OPEN,
            &[],
        )
        .await?;
        assert_eq!(
            tree::decode_container_view_result(&opened).map_err(debug)?,
            tree::ContainerViewOutcome::Opened
        );
        let handle = loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() != MessageType::StateDelta {
                continue;
            }
            let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
            if delta.domain_id == tree::STATE_DOMAIN_CONTAINER_VIEWS {
                let views = tree::decode_container_views_with_appearances(
                    delta.payload,
                    false,
                    false,
                    true,
                )
                .map_err(debug)?;
                let inbox = views.views.first().ok_or("Inbox projection")?;
                assert_eq!(inbox.entries.len(), 1, "the warning is the only Inbox item");
                assert_eq!(inbox.entries[0].appearance_id, 3506);
                break inbox.entries[0].handle;
            }
        };
        let read = inscription::Request {
            item_handle: handle.get(),
        }
        .encode()
        .ok_or("read letter request")?;
        let response = command(
            &mut client,
            admitted,
            id + 1,
            inscription::COMMAND_TYPE_ITEM_INSCRIPTION_READ,
            &read,
        )
        .await?;
        let letter =
            inscription::LegacyReply::decode(&response).ok_or("rent warning inscription")?;
        assert_eq!(letter.text, expected);
        assert!(!letter.writable);
        if let Some((movement, pool)) = movement {
            let (item, revision, definition, stored_text): (Vec<u8>, i64, String, Option<String>) =
                sqlx::query_as(
                    "SELECT uuid_send(i.item_instance_id),i.state_revision::bigint,i.definition_revision_ref,t.text
                     FROM game_house_rent_inbox_letters r JOIN game_item_instances i ON i.item_instance_id=r.letter_id
                     LEFT JOIN game_item_texts t USING(item_instance_id) WHERE r.house_key=$1",
                )
                .bind(HOUSE)
                .fetch_one(pool)
                .await?;
            match movement {
                WarningMove::InboxWithdrawal => {
                    let payload = items::encode_item_move_intent(&items::ItemMoveIntent {
                        source: handle,
                        destination: items::ItemMoveDestination::MainBackpack,
                    })
                    .map_err(debug)?;
                    let reply = command(
                        &mut client,
                        admitted,
                        id + 2,
                        items::COMMAND_TYPE_ITEM_MOVE_INTENT,
                        &payload,
                    )
                    .await?;
                    assert_eq!(
                        items::decode_item_move_result(&reply).map_err(debug)?,
                        items::ItemMoveOutcome::Moved
                    );
                }
                WarningMove::DepotRetrieve => {
                    let payload = depot::encode_request(depot::Request::Retrieve {
                        client_id: 3506,
                        all: true,
                    })
                    .map_err(debug)?;
                    let reply = command(
                        &mut client,
                        admitted,
                        id + 2,
                        depot::COMMAND_TYPE_DEPOT_SEARCH,
                        &payload,
                    )
                    .await?;
                    let reply = depot::decode_reply(&reply).map_err(debug)?;
                    assert_eq!(
                        (reply.outcome, reply.retrieved),
                        (depot::Outcome::Retrieved, 1)
                    );
                }
            }
            assert_eq!(
                definition, "definition-r1",
                "reattach persisted the definition before the move"
            );
            assert_eq!(
                stored_text.as_deref(),
                Some(expected),
                "reattach persisted the inscription before the move"
            );
            let moved_revision: i64 = sqlx::query_scalar(
                "SELECT i.state_revision::bigint FROM game_item_instances i
                 JOIN game_item_container_entries e USING(item_instance_id,world_id)
                 JOIN game_item_container_slots b ON b.item_instance_id=e.parent_item_instance_id
                   AND b.character_id=e.character_id AND b.world_id=e.world_id
                 WHERE i.item_instance_id=encode($1,'hex')::uuid AND b.character_id=encode($2,'hex')::uuid",
            )
            .bind(&item)
            .bind(super::fixture::id(41).as_slice())
            .fetch_one(pool)
            .await?;
            assert!(
                moved_revision > revision,
                "backpack custody advances the item revision"
            );
            sqlx::query("UPDATE game_house_properties SET display_name='Renamed House',revision=revision+1 WHERE house_key=$1")
                .bind(HOUSE)
                .execute(pool)
                .await?;
            // Wait for the refreshed inventory and use its new carried handle.
            let carried_handle = loop {
                let frame = read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() != MessageType::StateDelta {
                    continue;
                }
                let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                if delta.domain_id == items::STATE_DOMAIN_CHARACTER_INVENTORY {
                    let inventory = items::decode_character_inventory_with_appearances(
                        delta.payload,
                        true,
                        true,
                    )
                    .map_err(debug)?;
                    if let Some(entry) = inventory
                        .entries
                        .iter()
                        .find(|entry| entry.appearance_id == 3506)
                    {
                        break entry.handle;
                    }
                }
            };
            let read = inscription::Request {
                item_handle: carried_handle.get(),
            }
            .encode()
            .ok_or("read carried letter request")?;
            let response = command(
                &mut client,
                admitted,
                id + 3,
                inscription::COMMAND_TYPE_ITEM_INSCRIPTION_READ,
                &read,
            )
            .await?;
            let carried =
                inscription::LegacyReply::decode(&response).ok_or("carried warning text")?;
            assert_eq!(carried.text, letter.text);
            assert!(!carried.writable);
        }
        client.shutdown().await?;
        Ok(())
    };
    // Dropping the driving future also closes the client if an assertion fails.
    let ((), result) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::join!(serving, driving)
    })
    .await?;
    result
}

async fn command(
    client: &mut DuplexStream,
    admitted: AdmittedSession,
    id: u64,
    kind: u32,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    let frame = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id: id,
            command_type: kind,
            payload,
        },
    )
    .map_err(debug)?;
    write_frame(client, &frame).await?;
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(result.command_id, id);
            assert_eq!(
                result.status,
                CommandStatus::Accepted,
                "command type {kind}"
            );
            return Ok(result.payload.to_vec());
        }
    }
}
