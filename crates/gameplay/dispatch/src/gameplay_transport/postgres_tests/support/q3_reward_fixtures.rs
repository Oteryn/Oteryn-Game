use super::classic_quest_native_fixtures::{p, use_object, walk_to};
use super::fixture::Harness;
use super::l6_paradox_native_fixtures::at;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::UseDisposition;

pub(super) struct Route {
    pub(super) start: Position,
    pub(super) chest: Position,
    ordinal: u8,
    claim: &'static str,
    item: &'static str,
    quantity: u32,
    gate: Option<Position>,
}

// Independent expectations from the Crystal placements and RewardClaim recipes.
pub(super) fn route(name: &str) -> Option<Route> {
    Some(match name {
        "q3-iron-hammer" => Route {
            start: p(32429, 31940, 8),
            chest: p(32434, 31938, 8),
            ordinal: 1,
            claim: "oteryn:reward-claim.kv.ironhamer",
            item: "oteryn:item.tibia.i3310",
            quantity: 1,
            gate: None,
        },
        "q3-iron-ore" => Route {
            start: p(32530, 31870, 8),
            chest: p(32532, 31873, 8),
            ordinal: 1,
            claim: "oteryn:reward-claim.kv.ironore",
            item: "oteryn:item.tibia.i5880",
            quantity: 1,
            gate: None,
        },
        "q3-isle-of-the-mists" => Route {
            start: p(32851, 32336, 7),
            chest: p(32852, 32332, 7),
            ordinal: 2,
            claim: "oteryn:reward-claim.kv.isleofthemists",
            item: "oteryn:item.tibia.i3032",
            quantity: 1,
            gate: None,
        },
        "q3-knight-outfits" => Route {
            start: p(32863, 32519, 11),
            chest: p(32860, 32516, 11),
            ordinal: 1,
            claim: "oteryn:reward-claim.quest.u7_8.knight_outfits.ramsays_helmet_chest",
            item: "oteryn:item.tibia.i5924",
            quantity: 1,
            gate: Some(p(32860, 32517, 11)),
        },
        "q3-lone-medusa" => Route {
            start: p(32409, 32766, 1),
            chest: p(32406, 32764, 1),
            ordinal: 1,
            claim: "oteryn:reward-claim.quest.u8_5.lone_medusa",
            item: "oteryn:item.tibia.i3027",
            quantity: 4,
            gate: None,
        },
        _ => return None,
    })
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    route: Route,
) -> TestResult {
    assert_eq!(at(owner, admitted).await?, route.start);
    if let Some(gate) = route.gate {
        let outside = p(32860, 32518, 11);
        walk_to(owner, admitted, outside, 0).await?;
        assert_eq!(
            use_object(owner, admitted, gate, 1).await?,
            UseDisposition::Locked
        );
        const TRACK: &str = "oteryn:quest-progress/quest/u7_8/knight_outfits/ramsays_helmet_door";
        // The declared initial value is zero. Gregor's fang hand-in sets it to one.
        for (occurrence, value) in [(119, 0), (120, 1)] {
            super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
                h,
                owner,
                admitted,
                &[(TRACK.into(), value)],
                occurrence,
            )
            .await?;
            owner
                .refresh_quest_session(admitted.game_session_id, false)
                .await;
            if value == 0 {
                assert_eq!(
                    use_object(owner, admitted, gate, 1).await?,
                    UseDisposition::Locked
                );
                assert_eq!(at(owner, admitted).await?, outside);
            }
        }
        assert_eq!(
            use_object(owner, admitted, gate, 1).await?,
            UseDisposition::Committed
        );
        assert_eq!(at(owner, admitted).await?, gate);
    } else {
        walk_to(owner, admitted, route.chest, 1).await?;
    }
    assert_ne!(at(owner, admitted).await?, route.start);
    assert_eq!(
        use_object(owner, admitted, route.chest, route.ordinal).await?,
        UseDisposition::Committed
    );
    assert_eq!(
        use_object(owner, admitted, route.chest, route.ordinal).await?,
        UseDisposition::NothingToUse
    );
    owner.reload_quest_copy(admitted.game_session_id).await;
    assert_eq!(
        use_object(owner, admitted, route.chest, route.ordinal).await?,
        UseDisposition::NothingToUse
    );
    let claims: Vec<String> =
        sqlx::query_scalar("SELECT claim_production_key FROM game_reward_claims")
            .fetch_all(&h.pool)
            .await?;
    assert_eq!(claims, [route.claim]);
    let fence = admitted.item_fence.ok_or("reward fence")?;
    let bag = owner
        .root
        .read_character_backpack(owner.character, fence.character_id)
        .await
        .map_err(super::fixture::debug)?
        .ok_or("reward backpack")?;
    assert_eq!(bag.entries.len(), 1);
    let item = &bag.entries[0].item;
    assert_eq!(item.definition.production_key, route.item);
    assert_eq!(item.quantity, route.quantity);
    let receipts: Vec<bool> = sqlx::query_scalar(
        "SELECT item_instance_id = encode($1,'hex')::uuid FROM game_reward_claim_mint_receipts",
    )
    .bind(item.item_instance_id.as_slice())
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(receipts, [true], "one mint for the persisted stack");
    Ok(())
}
