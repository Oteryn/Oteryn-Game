//! The registered Spite fire on anchors its own earlier owner or other items hold.
use super::fixture::{Harness, debug, run};
use super::srx3_activity_source_fixture::prepare_player;
use super::{TestResult, reset};
use crate::durability::{DurabilityError, ground_cell_limit::GROUND_CELL_ROOT_LIMIT};
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::{ComposedFreshAdmission, source_death::KillDrainError};

const FIRE: &str = "oteryn:item.tibia.i33877";
const FILLER: &str = "oteryn:item.tibia.i3031";
const ANCHORS: [(i32, i32); 4] = [
    (33743, 31628),
    (33736, 31632),
    (33750, 31632),
    (33742, 31637),
];
const INTERVAL_US: u64 = 14_000_000;
const EXPIRY_US: u64 = 5_000_000;

#[derive(Clone, Copy)]
enum Anchors {
    /// Every anchor keeps a fire of an earlier Channel generation, left by a stop
    /// inside the five seconds before its in-memory expiry.
    Leftover,
    /// Every anchor holds its full 64 current items.
    Full,
}

/// The committed placement of one real fire, reused for the other anchors.
struct LiveFire {
    item: String,
    floor: Vec<u8>,
    map_revision: String,
    content_revision: String,
    placement_context: Vec<u8>,
}

impl LiveFire {
    async fn read(h: &Harness) -> TestResult<Self> {
        let (item, position, map_revision, content_revision, placement_context): (
            String,
            Vec<u8>,
            String,
            String,
            Vec<u8>,
        ) = sqlx::query_as(
            "SELECT g.item_instance_id::text,g.spatial_position,g.map_revision,g.content_revision,
                    g.native_room_placement_context
             FROM game_item_ground_locations g
             JOIN game_item_instances i USING(item_instance_id,world_id)
             WHERE i.definition_production_key=$1 AND i.lifecycle=1",
        )
        .bind(FIRE)
        .fetch_one(&h.pool)
        .await?;
        let live = Self {
            item,
            floor: position.get(8..).ok_or("fire floor bytes")?.to_vec(),
            map_revision,
            content_revision,
            placement_context,
        };
        assert!(
            ANCHORS.iter().any(|anchor| live.cell(*anchor) == position),
            "the committed fire stands on one registered anchor: {position:?}"
        );
        Ok(live)
    }

    fn cell(&self, (x, y): (i32, i32)) -> Vec<u8> {
        let mut cell = x.to_be_bytes().to_vec();
        cell.extend_from_slice(&y.to_be_bytes());
        cell.extend_from_slice(&self.floor);
        cell
    }
}

#[test]
fn spite_global_leftover_fire_of_an_earlier_generation_does_not_stop_the_event_postgres()
-> TestResult {
    spite_global_case("spite_leftover", Anchors::Leftover)
}

#[test]
fn spite_global_full_anchor_ends_only_its_own_occurrence_postgres() -> TestResult {
    spite_global_case("spite_full", Anchors::Full)
}

