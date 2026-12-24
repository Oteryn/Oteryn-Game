//! An imbuement takes its astral sources out of every bag inside the main backpack and over as
//! many stacks as it needs (Crystal 201189f8 player.cpp `removeItemOfType`).

use super::nested_sale_postgres_cases::{
    FIRST_FORGE, change_under_the_lock, forge, in_backpack, in_bag, seed, stock, stop_forging,
    with_state,
};
use crate::bestiary_postgres_harness::{self as fixture, Harness, TestResult, debug, id};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::item_fee_burn::test_support::{
    self, BACKPACK_KEY, OCCURRED_AT, PLATINUM, item, uuid,
};
use crate::durability::item_imbuement::{
    ImbuementCommand, ImbuementMaterialNeed, ImbuementWrite, ImbuementWriteError,
};
use oteryn_protocol_oteryn::imbuement::ImbuementResult;
use serde_json::{Value, json};

const CONTENT: [u8; 32] = [3; 32];
const REVISION: &str = "rev-1";
const SOURCE: &str = "oteryn:item.tibia.i11444";
const OTHER_SOURCE: &str = "oteryn:item.tibia.i10311";
/// The fee of the first tier, paid by 75 platinum in the backpack.
const FEE: u64 = 7_500;

const BACKPACK: u8 = 70;
const COINS: u8 = 72;
const TARGET: u8 = 74;
/// The bag in the backpack at 3, and the bag inside it at 1.
const OUTER: u8 = 76;
const INNER: u8 = 78;
/// A source stack in the outer bag at 2, one in the inner bag at 4 and one in the backpack at 4.
const IN_OUTER: u8 = 80;
const IN_INNER: u8 = 82;
const DIRECT: u8 = 84;
const STRANGER: u8 = 90;
const STRANGER_BACKPACK: u8 = 91;
const STRANGER_BAG: u8 = 93;

fn with_fixture(
    tag: &'static str,
    case: impl AsyncFnOnce(&Harness) -> TestResult + Send + 'static,
) -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime()
                .and_then(|runtime| {
                    runtime.block_on(async {
                        let harness = Harness::create(admin, tag, true).await?;
                        let result = async {
                            activate_content(&harness).await?;
                            case(&harness).await
                        }
                        .await;
                        harness.cleanup().await?;
                        result
                    })
                })
                .map_err(|error| error.to_string())
        })?
        .join()
        .unwrap_or_else(|failure| std::panic::resume_unwind(failure))
        .map_err(Into::into)
}

async fn activate_content(harness: &Harness) -> TestResult {
    sqlx::query(
        "INSERT INTO game_control_scope_grants \
         VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)",
    )
    .bind(id(fixture::WORLD).as_slice())
    .bind(id(fixture::CHANNEL).as_slice())
    .execute(&harness.pool)
    .await?;
    sqlx::query(
        "SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1, \
                                               NULL,$3,$4,$5)",
    )
    .bind(id(fixture::WORLD).as_slice())
    .bind(id(fixture::CHANNEL).as_slice())
    .bind(CONTENT.as_slice())
    .bind([4_u8; 32].as_slice())
    .bind([1_u8; 32].as_slice())
    .execute(&harness.pool)
    .await?;
    Ok(())
}

fn backpack_of(character: u8, backpack: u8) -> String {
    format!(
        "{}INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id, \
           placed_transaction_id) VALUES({},{},{},uuidv7());",
        item(backpack, BACKPACK_KEY, REVISION, 1),
        uuid(character),
        uuid(backpack),
        uuid(fixture::WORLD)
    )
}

/// The backpack with the fee, the item to imbue and two empty bags.
fn carried() -> String {
    let own = |item, ordinal| in_backpack(fixture::CHARACTER, id(BACKPACK), item, ordinal);
    [
        backpack_of(fixture::CHARACTER, BACKPACK),
        item(COINS, PLATINUM, REVISION, 75),
        own(COINS, 1),
        item(TARGET, "fixture:imbuing.sword", REVISION, 1),
        own(TARGET, 2),
        item(OUTER, "fixture:imbuing.bag", REVISION, 1),
        own(OUTER, 3),
        item(INNER, "fixture:imbuing.bag", REVISION, 1),
        in_bag(OUTER, INNER, 1),
    ]
    .concat()
}

