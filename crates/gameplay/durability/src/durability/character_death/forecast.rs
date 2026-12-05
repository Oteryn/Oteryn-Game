//! Read normal-death facts and observe the session fence in one advisory snapshot.
use super::{adventurer, promotion};
use crate::domain::death::{
    AMULET_OF_LOSS_BLESSINGS_EXCLUSIVE, CONTAINER_LOSS_PER_MILLE, EQUIPMENT_LOSS_PER_MILLE,
    DeathExperienceRule, ITEM_LOSS_EXEMPT_MAX_LEVEL, death_experience_loss,
    death_experience_loss_with_world_rule,
};
use crate::durability::{
    DurabilityError, DurabilityRoot,
    character_authority::{ReconciledCharacterAuthority, observe_recovery_fence},
    character_progression::{
        CharacterProgressionError, CurrentCharacterGameplayFence, observe_item_only_fence,
    },
    db::begin_observation_transaction,
    runtime_scope_assignment::NodeIncarnationProof,
    spell_field_policy::{FieldWorldType, read_world_field_policy_in_transaction},
};
use oteryn_gameplay_combat_rules::pvp::death::{
    BlessingDisposition, TWIST_OF_FATE_KEY, blessing_disposition,
};
use oteryn_protocol_oteryn::cyclopedia_character::protection::{Consumption, Forecast, Scenario};
use oteryn_simulation_determinism::ExactI64;
use sqlx::Row;
#[derive(Clone, Copy)]
struct Facts {
    observed: u64,
    level: u32,
    experience: u64,
    regular: u8,
    twist: bool,
    promoted: bool,
    skulled: bool,
    has_vocation: bool,
    amulet: bool,
    adventurer: bool,
    world: Option<FieldWorldType>,
}
fn project(f: Facts) -> Result<Forecast, DurabilityError> {
    let experience = ExactI64::new(
        i64::try_from(f.experience).map_err(|_| DurabilityError::InvalidStoredState)?,
    );
    let scenario = |pvp: bool| -> Result<Scenario, DurabilityError> {
        let rule = if pvp {
            f.world.map_or(DeathExperienceRule::Standard, FieldWorldType::death_experience_rule)
        } else {
            DeathExperienceRule::Standard
        };
        let raw = death_experience_loss_with_world_rule(
            f.level, experience, f.regular, f.promoted, 0, rule,
        ).map_err(|_| DurabilityError::InvalidStoredState)?;
        let loss = raw.min(u128::from(f.experience)) as u64;
        let retro = f.world.map(FieldWorldType::combat_type).filter(|world| world.is_retro());
        let skulled = f.skulled && !(pvp && retro.is_some_and(|world| world.is_hardcore()));
        let protected = pvp && f.adventurer;
        let exempt = f.level <= ITEM_LOSS_EXEMPT_MAX_LEVEL || !f.has_vocation || protected;
        let amulet =
            !exempt && !skulled && f.amulet && f.regular < AMULET_OF_LOSS_BLESSINGS_EXCLUSIVE;
        let (gear, bag) = if exempt || amulet {
            (0, 0)
        } else if skulled {
            (1000, 1000)
        } else {
            let step = usize::from(f.regular.min(5));
            (
                EQUIPMENT_LOSS_PER_MILLE[step],
                CONTAINER_LOSS_PER_MILLE[step],
            )
        };
        let consumption = match blessing_disposition(
            pvp,
            skulled,
            protected,
            usize::from(f.regular),
            f.twist && retro.is_none(),
        ) {
            BlessingDisposition::KeepAll => Consumption::Keep,
            BlessingDisposition::ConsumeRegular => Consumption::Regular,
            BlessingDisposition::ConsumeTwist => Consumption::Twist,
        };
        Ok(Scenario {
            experience_lost: if protected { 0 } else { loss },
            equipment_per_mille: gear,
            container_per_mille: bag,
            consumption,
            amulet_consumed: amulet,
        })
    };
    Ok(Forecast {
        observed_at_unix_ms: f.observed,
        level: f.level,
        experience: f.experience,
        regular_blessings: f.regular,
        twist: f.twist,
        promotion_benefit: f.promoted,
        red_or_black: f.skulled,
        adventurer: f.adventurer,
        pve: scenario(false)?,
        pvp: f.world.filter(|world| *world != FieldWorldType::NoPvp).map(|_| scenario(true)).transpose()?,
    })
}
impl DurabilityRoot {
    pub async fn read_death_forecast(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        premium: bool,
    ) -> Result<Forecast, CharacterProgressionError> {
        self.read_protection_snapshot(authority, node, fence, premium, false)
            .await
            .map(|snapshot| snapshot.forecast)
    }

    pub async fn read_blessings_dialog(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        premium: bool,
    ) -> Result<
        oteryn_protocol_oteryn::cyclopedia_character::blessings_dialog::Snapshot,
        CharacterProgressionError,
    > {
        self.read_protection_snapshot(authority, node, fence, premium, true)
            .await
    }

