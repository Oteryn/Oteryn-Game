use super::*;
use crate::bestiary_postgres_harness as pg;
use oteryn_gameplay_quests::quest::reward_callbacks::ItemAmount;
use oteryn_gameplay_quests::quest::world_callbacks::EncounterSex;

const VIAL: &str = "oteryn:item.tibia.i2874";
const BLOOD: u8 = 5;
const WATER: u8 = 1;

#[test]
fn q115_blood_brothers_postgres_inputs_match_fluid_and_sex() -> pg::TestResult {
    let Some(admin) = pg::configured_admin() else {
        return Ok(());
    };
    let result = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            pg::runtime()
                .map_err(|e| e.to_string())?
                .block_on(async {
                    let h = pg::Harness::create(admin, "q115_encounter_inputs", true).await?;
                    let result = exercise(&h).await;
                    h.cleanup().await?;
                    result
                })
                .map_err(|e: Box<dyn std::error::Error>| e.to_string())
        })?
        .join()
        .map_err(|_| "encounter input PG worker panicked")?;
    result.map_err(Into::into)
}

async fn place_vial(h: &pg::Harness, seed: u8, parent: [u8; 16], fluid: u8) -> pg::TestResult {
    let world = pg::id(pg::WORLD);
    let character = pg::id(pg::CHARACTER);
    let item = pg::id(seed);
    // Fixture arrangement only. Production mints vessels through the item owner.
    let mut setup = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *setup)
        .await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,'definition-r1',1,1,encode($1,'hex')::uuid)")
        .bind(item.as_slice()).bind(world.as_slice()).bind(VIAL).execute(&mut *setup).await?;
    sqlx::query("INSERT INTO game_item_container_entries(item_instance_id,world_id,character_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5,encode($1,'hex')::uuid)")
        .bind(item.as_slice()).bind(world.as_slice()).bind(character.as_slice()).bind(parent.as_slice()).bind(i64::from(seed)).execute(&mut *setup).await?;
    sqlx::query("INSERT INTO game_item_fluid_states(item_instance_id,world_id,fluid_subtype,last_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($1,'hex')::uuid)")
        .bind(item.as_slice()).bind(world.as_slice()).bind(i16::from(fluid)).execute(&mut *setup).await?;
    setup.commit().await?;
    Ok(())
}

async fn resolved(
    h: &pg::Harness,
    fluid_subtype: Option<u8>,
) -> pg::TestResult<Option<Vec<String>>> {
    let fence = pg::fence(2)?;
    let mut tx = h.pool.begin().await?;
    let required = ItemAmount {
        item: VIAL.into(),
        count: 1,
        fluid_subtype,
    };
    let inputs = resolve(&mut tx, fence, &required).await?;
    tx.rollback().await?;
    Ok(inputs.map(|inputs| inputs.into_iter().map(|input| input.item).collect()))
}

async fn set_sex(h: &pg::Harness, sex: i16) -> pg::TestResult {
    let mut setup = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *setup)
        .await?;
    sqlx::query("UPDATE game_character_roots SET sex=$2 WHERE character_id=encode($1,'hex')::uuid")
        .bind(pg::id(pg::CHARACTER).as_slice())
        .bind(sex)
        .execute(&mut *setup)
        .await?;
    setup.commit().await?;
    Ok(())
}

async fn sex_admitted(h: &pg::Harness, required: Option<EncounterSex>) -> pg::TestResult<bool> {
    let character =
        crate::domain::CharacterId::from_bytes(pg::id(pg::CHARACTER)).map_err(pg::debug)?;
    let mut tx = h.pool.begin().await?;
    let admitted = super::super::encounter_sex_admitted(&mut tx, character, required).await?;
    tx.rollback().await?;
    Ok(admitted)
}

fn uuid(seed: u8) -> String {
    let bytes = pg::id(seed);
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

async fn exercise(h: &pg::Harness) -> pg::TestResult {
    let world = pg::id(pg::WORLD);
    let character = pg::id(pg::CHARACTER);
    let bag = pg::id(200);
    let mut setup = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *setup)
        .await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item','fixture:encounter.bag','definition-r1',1,1,encode($1,'hex')::uuid)")
        .bind(bag.as_slice()).bind(world.as_slice()).execute(&mut *setup).await?;
    sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($2,'hex')::uuid)")
        .bind(character.as_slice()).bind(bag.as_slice()).bind(world.as_slice()).execute(&mut *setup).await?;
    setup.commit().await?;

    // A vial of the wrong fluid never satisfies the blood requirement.
    place_vial(h, 201, bag, WATER).await?;
    assert_eq!(resolved(h, Some(BLOOD)).await?, None, "water is not blood");
    // Inputs without a fluid requirement keep their prior behaviour.
    assert_eq!(resolved(h, None).await?, Some(vec![uuid(201)]));

    place_vial(h, 202, bag, BLOOD).await?;
    assert_eq!(
        resolved(h, Some(BLOOD)).await?,
        Some(vec![uuid(202)]),
        "only the blood vial is consumed"
    );
    assert_eq!(resolved(h, None).await?, Some(vec![uuid(201)]));

    // The harness Character is created Male.
    assert!(sex_admitted(h, None).await?);
    assert!(
        !sex_admitted(h, Some(EncounterSex::Female)).await?,
        "male refused"
    );
    assert!(sex_admitted(h, Some(EncounterSex::Male)).await?);
    set_sex(h, 1).await?;
    assert!(
        sex_admitted(h, Some(EncounterSex::Female)).await?,
        "female accepted"
    );
    assert!(!sex_admitted(h, Some(EncounterSex::Male)).await?);
    Ok(())
}