fn sources(outer: u32, inner: u32, direct: u32) -> String {
    let mut rows = carried();
    if outer > 0 {
        rows += &(item(IN_OUTER, SOURCE, REVISION, outer) + &in_bag(OUTER, IN_OUTER, 2));
    }
    if inner > 0 {
        rows += &(item(IN_INNER, SOURCE, REVISION, inner) + &in_bag(INNER, IN_INNER, 4));
    }
    if direct > 0 {
        rows += &item(DIRECT, SOURCE, REVISION, direct);
        rows += &in_backpack(fixture::CHARACTER, id(BACKPACK), DIRECT, 4);
    }
    rows
}

/// The first tier on the sword's first slot, from `needs` of each source.
fn imbue(needs: &[(&str, u32)]) -> TestResult<ImbuementCommand> {
    Ok(ImbuementCommand {
        transaction_id: id(10),
        event_id: id(11),
        command_id: 1,
        binding: [7; 32],
        content_digest: CONTENT,
        item: id(TARGET),
        write: ImbuementWrite::Apply {
            slot: 0,
            category: 1,
            imbuement_key: "oteryn:imbuement.fixture".into(),
            imbuement_revision: REVISION.into(),
            tier: 1,
            gold: FEE,
            materials: needs
                .iter()
                .map(|(key, count)| ImbuementMaterialNeed {
                    production_key: (*key).into(),
                    count: *count,
                })
                .collect(),
        },
        coins: test_support::request(1, FEE)?.change,
        occurred_at_unix_ms: OCCURRED_AT,
    })
}

async fn commit(
    harness: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    command: ImbuementCommand,
) -> TestResult<Result<ImbuementResult, ImbuementWriteError>> {
    Ok(harness
        .root
        .commit_imbuement_command(authority, &harness.node, fixture::fence(1)?, command)
        .await)
}

/// The recorded materials as item, bag, ordinal and count.
async fn taken(harness: &Harness) -> TestResult<Value> {
    Ok(sqlx::query_scalar(
        "SELECT jsonb_agg(jsonb_build_array(m->'item',m->'parent',m->'ordinal',m->'count') \
                          ORDER BY place) \
           FROM game_item_imbuement_records, \
                LATERAL jsonb_array_elements(materials) WITH ORDINALITY AS x(m,place)",
    )
    .fetch_one(&harness.pool)
    .await?)
}

/// A UUID as PostgreSQL prints it.
fn text(seed: u8) -> String {
    let hex = test_support::hex(&id(seed));
    [
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..],
    ]
    .join("-")
}

/// Every live source stack and its bag.
async fn left(harness: &Harness) -> TestResult<Value> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(jsonb_agg(jsonb_build_array(i.item_instance_id,n.parent_item_instance_id, \
                                                     i.quantity) ORDER BY i.item_instance_id),'[]') \
           FROM game_item_instances i LEFT JOIN game_item_nested_entries n USING(item_instance_id) \
          WHERE i.definition_production_key = $1 AND i.lifecycle = 1",
    )
    .bind(SOURCE)
    .fetch_one(&harness.pool)
    .await?)
}

#[test]
fn two_stacks_in_two_containers_pay_one_imbuement_once() -> TestResult {
    with_fixture("nestedimbue", async |h: &Harness| {
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        seed(&h.pool, sources(10, 20, 0)).await?;
        let command = imbue(&[(SOURCE, 25)])?;
        let done = commit(h, &authority, command.clone()).await?;
        assert!(matches!(done, Ok(ImbuementResult::Ok)), "{done:?}");
        assert_eq!(
            taken(h).await?,
            json!([
                [text(IN_OUTER), text(OUTER), "2", 10],
                [text(IN_INNER), text(INNER), "4", 15],
            ])
        );
        assert_eq!(left(h).await?, json!([[text(IN_INNER), text(INNER), 5]]));
        let imbued: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_imbuements")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(imbued, 1);

        // The same command again answers the same and takes nothing.
        let before = stock(&h.pool).await?;
        let again = commit(h, &authority, command.clone()).await?;
        assert!(matches!(again, Ok(ImbuementResult::Ok)), "{again:?}");
        let mut other = command;
        other.binding = [8; 32];
        let conflict = commit(h, &authority, other).await?;
        assert!(
            matches!(conflict, Ok(ImbuementResult::RevisionChanged)),
            "{conflict:?}"
        );
        assert_eq!(stock(&h.pool).await?, before);
        Ok(())
    })
}

