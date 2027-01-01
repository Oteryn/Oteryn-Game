use super::*;
use crate::durability::item_mint_audit::check_content_key;

#[derive(Clone, PartialEq, Eq, Message)]
pub struct OneItemNpcPurchaseV1 {
    #[prost(string, tag = "1")]
    pub service_key: String,
    #[prost(bytes = "vec", tag = "2")]
    pub occurrence: Vec<u8>,
    #[prost(bytes = "vec", tag = "3")]
    pub atelier_proof: Vec<u8>,
}

#[derive(Clone, PartialEq, Eq, Message)]
pub struct OneItemQuestRewardPaymentV1 {
    #[prost(message, optional, tag = "1")]
    pub purchase: Option<OneItemNpcPurchaseV1>,
    #[prost(uint64, tag = "2")]
    pub fee_gold_units: u64,
    #[prost(bool, tag = "3")]
    pub include_bank: bool,
}

pub(super) fn check(value: &OneItemFeeBurnV1) -> Result<(), AuditError> {
    if let Some(
        FeeBurnCauseV1::ArenaEntry(cause)
        | FeeBurnCauseV1::HirelingService(cause)
        | FeeBurnCauseV1::PromotionPurchase(cause)
        | FeeBurnCauseV1::BlessingPurchase(cause)
        | FeeBurnCauseV1::NpcTravel(cause)
        | FeeBurnCauseV1::PreyListReroll(cause)
        | FeeBurnCauseV1::QuestAccessPurchase(cause)
        | FeeBurnCauseV1::TaskBoardTalisman(cause)
        | FeeBurnCauseV1::BosstiarySlot(cause),
    ) = value.cause.as_ref().and_then(|v| v.cause.as_ref())
        && !cause.atelier_proof.is_empty()
    {
        return Err(AuditError::InvalidInput);
    }
    match value.cause.as_ref().and_then(|value| value.cause.as_ref()) {
        Some(FeeBurnCauseV1::QuestRewardPayment(cause))
            if cause.fee_gold_units == value.fee_gold_units
                && (1..=1_000_000_000_000).contains(&cause.fee_gold_units)
                && (cause.include_bank || value.bank_debit.is_none()) => {
            let purchase = cause.purchase.as_ref().ok_or(AuditError::InvalidInput)?;
            if !super::super::quest_state::npc_program::valid_quest_fee_key(
                &purchase.service_key, cause.fee_gold_units, cause.include_bank,
            ) {
                return Err(AuditError::InvalidInput);
            }
            check_content_key(&purchase.service_key)?;
            if purchase.atelier_proof.is_empty() { return Err(AuditError::InvalidInput); }
            super::atelier_cause::check_switch(purchase, value)
        }
        Some(FeeBurnCauseV1::ArenaEntry(cause)) if cause.service_key == "oteryn:service.svargrond-arena.entry" && super::super::arena_match::donor::FEES.contains(&value.fee_gold_units) => check_uuid_v7(&cause.occurrence),
        Some(FeeBurnCauseV1::BosstiarySlot(cause))
            if cause.service_key == "oteryn:bosstiary.slot_remove"
                && (100000..=76000000).contains(&value.fee_gold_units)
                && (value.fee_gold_units + 500000).is_multiple_of(300000) => check_uuid_v7(&cause.occurrence),
        Some(FeeBurnCauseV1::TaskBoardTalisman(cause))
            if cause.service_key == "oteryn:taskboard.talisman"
                && value.fee_gold_units == PRICES.talisman =>
        {
            check_uuid_v7(&cause.occurrence)
        }
        Some(FeeBurnCauseV1::Forge(cause)) => {
            let proof=crate::durability::character_forge_dust::live::audit::decode(&cause.proof)?;
            if !(1..=4).contains(&proof.operation) || proof.character!=value.character_id || proof.world!=value.world_id || proof.gold_spent!=value.fee_gold_units {
                return Err(AuditError::InvalidInput);
            }
            Ok(())
        }
        Some(FeeBurnCauseV1::QuestAccessPurchase(cause))
            if cause.service_key=="oteryn:service.quest.rotten-blood.access"
                && value.fee_gold_units==oteryn_gameplay_quests::quest::rotten_blood::ACCESS_PRICE => {
            check_uuid_v7(&cause.occurrence)
        }
        Some(FeeBurnCauseV1::HirelingService(cause)) if cause.service_key.starts_with("oteryn:service.hireling.") && value.fee_gold_units > 0 => { check_content_key(&cause.service_key)?; check_uuid_v7(&cause.occurrence) },
        Some(FeeBurnCauseV1::PreyListReroll(cause)) if ["oteryn:prey.list_reroll.1","oteryn:prey.list_reroll.2","oteryn:prey.list_reroll.3"].contains(&cause.service_key.as_str()) && value.fee_gold_units>0 && value.fee_gold_units.is_multiple_of(200) => check_uuid_v7(&cause.occurrence),
        Some(FeeBurnCauseV1::PreyListReroll(cause)) if ["oteryn:prey.pick_again.1","oteryn:prey.pick_again.2","oteryn:prey.pick_again.3"].contains(&cause.service_key.as_str()) && value.fee_gold_units > 0 => check_uuid_v7(&cause.occurrence),
        Some(FeeBurnCauseV1::MarketFee(cause))
            if (20..=1_000_000).contains(&value.fee_gold_units)
                && value.lines.is_empty()
                && value.change.is_empty()
                && value.bank_debit.is_some() =>
        {
            check_uuid_v7(&cause.offer)?;
            check_uuid_v7(&cause.occurrence)
        }
        Some(FeeBurnCauseV1::AreaDonation(cause))
            if (1..=1024).contains(&cause.area)
                && cause.world == value.world_id
                && (1..=10_000_000).contains(&value.fee_gold_units) =>
        {
            check_uuid_v7(&cause.world)?;
            check_uuid_v7(&cause.occurrence)
        }
        Some(FeeBurnCauseV1::NpcRepair(repair))
            if value.fee_gold_units == u64::from(PRICES.repair)
                && value.lines.len() <= 19
                && repair.before.as_ref().is_some_and(|item| {
                    item.world_id == value.world_id
                        && value.lines.iter().all(|line| {
                            line.before
                                .as_ref()
                                .is_none_or(|coin| coin.item_instance_id != item.item_instance_id)
                        })
                        && value.change.iter().all(|line| {
                            line.after
                                .as_ref()
                                .is_none_or(|coin| coin.item_instance_id != item.item_instance_id)
                        })
                }) =>
        {
            super::repair_cause::check(repair)
        }
        Some(FeeBurnCauseV1::Imbuement(imbuement))
            // Immutable V1 events retain their original tier price. New commands are
            // checked against the current fee by item_imbuement and migration 0298.
            if (imbuement.fee_gold_units() == Some(value.fee_gold_units)
                || matches!(
                    (imbuement.action, imbuement.tier, value.fee_gold_units),
                    (super::imbuement_cause::IMBUEMENT_ACTION_APPLY, 1, 5_000)
                        | (super::imbuement_cause::IMBUEMENT_ACTION_APPLY, 2, 30_000)
                        | (super::imbuement_cause::IMBUEMENT_ACTION_APPLY, 3, 200_000)
                ))
                && value.lines.len() <= super::imbuement_cause::IMBUEMENT_FEE_INPUTS_MAX
                && imbuement
                    .item
                    .as_ref()
                    .is_some_and(|item| item.world_id == value.world_id)
                && imbuement.item_ids().all(|id| {
                    value.lines.iter().all(|line| {
                        line.before
                            .as_ref()
                            .is_none_or(|coin| coin.item_instance_id != id)
                    }) && value.change.iter().all(|line| {
                        line.after
                            .as_ref()
                            .is_none_or(|coin| coin.item_instance_id != id)
                    })
                }) =>
        {
            super::imbuement_cause::check(imbuement)
        }
        Some(FeeBurnCauseV1::CharmUnassign(cause)) => {
            CharmKey::new(cause.charm_key.clone()).map_err(|_| AuditError::InvalidInput)?;
            check_uuid_v7(&cause.occurrence)
        }
        Some(FeeBurnCauseV1::PromotionPurchase(cause))
            if cause.service_key.starts_with("oteryn:service.promotion.")
                && value.bank_debit.is_none()
                && value.fee_gold_units
                    == oteryn_gameplay_progression::promotion::PROMOTION_PRICE =>
        {
            check_content_key(&cause.service_key)?;
            check_uuid_v7(&cause.occurrence)
        }
        Some(FeeBurnCauseV1::NpcTravel(cause))
            if cause.service_key.starts_with("oteryn:service.travel.")
                && value.fee_gold_units <= 1_000_000 =>
        {
            check_content_key(&cause.service_key)?;
            check_uuid_v7(&cause.occurrence)
        }
        Some(FeeBurnCauseV1::BlessingPurchase(cause))
            if cause.service_key.starts_with("oteryn:service.blessing.") =>
        {
            check_content_key(&cause.service_key)?;
            check_uuid_v7(&cause.occurrence)
        }
        Some(FeeBurnCauseV1::GemReveal(cause))
            if cause.service_key == "oteryn:atelier.reveal" && PRICES.reveal.contains(&value.fee_gold_units) => atelier_cause::check(cause,value,"Reveal"),
        Some(FeeBurnCauseV1::GemSwitchDomain(cause))
            if cause.service_key == "oteryn:atelier.switch_domain" && PRICES.switch_domain.contains(&value.fee_gold_units) => atelier_cause::check_switch(cause,value),
        Some(FeeBurnCauseV1::GemGradeUp(cause))
            if cause.service_key == "oteryn:atelier.grade_up" && PRICES.grade_up.contains(&value.fee_gold_units) => atelier_cause::check(cause,value,"GradeUp"),
        Some(FeeBurnCauseV1::GemReshape(cause))
            if cause.service_key == "oteryn:atelier.reshape" && PRICES.reshape.contains(&value.fee_gold_units) => atelier_cause::check(cause,value,"Reshape"),
        _ => Err(AuditError::InvalidInput),
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PurchaseFees {
    pub(super) reveal: [u64; 3],
    switch_domain: [u64; 3],
    pub(super) grade_up: [u64; 5],
    pub(super) reshape: [u64; 3],
    talisman: u64,
    pub(super) repair: u32,
    pub(super) repair_ms: u64,
    pub(super) broken: &'static str,
    pub(super) repaired: &'static str,
    // Selector, price index, fragment count and fragment item.
    pub(super) reshape_materials: [(u64, usize, u64, &'static str); 3],
    pub(super) grade_up_materials: [(&'static str, usize, u64, &'static str); 6],
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub(super) static PRICES: std::sync::LazyLock<PurchaseFees> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/services/crafting/purchase-fees.json"
    ))
    .expect("invalid services/crafting/purchase-fees.json")
});

#[test]
fn loads_prices() {
    assert!(
        PRICES
            .reshape_materials
            .iter()
            .all(|row| row.1 < PRICES.reshape.len())
            && PRICES
                .grade_up_materials
                .iter()
                .all(|row| row.1 < PRICES.grade_up.len())
            && PRICES.broken != PRICES.repaired
    );
}

#[cfg(test)]
mod task_board_tests {
    use super::*;

    #[test]
    fn historical_task_board_fee_accepts_only_the_talisman_price_and_closed_cause() {
        let mut id = vec![1; 16];
        id[6] = 0x71;
        id[8] = 0x81;
        let cause = OneItemNpcPurchaseV1 {
            service_key: "oteryn:taskboard.talisman".into(),
            occurrence: id,
            atelier_proof: Vec::new(),
        };
        let value = |cause, price| OneItemFeeBurnV1 {
            cause: Some(OneItemFeeBurnCauseV1 {
                cause: Some(FeeBurnCauseV1::TaskBoardTalisman(cause)),
            }),
            fee_gold_units: price,
            ..Default::default()
        };
        assert_eq!(check(&value(cause.clone(), 5_000)), Ok(()));
        for price in [0, 4_999, 5_001, 50_000] {
            assert_eq!(
                check(&value(cause.clone(), price)),
                Err(AuditError::InvalidInput)
            );
        }
        for broken in [
            OneItemNpcPurchaseV1 {
                service_key: "oteryn:taskboard.expansion".into(),
                ..cause.clone()
            },
            OneItemNpcPurchaseV1 {
                occurrence: vec![0; 16],
                ..cause.clone()
            },
            OneItemNpcPurchaseV1 {
                atelier_proof: vec![1],
                ..cause
            },
        ] {
            assert_eq!(check(&value(broken, 5_000)), Err(AuditError::InvalidInput));
        }
    }
}

#[cfg(test)]
mod rotten_access_tests {
    use super::*;

    #[test]
    fn rotten_access_fee_is_closed_to_exact_source_price_and_empty_extra_proof() {
        let mut occurrence = vec![1; 16];
        occurrence[6] = 0x70;
        occurrence[8] = 0x80;
        let cause = OneItemNpcPurchaseV1 {
            service_key: "oteryn:service.quest.rotten-blood.access".into(),
            occurrence,
            atelier_proof: Vec::new(),
        };
        let valid = OneItemFeeBurnV1 {
            cause: Some(OneItemFeeBurnCauseV1 {
                cause: Some(FeeBurnCauseV1::QuestAccessPurchase(cause.clone())),
            }),
            fee_gold_units: 5_000_000,
            ..Default::default()
        };
        assert!(check(&valid).is_ok());
        for price in [0, 4_999_999, 5_000_001] {
            let mut value = valid.clone();
            value.fee_gold_units = price;
            assert!(check(&value).is_err());
        }
        for case in 0..3 {
            let mut bad = cause.clone();
            match case {
                0 => bad.service_key = "oteryn:service.quest.other".into(),
                1 => bad.occurrence = vec![0; 16],
                _ => bad.atelier_proof = vec![1],
            }
            let mut value = valid.clone();
            value.cause = Some(OneItemFeeBurnCauseV1 {
                cause: Some(FeeBurnCauseV1::QuestAccessPurchase(bad)),
            });
            assert!(check(&value).is_err());
        }
        let wire = OneItemFeeBurnCauseV1 {
            cause: Some(FeeBurnCauseV1::QuestAccessPurchase(cause)),
        };
        // Internal type-2 audit tag15 is appended without changing older sources.
        assert_eq!(wire.encode_to_vec().first(), Some(&122));
        assert_eq!(
            OneItemFeeBurnCauseV1::decode(wire.encode_to_vec().as_slice()),
            Ok(wire)
        );
        let task_board = OneItemFeeBurnCauseV1 {
            cause: Some(FeeBurnCauseV1::TaskBoardTalisman(OneItemNpcPurchaseV1 {
                service_key: "oteryn:taskboard.talisman".into(),
                occurrence: vec![1; 16],
                atelier_proof: Vec::new(),
            })),
        };
        assert_eq!(task_board.encode_to_vec().first(), Some(&106));
        assert_eq!(
            OneItemFeeBurnCauseV1::decode(task_board.encode_to_vec().as_slice()),
            Ok(task_board)
        );
    }
}
