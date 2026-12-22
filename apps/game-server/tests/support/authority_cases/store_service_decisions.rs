//! Migrations 5204-5206: the stored decision of a Store service, the release of
//! the reservations it refuses, and the owner of a Permanent Prey Slot unlock.
use crate::bestiary_postgres_harness::{self as fixture, CHARACTER, Harness, TestResult, debug};

/// Every reservation shape of a character service, with an offer that uses it.
/// `{p}` is the purchase, `{c}` the Character, `{a}` its account, `{w}` its World.
const RESERVATIONS: [(&str, &str); 7] = [
    (
        "store:prey-wildcards-5",
        "INSERT INTO game_store_service_purchases
             (purchase_id,account_id,world_id,kind,amount,character_id,blessing_keys)
         VALUES ('{p}','{a}','{w}','PREY_WILDCARDS',5,'{c}','{}')",
    ),
    (
        "store:xp-boost-1",
        "INSERT INTO game_store_service_purchases
             (purchase_id,account_id,world_id,kind,amount,character_id,reset_epoch,blessing_keys)
         VALUES ('{p}','{a}','{w}','XP_BOOST',1,'{c}',1,'{}')",
    ),
    (
        "store:permanent-prey-slot",
        "INSERT INTO game_prey_expansion_purchases (character_id,purchase_id,world_id,slot_account_id)
         VALUES ('{c}','{p}','{w}','{a}')",
    ),
    (
        "store:charm-expansion",
        "INSERT INTO game_charm_expansion_purchases (character_id,purchase_id,world_id)
         VALUES ('{c}','{p}','{w}')",
    ),
    (
        "store:hireling:1001",
        "INSERT INTO game_hireling_store_reservations
             (purchase_request_id,character_id,action,kind,entitlement_id,state)
         VALUES ('{p}','{c}','\\x01',2,1001,1)",
    ),
    (
        "store:character-name-change",
        "INSERT INTO game_store_character_service_reservations
             (purchase_request_id,character_id,world_id,requested_name)
         VALUES ('{p}','{c}','{w}','Decided Hero')",
    ),
    (
        "store:character-sex-change",
        "INSERT INTO game_store_character_service_reservations
             (purchase_request_id,character_id,world_id,old_sex,new_sex)
         VALUES ('{p}','{c}','{w}',1,2)",
    ),
];

#[test]
fn store_service_decision_is_final_and_releases_its_reservation_postgres() -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            fixture::runtime()
                .map_err(debug)?
                .block_on(async {
                    let h = Harness::create(admin, "store_service_decisions", true).await?;
                    let result = exercise(&h).await;
                    h.cleanup().await?;
                    result
                })
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "Store service decision PostgreSQL worker failed")??;
    Ok(())
}

async fn exercise(h: &Harness) -> TestResult {
    grants(h).await?;
    let (account, world): (String, String) = sqlx::query_as(
        "SELECT account_id::text, world_id::text FROM game_character_roots
         WHERE character_id = $1::uuid",
    )
    .bind(uid(CHARACTER))
    .fetch_one(&h.pool)
    .await?;
    let case = Case {
        h,
        account,
        world,
        character: uid(CHARACTER),
    };
    case.refusals_release_every_reservation().await?;
    case.refusal_needs_no_character_or_purchase().await?;
    case.decision_and_receipt_are_append_only().await?;
    case.commit_needs_its_effect().await?;
    case.prey_slot_accepts_both_owners_and_no_other().await?;
    case.refund_matches_its_delivery().await
}

/// The restore tool logs in with the control role, so that role only reads here.
async fn grants(h: &Harness) -> TestResult {
    for (role, table, expected) in [
        (
            "oteryn_game_runtime",
            "game_store_service_decisions",
            [true, true, false, false],
        ),
        (
            "oteryn_game_runtime",
            "game_store_service_receipts",
            [true, true, false, false],
        ),
        (
            "oteryn_game_control",
            "game_store_service_decisions",
            [true, false, false, false],
        ),
        (
            "oteryn_game_control",
            "game_store_service_receipts",
            [true, false, false, false],
        ),
    ] {
        let grants: Vec<bool> = sqlx::query_scalar(
            "SELECT has_table_privilege($1,$2,privilege)
             FROM unnest(ARRAY['SELECT','INSERT','UPDATE','DELETE'])
             WITH ORDINALITY AS p(privilege,ordinal) ORDER BY ordinal",
        )
        .bind(role)
        .bind(table)
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(grants, expected, "{table}: {role}");
    }
    Ok(())
}