#[test]
fn a_direct_stack_and_bags_pay_together_and_the_direct_one_names_no_bag() -> TestResult {
    with_fixture("nestedimbuemix", async |h: &Harness| {
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        seed(&h.pool, sources(10, 20, 5)).await?;
        let done = commit(h, &authority, imbue(&[(SOURCE, 28)])?).await?;
        assert!(matches!(done, Ok(ImbuementResult::Ok)), "{done:?}");
        assert_eq!(
            taken(h).await?,
            json!([
                [text(DIRECT), null, "4", 5],
                [text(IN_OUTER), text(OUTER), "2", 10],
                [text(IN_INNER), text(INNER), "4", 13],
            ])
        );
        // The record of a direct stack is the one that an older server writes.
        let named: bool =
            sqlx::query_scalar("SELECT materials->0 ? 'parent' FROM game_item_imbuement_records")
                .fetch_one(&h.pool)
                .await?;
        assert!(!named);
        assert_eq!(left(h).await?, json!([[text(IN_INNER), text(INNER), 7]]));
        Ok(())
    })
}

#[test]
fn a_part_of_a_stack_in_a_bag_pays_and_the_rest_stays_there() -> TestResult {
    with_fixture("nestedimbuepart", async |h: &Harness| {
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        seed(&h.pool, sources(3, 20, 0)).await?;
        let done = commit(h, &authority, imbue(&[(SOURCE, 6)])?).await?;
        assert!(matches!(done, Ok(ImbuementResult::Ok)), "{done:?}");
        // The first stack that holds the whole count pays it alone.
        assert_eq!(
            left(h).await?,
            json!([
                [text(IN_OUTER), text(OUTER), 3],
                [text(IN_INNER), text(INNER), 14],
            ])
        );
        Ok(())
    })
}

#[test]
fn too_few_sources_in_total_take_nothing() -> TestResult {
    with_fixture("nestedimbuefew", async |h: &Harness| {
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        // A forged stack and the bag of a stranger are no source either.
        let (forged, theirs) = (86, 95);
        seed(
            &h.pool,
            [
                sources(10, 20, 0),
                item(forged, SOURCE, REVISION, 50),
                in_bag(OUTER, forged, 9),
                format!("INSERT INTO game_item_tiers VALUES({},1);", uuid(forged)),
                backpack_of(STRANGER, STRANGER_BACKPACK),
                item(STRANGER_BAG, "fixture:imbuing.bag", REVISION, 1),
                in_backpack(STRANGER, id(STRANGER_BACKPACK), STRANGER_BAG, 1),
                item(theirs, SOURCE, REVISION, 50),
                in_bag(STRANGER_BAG, theirs, 1),
            ]
            .concat(),
        )
        .await?;
        let before = stock(&h.pool).await?;
        for needs in [
            [(SOURCE, 31)].as_slice(),
            [(SOURCE, 25), (OTHER_SOURCE, 1)].as_slice(),
        ] {
            let refused = commit(h, &authority, imbue(needs)?).await?;
            assert!(
                matches!(refused, Ok(ImbuementResult::MaterialsMissing)),
                "{refused:?}"
            );
            assert_eq!(stock(&h.pool).await?, before);
        }
        let done = commit(h, &authority, imbue(&[(SOURCE, 30)])?).await?;
        assert!(matches!(done, Ok(ImbuementResult::Ok)), "{done:?}");
        Ok(())
    })
}

