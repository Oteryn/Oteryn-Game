//! Store services that change a hireling or the Character itself, bound to the
//! customization that the purchase reserved.
use crate::bestiary_postgres_harness::{self as fixture, CHARACTER, Harness, TestResult, debug};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::store::{
    DeliveryIdentity, HirelingStoreAction, PurchaseRequest, StoreCharacterService,
    StoreCharacterServiceDelivery, StoreServiceEffect, StoreServiceOffer, StoreServicePresence,
    StoreServiceWait,
};
use crate::store_service_delivery::{Case, Decided, QUOTE, Unit, decided, uid};
use oteryn_gameplay_native_admission_source::store::service::ServiceCode;

const HIRELING: u8 = 230;
const NAME: &str = "store:character-name-change";
const SEX: &str = "store:character-sex-change";

#[test]
fn store_service_changes_a_hireling_and_the_character_postgres() -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            fixture::runtime()
                .map_err(debug)?
                .block_on(async {
                    let h = Harness::create(admin, "store_service_customized", true).await?;
                    let result = exercise(&h).await;
                    h.cleanup().await?;
                    result
                })
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "Store service customization PostgreSQL worker failed")??;
    Ok(())
}

async fn exercise(h: &Harness) -> TestResult {
    let case = Case::new(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let sales = Sales { case, authority };
    // A hireling does not wait for the session of its owner.
    sales.hireling_unlock().await?;
    sales.hireling_change().await?;
    sales.character_waits_for_its_session().await?;
    sales.paid_name_is_delivered().await?;
    sales.character_changes_offline().await?;
    sales.refused_names_are_final().await?;
    sales.restored_session_does_not_block().await?;
    sales.offline_rename_lifts_a_namelock().await?;
    eprintln!("STORE_SERVICE_CUSTOMIZED_CASE_COMPLETED");
    Ok(())
}

struct Sales<'a, 'b, 'c> {
    case: Case<'a>,
    authority: ReconciledCharacterAuthority<'b, 'c>,
}

