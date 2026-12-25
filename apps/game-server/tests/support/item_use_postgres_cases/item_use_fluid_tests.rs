use super::*;
use crate::durability::item_use::fluid::{
    ItemFluidChange, ItemFluidOutcome, ItemFluidRequest, ItemFluidSplash,
};
use crate::foundation::RuntimeScopeRefV1;

// I10a (migration 0560): a carried vial is filled and emptied through `commit_item_fluid` under
// the Character's item fence. Only setup bypasses guards.
const VIAL: u8 = 140;
const LOOSE_VIAL: u8 = 210;
const CUP: u8 = 220;
// Crystal 201189f8 `data/items/items.xml`: 2874 "vial", a fluid container.
const VIAL_KEY: &str = "oteryn:item.tibia.i2874";
// Crystal `fluids.lua`: sub-type 7 is mana fluid (`addMana(math.random(50, 150))`).
const MANA: u8 = 7;

fn change(item: u8, before: u8, after: u8) -> ItemFluidChange {
    ItemFluidChange {
        item_instance_id: id(item),
        definition: definition(VIAL_KEY),
        fluid_before: before,
        fluid_after: after,
    }
}

fn fluid(command: u64, tx: u8, item: u8, before: u8, after: u8) -> ItemFluidRequest {
    ItemFluidRequest {
        command_id: command,
        transaction_id: id(tx),
        change: change(item, before, after),
        other: None,
    }
}

impl Use {
    async fn splash_fluid(
        &self,
        request: &ItemFluidRequest,
        splash: ItemFluidSplash,
    ) -> Result<ItemFluidOutcome, ItemUseError> {
        let seal = self
            .harness
            .recovery
            .seal_current()
            .map_err(|_| ItemUseError::AuthorityRejected)?;
        let authority = self
            .harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(|_| ItemUseError::AuthorityRejected)?;
        self.harness
            .root
            .commit_item_fluid_at(
                &authority,
                &self.harness.node,
                item_fence().map_err(|_| ItemUseError::InvalidInput)?,
                request.clone(),
                Some(splash),
            )
            .await
    }
    async fn change_fluid_under(
        &self,
        fence: CurrentCharacterItemFence,
        request: &ItemFluidRequest,
    ) -> Result<ItemFluidOutcome, ItemUseError> {
        let seal = self
            .harness
            .recovery
            .seal_current()
            .map_err(|_| ItemUseError::AuthorityRejected)?;
        let authority = self
            .harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(|_| ItemUseError::AuthorityRejected)?;
        self.harness
            .root
            .commit_item_fluid(&authority, &self.harness.node, fence, request.clone())
            .await
    }

    async fn change_fluid(
        &self,
        request: &ItemFluidRequest,
    ) -> Result<ItemFluidOutcome, ItemUseError> {
        let fence = item_fence().map_err(|_| ItemUseError::InvalidInput)?;
        self.change_fluid_under(fence, request).await
    }

    /// The fluids the Character's backpack read shows (domain 9's sub-types).
    async fn shown_fluids(&self) -> TestResult<std::collections::BTreeMap<[u8; 16], u8>> {
        let seal = self.harness.recovery.seal_current().map_err(debug)?;
        let authority = self
            .harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let backpack = self
            .harness
            .root
            .read_character_backpack(&authority, item_fence().map_err(debug)?.character_id)
            .await
            .map_err(debug)?
            .ok_or("no backpack")?;
        Ok(backpack.fluids)
    }

    async fn fluid_of(&self, seed: u8) -> TestResult<Option<i16>> {
        Ok(sqlx::query_scalar(
            "SELECT fluid_subtype FROM game_item_fluid_states \
              WHERE item_instance_id = encode($1,'hex')::uuid",
        )
        .bind(id(seed).as_slice())
        .fetch_optional(&self.harness.pool)
        .await?)
    }
}