/// The guards refuse each false material, whatever wrote it. Every command is the valid one of
/// the end of the case, so only the forged row can be the reason. A row forged after its insert
/// guard has read it is refused by the guards that run at the COMMIT.
#[test]
fn the_database_refuses_a_false_source_of_an_imbuement() -> TestResult {
    with_fixture("nestedimbueforged", async |h: &Harness| {
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        const RECORDS: &str = "game_item_imbuement_records";
        // After the insert guard of the table, by the order of the names.
        const LAST_FORGE: &str = "zzz_nested_source_forge";
        seed(
            &h.pool,
            [
                sources(10, 0, 0),
                item(DIRECT, OTHER_SOURCE, REVISION, 10),
                in_backpack(fixture::CHARACTER, id(BACKPACK), DIRECT, 4),
                backpack_of(STRANGER, STRANGER_BACKPACK),
                item(STRANGER_BAG, "fixture:imbuing.bag", REVISION, 1),
                in_backpack(STRANGER, id(STRANGER_BACKPACK), STRANGER_BAG, 1),
            ]
            .concat(),
        )
        .await?;
        let before = stock(&h.pool).await?;
        let from = |bag: u8| {
            format!(
                "NEW.materials := jsonb_set(NEW.materials,'{{0,parent}}',to_jsonb({}));",
                uuid(bag)
            )
        };
        let source = uuid(IN_OUTER);
        let misplaced = [
            ("a bag of a stranger", from(STRANGER_BAG)),
            ("another own bag", from(INNER)),
            ("the backpack as a bag", from(BACKPACK)),
            (
                "no bag",
                "NEW.materials := NEW.materials #- '{0,parent}';".into(),
            ),
            (
                "another place in the bag",
                "NEW.materials := jsonb_set(NEW.materials,'{0,ordinal}','\"3\"');".into(),
            ),
        ];
        let not_plain = [
            (
                "a forged stack",
                with_state(&format!("INSERT INTO game_item_tiers VALUES({source},1);")),
            ),
            (
                "an imbued stack",
                with_state(&format!(
                    "INSERT INTO game_item_imbuements VALUES({source},0,1,'k','r',1,1000, \
                       uuidv7(),uuidv7());"
                )),
            ),
            (
                "a bound stack",
                with_state(&format!(
                    "INSERT INTO game_item_bindings(item_instance_id,world_id,character_id,cause) \
                     VALUES({source},{},{},'DAILY_REWARD');",
                    uuid(fixture::WORLD),
                    uuid(fixture::CHARACTER)
                )),
            ),
        ];
        let direct = [
            ("a direct stack out of a bag", from(OUTER)),
            (
                "a direct stack out of the backpack as a bag",
                from(BACKPACK),
            ),
        ];
        for count in [10, 4] {
            for (trigger, key, forgeries) in [
                (FIRST_FORGE, SOURCE, misplaced.as_slice()),
                (FIRST_FORGE, SOURCE, not_plain.as_slice()),
                (FIRST_FORGE, OTHER_SOURCE, direct.as_slice()),
                (LAST_FORGE, SOURCE, misplaced.as_slice()),
                (LAST_FORGE, OTHER_SOURCE, direct.as_slice()),
            ] {
                for (name, body) in forgeries {
                    forge(&h.pool, RECORDS, trigger, body).await?;
                    let refused = commit(h, &authority, imbue(&[(key, count)])?).await?;
                    stop_forging(&h.pool, RECORDS, trigger).await?;
                    assert!(
                        matches!(refused, Err(ImbuementWriteError::Unavailable(_))),
                        "{trigger} {name}: {refused:?}"
                    );
                    assert_eq!(stock(&h.pool).await?, before, "{name}");
                }
            }
        }
        let done = commit(h, &authority, imbue(&[(SOURCE, 10), (OTHER_SOURCE, 4)])?).await?;
        assert!(matches!(done, Ok(ImbuementResult::Ok)), "{done:?}");
        Ok(())
    })
}

/// A source that another transaction moves or splits after the imbuement read it is never taken
/// from its old place or with its old count. The next attempt takes what is there.
#[test]
fn a_source_changed_under_the_imbuement_is_refused_and_then_read_again() -> TestResult {
    let moved = format!(
        "UPDATE game_item_nested_entries SET parent_item_instance_id = {}, placement_ordinal = 7 \
          WHERE item_instance_id = {};",
        uuid(INNER),
        uuid(IN_OUTER)
    );
    let split = format!(
        "UPDATE game_item_instances SET quantity = 4 WHERE item_instance_id = {};{}{}",
        uuid(IN_OUTER),
        item(IN_INNER, SOURCE, REVISION, 6),
        in_bag(INNER, IN_INNER, 7)
    );
    let cases = [
        (
            moved.clone(),
            10,
            json!([[text(IN_OUTER), text(INNER), "7", 10]]),
        ),
        (moved, 3, json!([[text(IN_OUTER), text(INNER), "7", 3]])),
        (
            split,
            10,
            json!([
                [text(IN_OUTER), text(OUTER), "2", 4],
                [text(IN_INNER), text(INNER), "7", 6],
            ]),
        ),
    ];
    for (change, count, expected) in cases {
        with_fixture("nestedimbuerace", async move |h: &Harness| {
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            seed(&h.pool, sources(10, 0, 0)).await?;
            let command = imbue(&[(SOURCE, count)])?;
            let raced = change_under_the_lock(
                &h.pool,
                IN_OUTER,
                change,
                commit(h, &authority, command.clone()),
            )
            .await??;
            assert!(!matches!(raced, Ok(ImbuementResult::Ok)), "{raced:?}");
            let written: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_item_imbuement_records")
                    .fetch_one(&h.pool)
                    .await?;
            assert_eq!(written, 0);
            let done = commit(h, &authority, command).await?;
            assert!(matches!(done, Ok(ImbuementResult::Ok)), "{done:?}");
            assert_eq!(taken(h).await?, expected);
            Ok(())
        })?;
    }
    Ok(())
}