    pub async fn read_blessings_holdings(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
    ) -> Result<Vec<oteryn_protocol_oteryn::cyclopedia_character::blessings_dialog::Holding>, CharacterProgressionError> {
        use oteryn_gameplay_content::content::blessing_catalogue::BlessingCatalogue;
        use oteryn_protocol_oteryn::cyclopedia_character::blessings_dialog::{
            ADVENTURERS_BLESSING_KEY, Eligibility, Holding,
        };
        let recovery = authority.record_for(self).map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        let node = node.clone();
        let root = self.clone();
        let catalogue = BlessingCatalogue::load().map_err(|_| DurabilityError::InvalidStoredState)?;
        self.try_issue_semantic_pass()?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_observation_transaction(holder, deadline).await?;
            observe_recovery_fence(&mut tx, &recovery).await?;
            if observe_item_only_fence(&mut tx, &fence.item_fence(), &node).await?.is_err() {
                return Ok(Err(CharacterProgressionError::AuthorityRejected));
            }
            let policy = read_world_field_policy_in_transaction(
                &mut tx,
                &root,
                fence.runtime_scope,
                fence.scope_ownership_generation.get(),
            ).await?;
            let mode = policy.map(|policy| policy.bind(&tx).mode());
            let level = u32::try_from(sqlx::query_scalar::<_, i64>(
                "SELECT level FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid",
            ).bind(fence.character_id.as_bytes().as_slice()).fetch_one(&mut *tx).await?)
                .map_err(|_| DurabilityError::InvalidStoredState)?;
            let adventurer = if mode == Some(FieldWorldType::Pvp) {
                adventurer::applies(&mut tx, &root, fence, level, true).await?
            } else {
                false
            };
            let keys: Vec<_> = catalogue.blessings.iter().map(|blessing| blessing.storage_key.clone()).collect();
            let rows: Vec<(String, bool, i16)> = sqlx::query_as(
                "SELECT known.key, held.blessing_key IS NOT NULL, LEAST(COALESCE(store.copies, 0), 255)::smallint
                   FROM unnest($2::text[]) AS known(key)
              LEFT JOIN game_character_blessings held
                     ON held.character_id=encode($1,'hex')::uuid AND held.blessing_key=known.key
              LEFT JOIN game_character_store_blessing_copies store
                     ON store.character_id=encode($1,'hex')::uuid AND store.blessing_key=known.key
               ORDER BY known.key COLLATE \"C\""
            ).bind(fence.character_id.as_bytes().as_slice()).bind(&keys).fetch_all(&mut *tx).await?;
            let mut holdings = rows.into_iter().map(|(key, held, copies)| {
                let blessing = catalogue.blessings.iter().find(|blessing| blessing.storage_key == key)
                    .ok_or(DurabilityError::InvalidStoredState)?;
                let eligible = if blessing.storage_key == TWIST_OF_FATE_KEY {
                    mode.is_none_or(|mode| !mode.combat_type().is_retro())
                } else if blessing.premium {
                    true
                } else {
                    mode.is_some_and(|mode| mode != FieldWorldType::PvpEnforced)
                };
                Ok(Holding { key, held, store_copies: u8::try_from(copies).map_err(|_| DurabilityError::InvalidStoredState)?, eligibility: Some(Eligibility { eligible, active: held }) })
            }).collect::<Result<Vec<_>, DurabilityError>>()?;
            holdings.push(Holding {
                key: ADVENTURERS_BLESSING_KEY.into(),
                held: false,
                store_copies: 0,
                eligibility: Some(Eligibility { eligible: adventurer, active: adventurer }),
            });
            holdings.sort_by(|left, right| left.key.cmp(&right.key));
            tx.rollback().await?;
            Ok(Ok(holdings))
        })).await?
    }

    async fn read_protection_snapshot(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        premium: bool,
        history_requested: bool,
    ) -> Result<
        oteryn_protocol_oteryn::cyclopedia_character::blessings_dialog::Snapshot,
        CharacterProgressionError,
    > {
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        let node = node.clone();
        let root = self.clone();
        self.try_issue_semantic_pass()?.run(move|holder,deadline|Box::pin(async move {
            let mut tx=begin_observation_transaction(holder,deadline).await?;observe_recovery_fence(&mut tx,&recovery).await?;
            if observe_item_only_fence(&mut tx,&fence.item_fence(),&node).await?.is_err(){return Ok(Err(CharacterProgressionError::AuthorityRejected));}
            let row=sqlx::query("SELECT p.level,p.total_experience,b.vocation, \
                ARRAY(SELECT blessing_key FROM game_character_blessings WHERE character_id=p.character_id ORDER BY blessing_key LIMIT 9) AS held, \
                EXISTS(SELECT 1 FROM game_character_pvp_state WHERE character_id=p.character_id AND skull>0 AND skull_until>clock_timestamp()) AS skulled, \
                EXISTS(SELECT 1 FROM game_character_equipment_slots s JOIN game_item_instances i USING(item_instance_id) WHERE s.character_id=p.character_id AND s.slot=7 AND i.definition_family='Item' AND i.definition_production_key='oteryn:item.tibia.i3057') AS amulet, \
                floor(extract(epoch FROM clock_timestamp())*1000)::bigint AS observed \
                FROM game_character_progression_state p LEFT JOIN game_character_build_state b USING(character_id) WHERE p.character_id=encode($1,'hex')::uuid")
                .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&mut *tx).await?;
            let narrow=||DurabilityError::InvalidStoredState;
            let level=u32::try_from(row.try_get::<i64,_>("level")?).map_err(|_|narrow())?;
            let held:Vec<String>=row.try_get("held")?;let twist=held.iter().any(|key|key==TWIST_OF_FATE_KEY);
            let regular=u8::try_from(held.len()-usize::from(twist)).map_err(|_|narrow())?;
            let promoted=promotion::benefit(&mut tx,fence.character_id,premium).await?;
            let channel=matches!(fence.runtime_scope,crate::foundation::RuntimeScopeRefV1::Channel{..});
            let world = if channel {
                // An unavailable policy cannot assert a player-death protection benefit.
                match read_world_field_policy_in_transaction(&mut tx, &root, fence.runtime_scope, fence.scope_ownership_generation.get()).await {
                    Ok(policy) => policy.map(|p| p.bind(&tx).mode()),
                    Err(DurabilityError::Unavailable) => None,
                    Err(error) => return Err(error),
                }
            } else { None };
            let protected=if world==Some(FieldWorldType::Pvp) {adventurer::applies(&mut tx,&root,fence,level,true).await?}else{false};
            let vocation:Option<String>=row.try_get("vocation")?;
            let value=project(Facts {observed:u64::try_from(row.try_get::<i64,_>("observed")?).map_err(|_|narrow())?,level,experience:u64::try_from(row.try_get::<i64,_>("total_experience")?).map_err(|_|narrow())?,regular,twist,promoted,skulled:row.try_get("skulled")?,has_vocation:vocation.as_deref().is_some_and(|v|v!=crate::durability::character_build::NO_VOCATION),amulet:row.try_get("amulet")?,adventurer:protected,world})?;
            use oteryn_protocol_oteryn::cyclopedia_character::blessings_dialog::{HistoryEntry, Snapshot};
            let mut history = Vec::new();
            if history_requested {
                // Both receipt tables have a (character_id, committed_character_revision)
                // unique index. Bound each source before combining the newest revisions.
                let rows = sqlx::query("SELECT committed_at, acquired, blessings FROM ( \
                    (SELECT committed_character_revision, committed_at, true AS acquired, \
                     COALESCE(blessing_keys, ARRAY[blessing_key]) AS blessings \
                     FROM game_character_npc_purchase_receipts \
                     WHERE character_id=encode($1,'hex')::uuid AND cause_kind=3 \
                     ORDER BY committed_character_revision DESC LIMIT 20) UNION ALL \
                    (SELECT committed_character_revision, committed_at, false AS acquired, \
                     ARRAY(SELECT k FROM unnest(blessings_before) k WHERE NOT k=ANY(blessings_after) ORDER BY k COLLATE \"C\") AS blessings \
                     FROM game_character_death_receipts \
                     WHERE character_id=encode($1,'hex')::uuid AND blessings_before<>blessings_after \
                     ORDER BY committed_character_revision DESC LIMIT 20)) events \
                     ORDER BY committed_character_revision DESC LIMIT 20")
                    .bind(fence.character_id.as_bytes().as_slice()).fetch_all(&mut *tx).await?;
                for row in rows {
                    let mut blessings: Vec<String> = row.try_get("blessings")?;
                    blessings.sort();
                    history.push(HistoryEntry {
                        at_unix_ms: u64::try_from(row.try_get::<i64,_>("committed_at")?).map_err(|_| narrow())?,
                        acquired: row.try_get("acquired")?,
                        blessings,
                    });
                }
            }
            // Use the settlement calculator before XP capping, rather than maintaining
            // a separate blessing/promotion percentage rule in this read projection.
            let baseline = death_experience_loss(level, 0, false).map_err(|_| narrow())?;
            let reduced_loss = death_experience_loss(level, regular, promoted).map_err(|_| narrow())?;
            let protection = baseline.checked_sub(reduced_loss).and_then(|saved| saved.checked_mul(100))
                .and_then(|saved| saved.checked_div(baseline)).ok_or_else(narrow)?;
            let snapshot = Snapshot {
                forecast: value,
                blessings: held,
                experience_protection_percent: u8::try_from(protection).map_err(|_| narrow())?,
                skill_protection_percent: 100,
                history,
            };
            if snapshot.encode().is_none() { return Err(DurabilityError::InvalidStoredState); }
            tx.rollback().await.map_err(DurabilityError::from)?;Ok(Ok(snapshot))
        })).await?
    }
}
#[cfg(test)]
#[path = "forecast_tests.rs"]
mod tests;