fn spite_global_case(name: &'static str, anchors: Anchors) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        run(async move |admin| {
            reset();
            let scene =
                super::srx3_soul_war_world_fixture_fixtures::source_world(MovementLocalPosition {
                    x: 33742,
                    y: 31639,
                    floor: 14,
                })?;
            let h = Harness::create_with_admission_seed(admin, name, false, false).await?;
            super::kill_reward_e2e_fixtures::scenario_thread::with_fixture(h, async |h| {
                let deps = scene.dependencies()?;
                let evidence = super::house_transfer_fixtures::RecoverySource::start(h).await?;
                super::house_transfer_fixtures::prepare_owned_session(h).await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                let mut owner = deps.owner(h, &authority);
                owner.evidence = &evidence.evidence;
                owner.active_generation = scene.controller.active();
                owner.rooms =
                    crate::gameplay_transport::SeamRooms::new(Some(&scene.room), Some(&scene.room));
                super::boss_activity_fixtures::issue_content_and_reset(h, &scene.pin).await?;
                let mut admitted = deps.admitted;
                prepare_player(h, &owner, &mut admitted, 500).await?;
                let registered = owner.owner_now().get();
                assert!(
                    owner
                        .register_world_spite_global(registered)
                        .await
                        .map_err(debug)?
                );
                let permit = owner
                    .optional_spell_lane_permit()
                    .await
                    .ok_or("Global spell lane")?;

                let first = registered + INTERVAL_US;
                assert!(drive(&owner, &permit, first).await?);
                assert_eq!(committed(h).await?, (1, 0));
                let live = LiveFire::read(h).await?;
                match anchors {
                    Anchors::Leftover => {
                        plant_leftovers(h, &live).await?;
                        let planted = leftovers(h).await?;
                        assert_eq!(planted.len(), ANCHORS.len());

                        // The expiry must take the live fire, never a leftover beside it.
                        assert!(drive(&owner, &permit, first + EXPIRY_US).await?);
                        assert_eq!(committed(h).await?, (1, 1));
                        assert_eq!(leftovers(h).await?, planted);

                        // Whichever anchor is drawn next holds a leftover.
                        let second = first + INTERVAL_US;
                        assert!(drive(&owner, &permit, second).await?);
                        assert_eq!(committed(h).await?, (2, 1));
                        assert!(drive(&owner, &permit, second).await?);
                        assert_eq!(committed(h).await?, (2, 1), "one fire per occurrence");
                        assert!(drive(&owner, &permit, second + EXPIRY_US).await?);
                        assert!(drive(&owner, &permit, second + EXPIRY_US).await?);
                        assert_eq!(committed(h).await?, (2, 2), "one expiry per fire");
                        assert_eq!(leftovers(h).await?, planted);
                    }
                    Anchors::Full => {
                        assert!(drive(&owner, &permit, first + EXPIRY_US).await?);
                        assert_eq!(committed(h).await?, (1, 1));
                        fill_anchors(h, &live).await?;

                        let refused = first + INTERVAL_US;
                        let result = owner.drive_spite_global_due(&permit, refused).await;
                        assert!(
                            matches!(
                                result,
                                Err(KillDrainError::Unavailable(DurabilityError::CommitRejected))
                            ),
                            "a full tile is a definite refusal, got {result:?}"
                        );
                        assert_eq!(committed(h).await?, (1, 1), "the refusal left no receipt");
                        assert_eq!(next_due(&owner)?, refused + INTERVAL_US);
                        assert!(
                            drive(&owner, &permit, refused).await?,
                            "the ended occurrence does not run again"
                        );
                        assert_eq!(committed(h).await?, (1, 1));

                        clear_anchors(h).await?;
                        let next = refused + INTERVAL_US;
                        assert!(drive(&owner, &permit, next).await?);
                        assert_eq!(committed(h).await?, (2, 1), "the next interval commits");
                        assert_eq!(next_due(&owner)?, next + EXPIRY_US);
                    }
                }
                Ok(())
            })
            .await
        })
    })
}

async fn drive(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    now_us: u64,
) -> TestResult<bool> {
    Ok(owner
        .drive_spite_global_due(permit, now_us)
        .await
        .map_err(debug)?)
}

fn next_due(owner: &ComposedFreshAdmission<'_, '_, '_>) -> TestResult<u64> {
    let states = owner.states.spell_states.try_lock().map_err(debug)?;
    Ok(states
        .spite_global
        .next_due_us()
        .ok_or("registered Spite clock")?)
}

/// Committed creates and expiries that each changed exactly one Item.
async fn committed(h: &Harness) -> TestResult<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT count(*) FILTER (WHERE creature_occurrence LIKE '%:create'),
                count(*) FILTER (WHERE creature_occurrence LIKE '%:expire')
         FROM game_spell_item_receipts WHERE cause_kind=4 AND operation_count=1",
    )
    .fetch_one(&h.pool)
    .await?)
}

async fn leftovers(h: &Harness) -> TestResult<Vec<(String, Vec<u8>, String)>> {
    Ok(sqlx::query_as(
        "SELECT g.item_instance_id::text,g.spatial_position,i.state_revision::text
         FROM game_item_ground_locations g
         JOIN game_item_instances i USING(item_instance_id,world_id)
         WHERE g.runtime_scope_ownership_generation=0 AND i.lifecycle=1
         ORDER BY g.stack_ordinal",
    )
    .fetch_all(&h.pool)
    .await?)
}