impl Sales<'_, '_, '_> {
    async fn deliver(
        &self,
        unit: Unit,
        offer_key: &str,
        effect: StoreServiceEffect,
        presence: StoreServicePresence,
    ) -> TestResult<Decided> {
        let intent = self
            .case
            .intent(unit, &uid(CHARACTER), offer_key, offer_key)?;
        let offer = StoreServiceOffer {
            effect,
            quote_binding: QUOTE.into(),
            price: 180,
        };
        self.case
            .decide_as(&self.authority, &intent, Some(offer), presence)
            .await
    }

    async fn holds(&self, unit: Unit, sql: &str) -> TestResult<bool> {
        self.case.check(self.case.fill(unit, sql)).await
    }

    async fn sell_hireling(
        &self,
        unit: Unit,
        offer_key: &str,
        effect: StoreServiceEffect,
        action: &HirelingStoreAction,
        expected: ServiceCode,
    ) -> TestResult {
        let (kind, entitlement, hireling, name) = match action {
            HirelingStoreAction::Unlock { entitlement_id } => {
                (2, entitlement_id.to_string(), "NULL".into(), "NULL".into())
            }
            HirelingStoreAction::Rename { name, .. } => (
                3,
                "NULL".into(),
                format!("'{}'", uid(HIRELING)),
                format!("'{name}'"),
            ),
            _ => (
                4,
                "NULL".into(),
                format!("'{}'", uid(HIRELING)),
                "NULL".into(),
            ),
        };
        let stored: String = serde_json::to_vec(action)?
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let binding = action
            .purchase_binding(QUOTE.as_bytes())
            .ok_or("hireling binding")?;
        self.case
            .record(
                unit,
                offer_key,
                &binding,
                &format!(
                    "INSERT INTO game_hireling_store_reservations
                         (purchase_request_id,character_id,action,kind,entitlement_id,hireling_id,
                          reserved_name,state)
                     VALUES ('{{p}}','{{c}}','\\x{stored}',{kind},{entitlement},{hireling},{name},1)"
                ),
            )
            .await?;
        decided(
            self.deliver(unit, offer_key, effect, StoreServicePresence::Worker)
                .await?,
            expected,
        )?;
        let state = if expected == ServiceCode::Ok { 2 } else { 3 };
        assert!(
            self.holds(
                unit,
                &format!(
                    "SELECT state={state} FROM game_hireling_store_reservations
                     WHERE purchase_request_id='{{p}}'"
                ),
            )
            .await?
        );
        Ok(())
    }

    async fn hireling_unlock(&self) -> TestResult {
        let key = "store:hireling:1002";
        let action = HirelingStoreAction::Unlock {
            entitlement_id: 1002,
        };
        let effect = || StoreServiceEffect::HirelingUnlock(1002);
        // The only hireling is gone.
        self.sell_hireling(
            Unit(60),
            key,
            effect(),
            &action,
            ServiceCode::TargetIneligible,
        )
        .await?;
        self.case
            .force(
                Unit(60),
                &format!(
                    "INSERT INTO game_house_hirelings
                         (hireling_id,world_id,owner_character_id,name,sex,look_type,active,
                          house_key,x,y,floor,lamp_item_instance_id)
                     VALUES ('{}','{{w}}','{{c}}','Old Name',1,1108,true,'fixture-house',
                          100,100,-7,'{}')",
                    uid(HIRELING),
                    uid(HIRELING + 1)
                ),
            )
            .await?;
        self.sell_hireling(Unit(65), key, effect(), &action, ServiceCode::Ok)
            .await?;
        self.sell_hireling(Unit(70), key, effect(), &action, ServiceCode::AlreadyOwned)
            .await?;
        // The purchase reserved another unlock than the offer sells.
        self.case
            .record(
                Unit(75),
                "store:hireling:1003",
                QUOTE.as_bytes(),
                "INSERT INTO game_hireling_store_reservations
                     (purchase_request_id,character_id,action,kind,entitlement_id,state)
                 VALUES ('{p}','{c}',convert_to('{\"kind\":\"unlock\",\"entitlement_id\":1004}','UTF8'),
                     2,1004,1)",
            )
            .await?;
        decided(
            self.deliver(
                Unit(75),
                "store:hireling:1003",
                StoreServiceEffect::HirelingUnlock(1003),
                StoreServicePresence::Worker,
            )
            .await?,
            ServiceCode::TargetIneligible,
        )?;
        Ok(())
    }

    async fn hireling_change(&self) -> TestResult {
        let hireling_id = fixture::id(HIRELING);
        let rename = HirelingStoreAction::Rename {
            hireling_id,
            name: "Alex".into(),
        };
        let renamed = "store:hireling:25438";
        // It stands in the house.
        self.sell_hireling(
            Unit(80),
            renamed,
            StoreServiceEffect::HirelingRename,
            &rename,
            ServiceCode::TargetIneligible,
        )
        .await?;
        self.case
            .force(
                Unit(80),
                "UPDATE game_house_hirelings SET active=false,house_key=NULL",
            )
            .await?;
        self.sell_hireling(
            Unit(85),
            renamed,
            StoreServiceEffect::HirelingRename,
            &rename,
            ServiceCode::Ok,
        )
        .await?;
        self.sell_hireling(
            Unit(90),
            "store:hireling:25437",
            StoreServiceEffect::HirelingSexChange,
            &HirelingStoreAction::SexChange { hireling_id },
            ServiceCode::Ok,
        )
        .await?;
        assert!(
            self.holds(
                Unit(90),
                "SELECT name='Alex' AND sex=2 AND look_type=1107 FROM game_house_hirelings",
            )
            .await?
        );
        Ok(())
    }

    /// `name` or a change of the sex from `old` to `new`.
    async fn reserve_character(
        &self,
        unit: Unit,
        name: Option<&str>,
        (old, new): (i16, i16),
    ) -> TestResult {
        let (offer_key, action, values) = match name {
            Some(name) => (
                NAME,
                StoreCharacterService::Rename(name.into()),
                format!("'{name}',NULL,NULL"),
            ),
            None => (
                SEX,
                StoreCharacterService::SexChange,
                format!("NULL,{old},{new}"),
            ),
        };
        let binding = action
            .purchase_binding(QUOTE.as_bytes())
            .ok_or("character service binding")?;
        self.case
            .record(
                unit,
                offer_key,
                &binding,
                &format!(
                    "INSERT INTO game_store_character_service_reservations
                         (purchase_request_id,character_id,world_id,requested_name,old_sex,new_sex)
                     VALUES ('{{p}}','{{c}}','{{w}}',{values})"
                ),
            )
            .await
    }

    async fn state(&self, unit: Unit, state: i16) -> TestResult<bool> {
        self.holds(
            unit,
            &format!(
                "SELECT state={state} FROM game_store_character_service_reservations
                 WHERE purchase_request_id='{{p}}'"
            ),
        )
        .await
    }

    fn session(&self, revision: u64) -> TestResult<StoreServicePresence> {
        Ok(StoreServicePresence::Session {
            node: self.case.h.node.clone(),
            fence: fixture::fence(revision)?,
        })
    }

    async fn character_waits_for_its_session(&self) -> TestResult {
        let rename = || StoreServiceEffect::CharacterRename;
        let unit = Unit(100);
        self.reserve_character(unit, Some("Decided Hero"), (0, 0))
            .await?;
        for presence in [StoreServicePresence::Worker, self.session(7)?] {
            assert_eq!(
                self.deliver(unit, NAME, rename(), presence).await?,
                Err(StoreServiceWait::InSession)
            );
        }
        assert!(self.state(unit, 1).await?);
        assert!(
            self.holds(
                unit,
                &format!(
                    "SELECT NOT EXISTS (SELECT 1 FROM game_store_service_decisions
                         WHERE operation_id='{}')",
                    unit.operation()
                ),
            )
            .await?
        );
        // A refund does not wait.
        let delivery = self.case.intent(unit, &uid(CHARACTER), NAME, NAME)?;
        decided(
            self.case
                .decide_refund(&self.authority, &self.case.refund(unit)?, Some(&delivery))
                .await?,
            ServiceCode::Ok,
        )?;
        assert!(self.state(unit, 3).await?);
        let unit = Unit(105);
        self.reserve_character(unit, Some("Decided Hero"), (0, 0))
            .await?;
        decided(
            self.deliver(unit, NAME, rename(), self.session(1)?).await?,
            ServiceCode::Ok,
        )?;
        assert!(self.state(unit, 2).await?);
        // The retry of a session whose revision moved still reads the decision.
        let again = decided(
            self.deliver(unit, NAME, rename(), self.session(1)?).await?,
            ServiceCode::Ok,
        )?;
        assert!(!again.fresh);
        // It does so also when naming policy revision 2 refuses the name.
        self.case
            .force(
                unit,
                "UPDATE game_store_character_service_reservations SET requested_name='Gamemaster'
                 WHERE purchase_request_id='{p}'",
            )
            .await?;
        let refused_today = decided(
            self.deliver(unit, NAME, rename(), self.session(1)?).await?,
            ServiceCode::Ok,
        )?;
        assert!(!refused_today.fresh);
        assert_eq!(refused_today.receipt, again.receipt);
        assert!(
            self.holds(
                unit,
                "SELECT name='Decided Hero' AND character_revision=2 FROM game_character_roots
                 WHERE character_id='{c}'",
            )
            .await?
        );
        Ok(())
    }

    /// A rename that is not a service has no refund, so its delivery honours a name
    /// that was paid for before naming policy revision 2.
    async fn paid_name_is_delivered(&self) -> TestResult {
        let unit = Unit(140);
        self.reserve_character(unit, Some("Tutor"), (0, 0)).await?;
        let bytes = |text: &str| -> TestResult<[u8; 16]> {
            Ok(*sqlx::types::Uuid::parse_str(text)?.as_bytes())
        };
        let request = PurchaseRequest {
            purchase_request_id: bytes(&unit.purchase())?,
            account_id: bytes(&self.case.account)?,
            character_id: fixture::id(CHARACTER),
            binding: StoreCharacterService::Rename("Tutor".into())
                .purchase_binding(QUOTE.as_bytes())
                .ok_or("character service binding")?,
        };
        let plan = StoreCharacterServiceDelivery {
            identity: DeliveryIdentity {
                account_id: request.account_id,
                character_id: request.character_id,
                world_id: bytes(&self.case.world)?,
                fulfilment_unit_id: "paid-name".into(),
            },
            request,
            operation_id: bytes(&unit.operation())?,
        };
        let receipt = self
            .case
            .h
            .root
            .apply_store_character_service(
                &self.authority,
                &self.case.h.node,
                plan,
                fixture::fence(2)?,
            )
            .await
            .map_err(debug)?;
        assert_eq!(receipt.operation_id, unit.operation());
        assert!(self.state(unit, 2).await?);
        assert!(
            self.holds(
                unit,
                "SELECT name='Tutor' AND character_revision=3
                     AND EXISTS (SELECT 1 FROM store_delivery_receipts
                                 WHERE purchase_request_id='{p}')
                 FROM game_character_roots WHERE character_id='{c}'",
            )
            .await?
        );
        Ok(())
    }

    async fn character_changes_offline(&self) -> TestResult {
        let unit = Unit(110);
        self.case
            .force(
                unit,
                "UPDATE game_durability_reconnect_sessions SET session_state=3,current_transport_ref=NULL;
                 UPDATE game_durability_admission_account_guards
                     SET presence_character_id=NULL,holder_game_session_id=NULL;
                 UPDATE game_durability_admission_character_guards SET holder_game_session_id=NULL;
                 INSERT INTO game_character_name_reservations
                     (name_key,naming_policy_revision,character_id,reserved_at)
                 VALUES ('takenname',1,'{c}',0)",
            )
            .await?;
        let sex = || StoreServiceEffect::CharacterSexChange;
        self.reserve_character(unit, None, (2, 1)).await?;
        decided(
            self.deliver(unit, SEX, sex(), StoreServicePresence::Worker)
                .await?,
            ServiceCode::Ok,
        )?;
        // The Character already has the sex that this purchase reserved.
        let unit = Unit(115);
        self.reserve_character(unit, None, (2, 1)).await?;
        decided(
            self.deliver(unit, SEX, sex(), StoreServicePresence::Worker)
                .await?,
            ServiceCode::TargetIneligible,
        )?;
        assert!(self.state(unit, 3).await?);
        let unit = Unit(120);
        self.reserve_character(unit, Some("Taken Name"), (0, 0))
            .await?;
        decided(
            self.deliver(
                unit,
                NAME,
                StoreServiceEffect::CharacterRename,
                StoreServicePresence::Worker,
            )
            .await?,
            ServiceCode::NameUnavailable,
        )?;
        assert!(self.state(unit, 3).await?);
        assert!(
            self.holds(
                unit,
                "SELECT name='Tutor' AND sex=1 AND character_revision=4
                 FROM game_character_roots WHERE character_id='{c}'",
            )
            .await?
        );
        Ok(())
    }

    /// A purchase from before naming policy revision 2 can hold a name that it refuses.
    async fn refused_names_are_final(&self) -> TestResult {
        for (unit, name) in [(Unit(130), "Kurwa"), (Unit(135), "Gamemaster")] {
            self.reserve_character(unit, Some(name), (0, 0)).await?;
            decided(
                self.deliver(
                    unit,
                    NAME,
                    StoreServiceEffect::CharacterRename,
                    StoreServicePresence::Worker,
                )
                .await?,
                ServiceCode::NameUnavailable,
            )?;
            assert!(self.state(unit, 3).await?);
        }
        assert!(
            self.holds(
                Unit(135),
                "SELECT name='Tutor' AND character_revision=4
                     AND NOT EXISTS (SELECT 1 FROM game_character_name_reservations
                                     WHERE name_key IN ('kurwa','gamemaster'))
                 FROM game_character_roots WHERE character_id='{c}'",
            )
            .await?
        );
        Ok(())
    }

    async fn restored_session_does_not_block(&self) -> TestResult {
        let unit = Unit(125);
        self.case
            .force(
                unit,
                "UPDATE game_durability_reconnect_sessions SET session_state=2",
            )
            .await?;
        self.reserve_character(unit, Some("Restored Hero"), (0, 0))
            .await?;
        self.namelock(unit, 240).await?;
        let rename = || StoreServiceEffect::CharacterRename;
        assert_eq!(
            self.deliver(unit, NAME, rename(), StoreServicePresence::Worker)
                .await?,
            Err(StoreServiceWait::InSession)
        );
        assert!(!self.lifted(unit, 240).await?);
        decided(
            self.deliver(unit, NAME, rename(), StoreServicePresence::Restore)
                .await?,
            ServiceCode::Ok,
        )?;
        assert!(self.lifted(unit, 240).await?);
        Ok(())
    }

    async fn offline_rename_lifts_a_namelock(&self) -> TestResult {
        let unit = Unit(145);
        self.case
            .force(
                unit,
                "UPDATE game_durability_reconnect_sessions SET session_state=3",
            )
            .await?;
        self.namelock(unit, 241).await?;
        // A refused name keeps it.
        self.reserve_character(unit, Some("Taken Name"), (0, 0))
            .await?;
        let rename = |unit| {
            self.deliver(
                unit,
                NAME,
                StoreServiceEffect::CharacterRename,
                StoreServicePresence::Worker,
            )
        };
        decided(rename(unit).await?, ServiceCode::NameUnavailable)?;
        assert!(!self.lifted(unit, 241).await?);
        let unit = Unit(150);
        self.reserve_character(unit, Some("Unlocked Hero"), (0, 0))
            .await?;
        decided(rename(unit).await?, ServiceCode::Ok)?;
        assert!(self.lifted(unit, 241).await?);
        Ok(())
    }

    /// An active namelock whose stream id derives from `seed`.
    async fn namelock(&self, unit: Unit, seed: u8) -> TestResult {
        self.case
            .force(
                unit,
                &format!(
                    "INSERT INTO game_platform_enforcement_streams
                         (sanction_stream_id,decision_revision,profile,account_id,character_id,
                          state,effective_at_ms,admin_origin)
                     VALUES ('{}',1,'NAMELOCK','{{a}}','{{c}}','ACTIVE',1,true)",
                    uid(seed)
                ),
            )
            .await
    }

    /// The delivery of `unit` lifted this namelock.
    async fn lifted(&self, unit: Unit, seed: u8) -> TestResult<bool> {
        self.holds(
            unit,
            &format!(
                "SELECT s.state='REVOKED' AND EXISTS (
                     SELECT 1 FROM game_enforcement_namelock_rename_receipts r
                     WHERE r.sanction_stream_id=s.sanction_stream_id
                       AND r.decision_revision=s.decision_revision
                       AND r.store_operation_id='{}' AND r.rename_operation_id IS NULL)
                 FROM game_platform_enforcement_streams s WHERE s.sanction_stream_id='{}'",
                unit.operation(),
                uid(seed)
            ),
        )
        .await
    }
}