#[test]
fn a_map_source_fill_persists_the_donor_fluid_subtype() -> TestResult {
    run(async |admin| {
        let used = Use::create(admin, "fluid_map_fill").await?;
        println!("POSTGRES_STARTED item_use_fluid_map_fill");
        seed_vials(&used).await?;
        // Crystal 201189f8 data/scripts/actions/items/fluids.lua:35-40 and items.xml i137.
        let water = fluid(40, 170, VIAL, 0, 1);
        assert_eq!(
            used.change_fluid(&water).await.map_err(debug)?,
            ItemFluidOutcome::Written
        );
        assert_eq!(used.fluid_of(VIAL).await?, Some(1));
        used.cleanup().await
    })
}

#[test]
fn pouring_on_ground_empties_the_container_and_the_splash_decays_in_donor_stages() -> TestResult {
    run(async |admin| {
        let used = Use::create(admin, "fluid_ground_splash").await?;
        println!("POSTGRES_STARTED item_use_fluid_ground_splash");
        seed_vials(&used).await?;
        used.change_fluid(&fluid(41, 172, VIAL, 0, MANA))
            .await
            .map_err(debug)?;
        let empty = fluid(42, 174, VIAL, MANA, 0);
        let splash = ItemFluidSplash {
            placement: b"test-ground".to_vec(),
            fluid_subtype: MANA,
            splash_item_id: 2886,
            lifetime_millis: 45_000,
        };
        assert_eq!(
            used.splash_fluid(&empty, splash).await.map_err(debug)?,
            ItemFluidOutcome::Written
        );
        assert_eq!(used.fluid_of(VIAL).await?, None);
        let row: (i16, i32, bool) = sqlx::query_as(
            "SELECT fluid_subtype,splash_item_id, expires_at BETWEEN clock_timestamp()+interval '44 seconds' AND clock_timestamp()+interval '45 seconds' FROM game_item_fluid_splashes WHERE transaction_id=encode($1,'hex')::uuid")
            .bind(id(174).as_slice()).fetch_one(&used.harness.pool).await?;
        assert_eq!(row, (i16::from(MANA), 2886, true));
        let seal = used.harness.recovery.seal_current().map_err(debug)?;
        let authority = used
            .harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let fence = item_fence().map_err(debug)?;
        let RuntimeScopeRefV1::Channel {
            world_id,
            channel_id,
        } = fence.runtime_scope
        else {
            return Err("expected Channel scope".into());
        };
        let active = used
            .harness
            .root
            .refresh_item_fluid_splashes(&authority, *world_id.as_bytes(), *channel_id.as_bytes())
            .await
            .map_err(debug)?;
        assert!(active.iter().any(|row| row.placement == b"test-ground"));
        // Both stamps move together because the table keeps each stage's donor length.
        let age = async |seconds: i32| -> TestResult {
            let aged = sqlx::query("UPDATE game_item_fluid_splashes SET created_at=created_at-make_interval(secs=>$2),expires_at=expires_at-make_interval(secs=>$2) WHERE transaction_id=encode($1,'hex')::uuid")
                .bind(id(174).as_slice()).bind(f64::from(seconds)).execute(&used.harness.pool).await?;
            assert_eq!(aged.rows_affected(), 1);
            Ok(())
        };
        // (stage item, end of the stage in microseconds)
        let stage = async || -> TestResult<Option<(i32, i64)>> {
            Ok(sqlx::query_as("SELECT splash_item_id,(extract(epoch FROM expires_at)*1000000)::bigint FROM game_item_fluid_splashes WHERE transaction_id=encode($1,'hex')::uuid")
                .bind(id(174).as_slice()).fetch_optional(&used.harness.pool).await?)
        };
        let tick = async || {
            used.harness
                .root
                .expire_item_fluid_splashes(
                    &authority,
                    *world_id.as_bytes(),
                    *channel_id.as_bytes(),
                )
                .await
                .map_err(debug)
        };
        let shown = async || {
            used.harness
                .root
                .refresh_item_fluid_splashes(
                    &authority,
                    *world_id.as_bytes(),
                    *channel_id.as_bytes(),
                )
                .await
                .map_err(debug)
        };
        let end = |seconds: i64, from: i64| from + seconds * 1_000_000;
        let (_, first_end) = stage().await?.ok_or("poured splash")?;
        assert_eq!(tick().await?, 0, "a running stage is not touched");

        age(46).await?;
        // A map/object read filters an expired object but never writes. The periodic Channel
        // tick below is the durable decay owner.
        assert!(shown().await?.is_empty());
        assert_eq!(
            stage().await?,
            Some((2886, end(-46, first_end))),
            "map/object reads do not perform decay writes"
        );
        // Donor stages (imports/canary/items-xml/items.xml:6170-6181): 2886 for 45 seconds,
        // 2887 for 45 seconds, 2888 for 600 seconds. Each one starts where the last one ended.
        assert_eq!(tick().await?, 1);
        assert_eq!(stage().await?, Some((2887, end(-46 + 45, first_end))));
        let active = shown().await?;
        assert_eq!(active.len(), 1);
        assert_eq!(
            (active[0].splash_item_id, active[0].fluid_subtype),
            (2887, MANA)
        );
        // No tick for 100 seconds: the last stage keeps only the time it has left.
        age(100).await?;
        assert_eq!(tick().await?, 1);
        assert_eq!(
            stage().await?,
            Some((2888, end(-146 + 45 + 600, first_end)))
        );
        assert_eq!(tick().await?, 0);
        age(600).await?;
        assert_eq!(tick().await?, 1);
        assert_eq!(stage().await?, None, "periodic decay removes the splash");

        // One tick takes a bounded number of overdue pools; the next one takes the rest.
        let mut tx = used.harness.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role = replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO game_item_fluid_transitions(transaction_id,game_session_id,command_id,character_id,item_instance_id,fluid_before,fluid_after) SELECT game_character_uuid_v7(),game_session_id,1000+n,character_id,item_instance_id,fluid_before,fluid_after FROM game_item_fluid_transitions,generate_series(1,65) AS n WHERE transaction_id=encode($1,'hex')::uuid")
            .bind(id(174).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_fluid_splashes(transaction_id,item_instance_id,world_id,channel_id,placement,fluid_subtype,splash_item_id,created_at,expires_at) SELECT transaction_id,item_instance_id,encode($1,'hex')::uuid,encode($2,'hex')::uuid,'\\x01'::bytea,fluid_before,2886,statement_timestamp()-interval '1 hour',statement_timestamp()-interval '1 hour'+interval '45 seconds' FROM game_item_fluid_transitions WHERE command_id>1000")
            .bind(world_id.as_bytes().as_slice()).bind(channel_id.as_bytes().as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
        assert_eq!(tick().await?, 64);
        assert_eq!(tick().await?, 1);
        assert_eq!(tick().await?, 0);

        // Pools of an older server have the 10 second rule of migration 0910. Migration 5225
        // gives them the first donor stage, measured from the moment they were poured.
        let mut tx = used.harness.pool.begin().await?;
        sqlx::raw_sql(
            "ALTER TABLE game_item_fluid_splashes DROP CONSTRAINT game_item_fluid_splashes_stage_check, \
               ADD CONSTRAINT game_item_fluid_splashes_splash_item_id_check CHECK (splash_item_id=2886), \
               ADD CONSTRAINT game_item_fluid_splashes_check CHECK (expires_at=created_at+interval '10 seconds')",
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO game_item_fluid_splashes(transaction_id,item_instance_id,world_id,channel_id,placement,fluid_subtype,splash_item_id,created_at,expires_at) SELECT transaction_id,item_instance_id,encode($1,'hex')::uuid,encode($2,'hex')::uuid,'\\x02'::bytea,fluid_before,2886,statement_timestamp()-interval '60 seconds',statement_timestamp()-interval '50 seconds' FROM game_item_fluid_transitions WHERE command_id IN (1001,1002)")
            .bind(world_id.as_bytes().as_slice()).bind(channel_id.as_bytes().as_slice()).execute(&mut *tx).await?;
        sqlx::raw_sql(include_str!(
            "../../../migrations/5225_fluid_splash_decay_stages.sql"
        ))
        .execute(&mut *tx)
        .await?;
        let upgraded: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_fluid_splashes WHERE splash_item_id=2886 AND expires_at=created_at+interval '45 seconds'")
            .fetch_one(&mut *tx).await?;
        assert_eq!(upgraded, 2);
        // A closed account holds the container of one of the two pools.
        sqlx::query("SET LOCAL session_replication_role = replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE game_item_fluid_splashes SET item_instance_id=encode($1,'hex')::uuid WHERE transaction_id=(SELECT transaction_id FROM game_item_fluid_transitions WHERE command_id=1001)")
            .bind(id(CUP).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_character_equipment_slots(character_id,slot,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,6,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
            .bind(id(230).as_slice()).bind(id(CUP).as_slice()).bind(id(WORLD).as_slice()).bind(id(231).as_slice())
            .execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_account_closure_members(close_operation_id,character_id,account_id,root_revision,step) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,1)")
            .bind(id(232).as_slice()).bind(id(230).as_slice()).bind(id(233).as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
        assert_eq!(
            tick().await?,
            1,
            "the blocked pool does not stop the other one"
        );
        let stages: Vec<i32> = sqlx::query_scalar(
            "SELECT splash_item_id FROM game_item_fluid_splashes ORDER BY splash_item_id",
        )
        .fetch_all(&used.harness.pool)
        .await?;
        assert_eq!(stages, [2886, 2887]);
        drop(authority);
        drop(seal);
        used.cleanup().await
    })
}

async fn seed_vials(used: &Use) -> TestResult {
    let mut script = item(VIAL, VIAL_KEY, 1);
    script.push_str(&entry(VIAL, BACKPACK, 6));
    // A vial of the World that no backpack holds.
    script.push_str(&item(LOOSE_VIAL, VIAL_KEY, 1));
    script.push_str(&item(CUP, VIAL_KEY, 1));
    script.push_str(&entry(CUP, BACKPACK, 7));
    let mut tx = used.harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::raw_sql(sqlx::AssertSqlSafe(script))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

#[test]
fn a_carried_vial_is_filled_and_emptied_once_per_command() -> TestResult {
    run(async |admin| {
        let used = Use::create(admin, "fluid").await?;
        println!("POSTGRES_STARTED item_use_fluid");
        seed_vials(&used).await?;
        let fill = fluid(30, 150, VIAL, 0, MANA);
        assert_eq!(
            used.change_fluid(&fill).await.map_err(debug)?,
            ItemFluidOutcome::Written
        );
        assert_eq!(used.fluid_of(VIAL).await?, Some(i16::from(MANA)));
        assert_eq!(used.shown_fluids().await?, [(id(VIAL), MANA)].into());
        // The same command replays without writing; a changed request for it conflicts.
        assert_eq!(
            used.change_fluid(&fill).await.map_err(debug)?,
            ItemFluidOutcome::AlreadyCommitted
        );
        assert!(matches!(
            used.change_fluid(&fluid(30, 150, VIAL, 0, 1)).await,
            Err(ItemUseError::ConflictingCommand)
        ));
        // A plan from a sub-type the vial no longer holds writes nothing.
        assert!(matches!(
            used.change_fluid(&fluid(31, 152, VIAL, 0, 1)).await,
            Err(ItemUseError::StaleState)
        ));
        // A vial no backpack of the holder carries is not the holder's to change.
        assert!(matches!(
            used.change_fluid(&fluid(32, 154, LOOSE_VIAL, 0, MANA))
                .await,
            Err(ItemUseError::StaleState)
        ));
        let mut stale = item_fence().map_err(debug)?;
        stale.character_lease_generation = 2;
        assert!(matches!(
            used.change_fluid_under(stale, &fluid(33, 156, VIAL, MANA, 0))
                .await,
            Err(ItemUseError::AuthorityRejected)
        ));
        assert_eq!(used.fluid_of(VIAL).await?, Some(i16::from(MANA)));
        // Pouring the vial into the empty cup moves the whole fluid in one command
        // (`fluids.lua:39-48`); a pour that is not a whole move is refused.
        let pour = |command, tx| ItemFluidRequest {
            other: Some(change(CUP, 0, MANA)),
            ..fluid(command, tx, VIAL, MANA, 0)
        };
        assert!(matches!(
            used.change_fluid(&ItemFluidRequest {
                other: Some(change(CUP, 0, 1)),
                ..fluid(36, 162, VIAL, MANA, 0)
            })
            .await,
            Err(ItemUseError::InvalidInput)
        ));
        assert_eq!(
            used.change_fluid(&pour(37, 164)).await.map_err(debug)?,
            ItemFluidOutcome::Written
        );
        assert_eq!(used.fluid_of(VIAL).await?, None);
        assert_eq!(used.fluid_of(CUP).await?, Some(i16::from(MANA)));
        assert_eq!(
            used.change_fluid(&pour(37, 164)).await.map_err(debug)?,
            ItemFluidOutcome::AlreadyCommitted
        );
        // Pouring back fills the vial again.
        assert_eq!(
            used.change_fluid(&ItemFluidRequest {
                other: Some(change(VIAL, 0, MANA)),
                ..fluid(38, 166, CUP, MANA, 0)
            })
            .await
            .map_err(debug)?,
            ItemFluidOutcome::Written
        );
        // Drinking empties it.
        assert_eq!(
            used.change_fluid(&fluid(34, 158, VIAL, MANA, 0))
                .await
                .map_err(debug)?,
            ItemFluidOutcome::Written
        );
        assert_eq!(used.fluid_of(VIAL).await?, None);
        assert_eq!(used.harness.count("game_item_fluid_transitions").await?, 6);
        assert!(matches!(
            used.change_fluid(&fluid(35, 160, VIAL, 0, 0)).await,
            Err(ItemUseError::InvalidInput)
        ));
        used.cleanup().await
    })
}

#[test]
fn the_runtime_role_cannot_change_a_fluid_without_its_transition() -> TestResult {
    run(async |admin| {
        let used = Use::create(admin, "fluid_raw").await?;
        seed_vials(&used).await?;
        assert_eq!(
            used.runtime_sql(format!(
                "INSERT INTO game_item_fluid_states(item_instance_id, world_id, fluid_subtype, \
                   last_transaction_id) VALUES ({}, {}, 7, {});",
                uuid(VIAL),
                uuid(WORLD),
                uuid(150),
            ))
            .await?,
            Some("23514".into())
        );
        // The state row keeps its item and World whatever transition the runtime records.
        assert_eq!(
            used.runtime_sql(format!(
                "INSERT INTO game_item_fluid_transitions(transaction_id, game_session_id, \
                   command_id, character_id, item_instance_id, fluid_before, fluid_after, \
                   created_xact_id) VALUES ({}, {}, 1, {}, {}, 0, 7, '1'::xid8); \
                 INSERT INTO game_item_fluid_states(item_instance_id, world_id, fluid_subtype, \
                   last_transaction_id) VALUES ({}, {}, 7, {}); \
                 UPDATE game_item_fluid_states SET world_id = {};",
                uuid(150),
                uuid(SESSION),
                uuid(CHARACTER),
                uuid(VIAL),
                uuid(VIAL),
                uuid(WORLD),
                uuid(150),
                uuid(LOOSE_VIAL),
            ))
            .await?,
            Some("42501".into())
        );
        assert_eq!(used.fluid_of(VIAL).await?, None);
        used.cleanup().await
    })
}