/// The text form of `fixture::id`.
fn uid(seed: u8) -> String {
    format!("{seed:02x}020304-0506-7008-800a-0b0c0d0e0f{seed:02x}")
}

fn answer(operation: &str) -> String {
    format!(
        r#"{{"result":"ACCEPTED","order_id":"{}","operation_ids":["{operation}"]}}"#,
        uid(250)
    )
}

struct Case<'a> {
    h: &'a Harness,
    account: String,
    world: String,
    character: String,
}

impl Case<'_> {
    /// Runs one transaction as the runtime role. A deferred proof fails its commit.
    async fn runtime(&self, sql: String) -> Result<(), sqlx::Error> {
        self.transaction(format!("SET LOCAL ROLE oteryn_game_runtime; {sql}"))
            .await
    }

    /// Writes rows whose own writers are proven elsewhere.
    async fn seed(&self, sql: String) -> Result<(), sqlx::Error> {
        self.transaction(format!(
            "SET LOCAL session_replication_role = replica; {sql}"
        ))
        .await
    }

    async fn transaction(&self, sql: String) -> Result<(), sqlx::Error> {
        let mut tx = self.h.pool.begin().await?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
            .execute(&mut *tx)
            .await?;
        tx.commit().await
    }

    async fn check(&self, sql: String) -> TestResult<bool> {
        Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .fetch_one(&self.h.pool)
            .await?)
    }

    async fn refused(&self, sql: String, code: &str, what: &str) -> TestResult {
        let error = match self.runtime(sql).await {
            Ok(()) => return Err(format!("{what} was accepted").into()),
            Err(error) => error,
        };
        let actual = error.as_database_error().and_then(|e| e.code());
        assert_eq!(actual.as_deref(), Some(code), "{what}: {error}");
        Ok(())
    }

    fn purchase(&self, purchase: u8, answered: Option<&str>) -> String {
        let (state, answer) = match answered {
            Some(operation) => (2, format!("convert_to('{}','UTF8')", answer(operation))),
            None => (1, "NULL".into()),
        };
        format!(
            "INSERT INTO store_purchase_requests
                 (purchase_request_id,account_id,character_id,binding_digest,state,answer)
             VALUES ('{}','{}','{}',decode(repeat('11',32),'hex'),{state},{answer});",
            uid(purchase),
            self.account,
            self.character
        )
    }

    fn deliver(&self, operation: u8, purchase: u8, offer: &str, code: &str) -> String {
        self.deliver_for(&self.character, operation, purchase, offer, code)
    }

    fn deliver_for(
        &self,
        character: &str,
        operation: u8,
        purchase: u8,
        offer: &str,
        code: &str,
    ) -> String {
        let outcome = if code == "STORE_OK" {
            "COMMITTED"
        } else {
            "REJECTED"
        };
        format!(
            "INSERT INTO game_store_service_decisions
                 (operation_id,operation_kind,account_id,entitlement_id,purchase_request_id,character_id,
                  world_id,offer_key,catalog_revision,intent,binding_digest,outcome,result_code,
                  recovery_generation,decided_at)
             SELECT '{0}','DELIVER','{1}','{0}','{2}','{character}','{3}','{offer}','revision','\\x7b7d',
                  repeat('a',64),'{outcome}','{code}',max(recovery_generation),1
             FROM game_character_recovery_admissions; {4}",
            uid(operation),
            self.account,
            uid(purchase),
            self.world,
            receipt(operation)
        )
    }

    fn refund(&self, operation: u8, delivery: u8, code: &str) -> String {
        let outcome = if code == "STORE_OK" {
            "COMMITTED"
        } else {
            "REJECTED"
        };
        format!(
            "INSERT INTO game_store_service_decisions
                 (operation_id,operation_kind,delivery_operation_id,account_id,entitlement_id,intent,
                  binding_digest,outcome,result_code,recovery_generation,decided_at)
             SELECT '{}','REVOKE_UNCLAIMED','{1}','{2}','{1}','\\x7b7d',repeat('b',64),
                  '{outcome}','{code}',max(recovery_generation),1
             FROM game_character_recovery_admissions; {3}",
            uid(operation),
            uid(delivery),
            self.account,
            receipt(operation)
        )
    }

    /// The decision that follows Platform's 409: no intent and no receipt.
    fn refunded_locally(operation: u8) -> String {
        Self::local(operation, "DELIVER", "REJECTED", "STORE_LINE_REVOKED")
    }

    fn local(operation: u8, kind: &str, outcome: &str, code: &str) -> String {
        format!(
            "INSERT INTO game_store_service_decisions
                 (operation_id,operation_kind,outcome,result_code,local_only,recovery_generation,decided_at)
             SELECT '{}','{kind}','{outcome}','{code}',true,max(recovery_generation),1
             FROM game_character_recovery_admissions;",
            uid(operation)
        )
    }

    fn slot_receipt(&self, operation: u8, purchase: u8) -> String {
        format!(
            "INSERT INTO store_delivery_receipts
                 (operation_id,account_id,character_id,world_id,fulfilment_unit_id,result,
                  recovery_generation,decided_at,receipt,purchase_request_id,entitlement_key)
             SELECT '{0}','{1}','{2}','{3}','{0}','COMMITTED',max(recovery_generation),1,'\\x7b7d',
                  '{4}','permanent-prey-slot'
             FROM game_character_recovery_admissions;
             INSERT INTO store_receipt_outbox (operation_id,acknowledged_at)
             VALUES ('{0}',statement_timestamp());",
            uid(operation),
            self.account,
            self.character,
            self.world,
            uid(purchase)
        )
    }

    async fn pending(&self, purchase: u8) -> TestResult<bool> {
        self.check(format!(
            "SELECT EXISTS (SELECT 1 FROM game_store_service_purchases WHERE purchase_id='{0}')
                 OR EXISTS (SELECT 1 FROM game_prey_expansion_purchases WHERE purchase_id='{0}')
                 OR EXISTS (SELECT 1 FROM game_charm_expansion_purchases WHERE purchase_id='{0}')
                 OR EXISTS (SELECT 1 FROM game_hireling_store_reservations
                            WHERE purchase_request_id='{0}' AND state=1)
                 OR EXISTS (SELECT 1 FROM game_store_character_service_reservations
                            WHERE purchase_request_id='{0}' AND state=1)",
            uid(purchase)
        ))
        .await
    }

    async fn refusals_release_every_reservation(&self) -> TestResult {
        let mut seed = 60;
        for (offer, reservation) in RESERVATIONS {
            // A refusal, a refund known only from Platform's 409, and an answer
            // that is stored after the refusal.
            for arrival in 0..3_u8 {
                let (purchase, operation) = (seed, seed + 1);
                seed += 2;
                let reserve = reservation
                    .replace("{p}", &uid(purchase))
                    .replace("{c}", &self.character)
                    .replace("{a}", &self.account)
                    .replace("{w}", &self.world);
                let answered = (arrival != 2).then(|| uid(operation));
                self.seed(format!(
                    "{} {reserve};",
                    self.purchase(purchase, answered.as_deref())
                ))
                .await?;
                assert!(self.pending(purchase).await?, "{offer} is reserved");
                let refusal = if arrival == 1 {
                    Self::refunded_locally(operation)
                } else {
                    self.deliver(operation, purchase, offer, "STORE_SERVICE_LIMIT_REACHED")
                };
                self.runtime(refusal).await?;
                if arrival == 2 {
                    assert!(self.pending(purchase).await?, "{offer} has no answer yet");
                    self.runtime(format!(
                        "UPDATE store_purchase_requests SET state=2,answer=convert_to('{}','UTF8')
                         WHERE purchase_request_id='{}';",
                        answer(&uid(operation)),
                        uid(purchase)
                    ))
                    .await?;
                }
                assert!(!self.pending(purchase).await?, "{offer} arrival {arrival}");
            }
        }
        Ok(())
    }

    async fn refusal_needs_no_character_or_purchase(&self) -> TestResult {
        self.runtime(self.deliver_for(
            &uid(201),
            200,
            202,
            "store:prey-wildcards-5",
            "STORE_SERVICE_TARGET_INELIGIBLE",
        ))
        .await?;
        self.refused(
            self.deliver(
                203,
                204,
                "store:blessing:twist_of_fate",
                "STORE_SERVICE_ALREADY_OWNED",
            ),
            "23514",
            "an owned blessing",
        )
        .await?;
        self.refused(
            self.deliver(
                203,
                204,
                "store:charm-expansion",
                "STORE_SERVICE_NAME_UNAVAILABLE",
            ),
            "23514",
            "a taken name for another service",
        )
        .await
    }

    async fn decision_and_receipt_are_append_only(&self) -> TestResult {
        let operation = uid(200);
        for sql in [
            format!(
                "UPDATE game_store_service_decisions SET decided_at=2 WHERE operation_id='{operation}'"
            ),
            format!("DELETE FROM game_store_service_decisions WHERE operation_id='{operation}'"),
            format!(
                "UPDATE game_store_service_receipts SET receipt='\\x00' WHERE operation_id='{operation}'"
            ),
            format!("DELETE FROM game_store_service_receipts WHERE operation_id='{operation}'"),
        ] {
            assert!(self.transaction(sql.clone()).await.is_err(), "{sql}");
        }
        let acknowledge = format!(
            "UPDATE game_store_service_receipts SET acknowledged_at=statement_timestamp()
             WHERE operation_id='{operation}';"
        );
        self.runtime(acknowledge.clone()).await?;
        self.refused(acknowledge, "23514", "a second acknowledgement")
            .await?;
        // Without its receipt a decision would never reach Platform.
        let silent = self
            .deliver(
                203,
                204,
                "store:charm-expansion",
                "STORE_SERVICE_LIMIT_REACHED",
            )
            .replace(&receipt(203), "");
        self.refused(silent, "23514", "a decision without a receipt")
            .await
    }

    async fn commit_needs_its_effect(&self) -> TestResult {
        self.seed(self.purchase(210, Some(&uid(211)))).await?;
        self.refused(
            self.deliver(211, 210, "store:permanent-prey-slot", "STORE_OK"),
            "23514",
            "a commit without an effect",
        )
        .await?;
        self.runtime(self.deliver(
            211,
            210,
            "store:permanent-prey-slot",
            "STORE_SERVICE_ALREADY_OWNED",
        ))
        .await?;
        self.refused(
            self.slot_receipt(211, 210),
            "23514",
            "an effect after the refusal",
        )
        .await
    }

    async fn prey_slot_accepts_both_owners_and_no_other(&self) -> TestResult {
        let (purchase, operation) = (212, 213);
        self.seed(format!(
            "{} INSERT INTO game_store_purchase_history
                 (purchase_request_id,account_id,character_id,order_id,offer_key,catalog_revision,
                  price,currency,purchased_at_ms)
             VALUES ('{1}','{2}','{3}','{4}','store:permanent-prey-slot','revision',900,'TIBIA_COIN',1);
             INSERT INTO game_prey_expansion_purchases (character_id,purchase_id,world_id,slot_account_id)
             VALUES ('{3}','{1}','{5}','{2}');",
            self.purchase(purchase, Some(&uid(operation))),
            uid(purchase),
            self.account,
            self.character,
            uid(250),
            self.world
        ))
        .await?;
        self.refused(
            self.slot_receipt(operation, purchase),
            "23514",
            "a slot without a Prey receipt or decision",
        )
        .await?;
        // The delivery receipt comes first: a stored decision closes its operation.
        self.runtime(format!(
            "{} {}",
            self.slot_receipt(operation, purchase),
            self.deliver(operation, purchase, "store:permanent-prey-slot", "STORE_OK")
        ))
        .await?;
        assert!(
            self.check(format!(
                "SELECT EXISTS (SELECT 1 FROM game_account_prey_unlocks
                 WHERE store_operation_id='{}' AND source='STORE_CLAIM' AND target=3)",
                uid(operation)
            ))
            .await?
        );
        // The Prey profile owner of 3880, for another World of the account.
        let unlock = |source: &str, operation: u8, world: u8| {
            format!(
                "INSERT INTO game_account_prey_unlocks
                     (account_id,world_id,unlock_kind,target,source,claiming_character_id,store_operation_id)
                 VALUES ('{}','{}','PREY_SLOT_PERMANENT',3,'{source}','{}','{}')",
                self.account,
                uid(world),
                self.character,
                uid(operation)
            )
        };
        for source in ["STORE_CLAIM", "STORE_DELIVER"] {
            assert!(
                self.transaction(unlock(source, 214, 215)).await.is_err(),
                "{source} without its operation"
            );
        }
        self.seed(format!(
            "INSERT INTO game_store_prey_operations
                 (operation_id,entitlement_id,account_id,character_id,world_id,intent,binding_digest,
                  offer_key,quantity,result_code,recovery_generation,decided_at)
             SELECT '{0}','{0}','{1}','{2}','{3}','\\x7b7d',repeat('c',64),
                  'store:permanent-prey-slot',1,'STORE_OK',max(recovery_generation),1
             FROM game_character_recovery_admissions;",
            uid(214),
            self.account,
            self.character,
            uid(215)
        ))
        .await?;
        assert!(
            self.transaction(unlock("STORE_CLAIM", 214, 215))
                .await
                .is_err()
        );
        self.transaction(unlock("STORE_DELIVER", 214, 215)).await?;
        self.refused(
            self.deliver(
                214,
                216,
                "store:permanent-prey-slot",
                "STORE_SERVICE_ALREADY_OWNED",
            ),
            "23514",
            "a decision for an operation of the Prey profile",
        )
        .await
    }

    async fn refund_matches_its_delivery(&self) -> TestResult {
        // 213 was applied, 211 was refused.
        self.refused(
            self.refund(220, 213, "STORE_OK"),
            "23514",
            "a refund of an applied unit",
        )
        .await?;
        self.runtime(self.refund(220, 213, "STORE_LINE_ALREADY_CLAIMED"))
            .await?;
        self.refused(
            self.refund(221, 211, "STORE_LINE_ALREADY_CLAIMED"),
            "23514",
            "a claim that never happened",
        )
        .await?;
        self.runtime(self.refund(221, 211, "STORE_OK")).await?;
        // An undecided delivery is closed together with its refund.
        self.runtime(format!(
            "{} {}",
            self.deliver(222, 223, "store:charm-expansion", "STORE_LINE_REVOKED"),
            self.refund(224, 222, "STORE_OK")
        ))
        .await?;
        assert!(
            self.runtime(self.refund(226, 225, "STORE_OK"))
                .await
                .is_err(),
            "a refund of no delivery"
        );
        // A conflict does not prove that nothing was applied, so it is not refunded.
        self.runtime(self.deliver(
            227,
            228,
            "store:charm-expansion",
            "STORE_OPERATION_CONFLICT",
        ))
        .await?;
        for code in ["STORE_OK", "STORE_LINE_ALREADY_CLAIMED"] {
            self.refused(self.refund(229, 227, code), "23514", code)
                .await?;
        }
        self.runtime(self.refund(229, 227, "STORE_OPERATION_CONFLICT"))
            .await?;
        // 211 was refused for another reason, so its refund is not a conflict.
        self.refused(
            self.refund(230, 211, "STORE_OPERATION_CONFLICT"),
            "23514",
            "a conflict that never happened",
        )
        .await?;
        // Platform's 409 for the refund itself names no delivery.
        self.runtime(Self::local(
            230,
            "REVOKE_UNCLAIMED",
            "COMMITTED",
            "STORE_OK",
        ))
        .await?;
        for (kind, outcome, code) in [
            ("REVOKE_UNCLAIMED", "REJECTED", "STORE_LINE_ALREADY_CLAIMED"),
            ("DELIVER", "COMMITTED", "STORE_OK"),
        ] {
            self.refused(
                Self::local(231, kind, outcome, code),
                "23514",
                "another decision without an intent",
            )
            .await?;
        }
        self.refused(receipt(230), "23514", "a receipt for a local decision")
            .await
    }
}

fn receipt(operation: u8) -> String {
    format!(
        "INSERT INTO game_store_service_receipts (operation_id,recovery_generation,receipt)
         SELECT '{}',max(recovery_generation),'\\x7b7d' FROM game_character_recovery_admissions;",
        uid(operation)
    )
}
