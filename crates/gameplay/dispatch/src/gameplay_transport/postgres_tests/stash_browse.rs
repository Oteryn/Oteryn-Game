//! Global stash selection through the production fenced reader, beyond the first page.
use super::death_ml_loss_composed_fixtures::production_generation_with_pin;
use super::fixture::{Harness, debug, id, run};
use super::{TestResult, prepare_current_session};
use crate::domain::CharacterId;
use crate::durability::character_stash::{StashBrowseCatalogue, StashCatalogueEntry};
use crate::foundation::WorldId;
use oteryn_protocol_oteryn::stash::StashFilter;

#[test]
fn stash_global_filter_precedes_pagination_and_stock_order_is_stable() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario().map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "stash browse panicked")??;
    Ok(())
}
fn scenario() -> TestResult {
    run(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "stash_global_browse", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let character = CharacterId::from_bytes(id(41)).map_err(debug)?;
        let (controller, _) = production_generation_with_pin(world, "content-1")?;
        let native = controller
            .active()
            .and_then(|active| active.native_gameplay())
            .ok_or("native pin")?;
        // Historical balances can reference absent revisions. Administrative fixture
        // seeding avoids manufacturing conversion receipts; the production reader is unchanged.
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        for index in 0..40 {
            sqlx::query("INSERT INTO game_character_stash_balances(character_id,world_id,definition_key,definition_revision,quantity,last_entry_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,'r1',$4,game_character_uuid_v7())")
                .bind(id(41).as_slice()).bind(id(42).as_slice()).bind(format!("item.{index:03}"))
                .bind(i64::from(index+1)).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        // Resolve real item category and trader membership from the admitted book,
        // rather than accepting definition/category claims from the client.
        use crate::content::{
            ProjectV2ServiceOffer, ProjectV2ServiceOfferDirection, ReferenceItemField::Known,
            ReferenceItemType,
        };
        use crate::gameplay_transport::npc_talk::{NpcTalkBook, NpcTalkEntry};
        let rune = native.item_profiles().find(|record| matches!(&record.semantics.classification, Known(classification) if classification.item_type == Known(ReferenceItemType::Rune))).ok_or("rune profile")?;
        let offer = ProjectV2ServiceOffer {
            item: rune.authoring.item.clone(),
            direction: ProjectV2ServiceOfferDirection::BuyFromPlayer,
            unit_price: 1,
            currency: None,
            count: None,
            sub_type: None,
            parity_pending: false,
        };
        let book = NpcTalkBook::default().with(
            "npc.test",
            NpcTalkEntry::new("Sam", None).with_offers(vec![offer]),
        );
        let criteria = StashFilter {
            category: "RUNE".into(),
            trader: "sam".into(),
            ..Default::default()
        };
        let resolved =
            crate::gameplay_transport::stash::browse::catalogue(native, Some(&book), &criteria);
        assert!(
            resolved.entries.iter().any(|entry| entry.key
                == rune.production_definition.production_key
                && entry.matched)
        );
        assert_eq!(
            resolved
                .entries
                .iter()
                .filter(|entry| entry.matched)
                .count(),
            1
        );
        let absent = StashFilter {
            trader: "Absent trader".into(),
            ..criteria
        };
        assert!(
            !crate::gameplay_transport::stash::browse::catalogue(native, Some(&book), &absent)
                .entries
                .iter()
                .any(|entry| entry.matched)
        );
        let metadata = StashBrowseCatalogue {
            entries: (0..40)
                .map(|index| StashCatalogueEntry {
                    key: format!("item.{index:03}"),
                    revision: "r1".into(),
                    name: format!("Item {index:03}"),
                    matched: index >= 35,
                })
                .collect(),
            excluded_keys: Default::default(),
            key_fallback: true,
        };
        let filter = StashFilter {
            search: "last five".into(),
            include_marketability: true,
            stock_order: true,
            ..Default::default()
        };
        let (rows, more) = h
            .root
            .read_stash_filtered_page(&authority, character, 0, native, &filter, &metadata)
            .await
            .map_err(debug)?;
        assert!(!more);
        assert_eq!(
            rows.iter().map(|row| row.quantity).collect::<Vec<_>>(),
            vec![40, 39, 38, 37, 36]
        );
        assert!(rows.iter().all(|row| row.migration_required));
        assert!(rows.iter().all(|row| row.marketable == Some(false)));
        let (legacy, _) = h
            .root
            .read_stash_page(&authority, character, 0, native)
            .await
            .map_err(debug)?;
        assert!(!legacy.iter().any(|row| row.handle == rows[0].handle));
        assert!(legacy.iter().all(|row| row.marketable.is_none()));
        let (first, more) = h
            .root
            .read_stash_filtered_page(
                &authority,
                character,
                0,
                native,
                &StashFilter::default(),
                &metadata,
            )
            .await
            .map_err(debug)?;
        assert!(more);
        assert_eq!(first.len(), 32);
        let (second, more) = h
            .root
            .read_stash_filtered_page(
                &authority,
                character,
                1,
                native,
                &StashFilter::default(),
                &metadata,
            )
            .await
            .map_err(debug)?;
        assert!(!more);
        assert_eq!(second.len(), 8);
        assert_eq!(second[7].handle, rows[0].handle);
        for category in ["", "!delivery", "!imbuement", "!delivery;!imbuement"] {
            let historical = StashFilter {
                search: "ITEM.039".into(),
                category: category.into(),
                ..Default::default()
            };
            let catalogue =
                crate::gameplay_transport::stash::browse::catalogue(native, None, &historical);
            let (historical, more) = h
                .root
                .read_stash_filtered_page(&authority, character, 0, native, &historical, &catalogue)
                .await
                .map_err(debug)?;
            assert!(!more);
            assert_eq!(historical.len(), 1, "{category}");
            assert_eq!(historical[0].handle, rows[0].handle);
        }

        // A balance on a retired revision of a known material is still excluded by key.
        let material = oteryn_gameplay_items::imbuement::IMBUEMENT_RECIPES
            .iter()
            .flat_map(|recipe| recipe.materials.iter())
            .map(|&(key, _)| key)
            .next()
            .ok_or("imbuement material")?;
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO game_character_stash_balances(character_id,world_id,definition_key,definition_revision,quantity,last_entry_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,'retired-stash-revision',1,game_character_uuid_v7())")
            .bind(id(41).as_slice()).bind(id(42).as_slice()).bind(material)
            .execute(&mut *tx).await?;
        tx.commit().await?;
        for (category, expected) in [("", 1), ("!imbuement", 0)] {
            let filter = StashFilter {
                search: material.into(),
                category: category.into(),
                ..Default::default()
            };
            let catalogue =
                crate::gameplay_transport::stash::browse::catalogue(native, None, &filter);
            let (historical, more) = h
                .root
                .read_stash_filtered_page(&authority, character, 0, native, &filter, &catalogue)
                .await
                .map_err(debug)?;
            assert!(!more);
            assert_eq!(historical.len(), expected, "{category}");
        }
        Ok(())
    })
}