/// Copies the committed fire with its mint line to all four anchors under an earlier
/// generation. The fixture Channel is at generation 1, the lowest the schema admits, so
/// this disposable database drops that one lower bound.
async fn plant_leftovers(h: &Harness, live: &LiveFire) -> TestResult {
    sqlx::query(
        "DO $$ DECLARE bound record; BEGIN
           FOR bound IN SELECT conname FROM pg_constraint
             WHERE conrelid='game_item_ground_locations'::regclass AND contype='c'
               AND pg_get_constraintdef(oid) LIKE '%runtime_scope_ownership_generation%'
           LOOP
             EXECUTE format('ALTER TABLE game_item_ground_locations DROP CONSTRAINT %I',bound.conname);
           END LOOP;
         END $$",
    )
    .execute(&h.pool)
    .await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    for (ordinal, anchor) in (2_i32..).zip(ANCHORS) {
        let stale: String = sqlx::query_scalar("SELECT game_character_uuid_v7()::text")
            .fetch_one(&mut *tx)
            .await?;
        let item = sqlx::query(
            "INSERT INTO game_item_instances
             SELECT (jsonb_populate_record(i,jsonb_build_object('item_instance_id',$2::text))).*
             FROM game_item_instances i WHERE i.item_instance_id=$1::uuid",
        )
        .bind(&live.item)
        .bind(&stale)
        .execute(&mut *tx)
        .await?;
        let line = sqlx::query(
            r"INSERT INTO game_spell_item_lines
             SELECT (jsonb_populate_record(l,jsonb_build_object('item_instance_id',$2::text,
                'ordinal',$3::integer,'spatial_position','\x'||encode($4::bytea,'hex')))).*
             FROM game_spell_item_lines l
             WHERE l.item_instance_id=$1::uuid AND l.operation_kind=1",
        )
        .bind(&live.item)
        .bind(&stale)
        .bind(ordinal)
        .bind(live.cell(anchor))
        .execute(&mut *tx)
        .await?;
        let ground = sqlx::query(
            r"INSERT INTO game_item_ground_locations
             SELECT (jsonb_populate_record(g,jsonb_build_object('item_instance_id',$2::text,
                'runtime_scope_ownership_generation',0,
                'stack_ordinal',nextval('game_item_ground_stack_ordinal_seq'),
                'spatial_position','\x'||encode($3::bytea,'hex')))).*
             FROM game_item_ground_locations g WHERE g.item_instance_id=$1::uuid",
        )
        .bind(&live.item)
        .bind(&stale)
        .bind(live.cell(anchor))
        .execute(&mut *tx)
        .await?;
        assert_eq!(
            [
                item.rows_affected(),
                line.rows_affected(),
                ground.rows_affected()
            ],
            [1; 3]
        );
    }
    tx.commit().await?;
    Ok(())
}

/// Fills every anchor with current ordinary items up to the 64-item tile limit.
async fn fill_anchors(h: &Harness, live: &LiveFire) -> TestResult {
    let scope = super::fixture::fence(1)?.runtime_scope;
    let world = scope.world_id();
    let channel = scope.channel_id().ok_or("fixture Channel")?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    for anchor in ANCHORS {
        sqlx::query(
            "WITH roots AS (
                INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,
                    definition_production_key,definition_revision_ref,quantity,lifecycle,
                    minted_transaction_id)
                SELECT game_character_uuid_v7(),encode($1,'hex')::uuid,'Item',$2,'definition-r1',
                    1,1,game_character_uuid_v7()
                FROM generate_series(1,$3) RETURNING item_instance_id,world_id
             ) INSERT INTO game_item_ground_locations(item_instance_id,world_id,channel_id,
                    runtime_scope_ownership_generation,spatial_position,corpse_ref,map_revision,
                    content_revision,native_room_placement_context,stack_ordinal)
               SELECT item_instance_id,world_id,encode($4,'hex')::uuid,1,$5,
                    convert_to('fixture','UTF8'),$6,$7,$8,
                    nextval('game_item_ground_stack_ordinal_seq') FROM roots",
        )
        .bind(world.as_bytes().as_slice())
        .bind(FILLER)
        .bind(i32::try_from(GROUND_CELL_ROOT_LIMIT)?)
        .bind(channel.as_bytes().as_slice())
        .bind(live.cell(anchor))
        .bind(&live.map_revision)
        .bind(&live.content_revision)
        .bind(&live.placement_context)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn clear_anchors(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    let cleared = sqlx::query(
        "DELETE FROM game_item_ground_locations g USING game_item_instances i
         WHERE i.item_instance_id=g.item_instance_id AND i.definition_production_key=$1",
    )
    .bind(FILLER)
    .execute(&mut *tx)
    .await?;
    assert_eq!(
        cleared.rows_affected(),
        u64::try_from(ANCHORS.len() * GROUND_CELL_ROOT_LIMIT)?
    );
    sqlx::query("DELETE FROM game_item_instances WHERE definition_production_key=$1")
        .bind(FILLER)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}
