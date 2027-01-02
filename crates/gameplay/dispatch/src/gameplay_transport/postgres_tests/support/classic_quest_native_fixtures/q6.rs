//! Reward-access journeys of the Q6 batch: Six Rubies, Spike Sword, Stealth Ring, Studded
//! Legs and Studded Shield. No door, key, level, lever or storage gate guards these claims in
//! the content (the five definitions list no gates) or in the pinned World, so each route
//! covers the real map access instead: the Thais hole descent, the Darashia pyramid stairs,
//! and a walk over the pinned tiles to every source claim.
use super::*;

struct Claim {
    at: Position,
    ordinal: u8,
    claim: &'static str,
    item: &'static str,
    count: i64,
    // The backpack total of `item` once this claim has landed.
    held: i64,
}

pub(super) fn start(route: &str) -> Option<Position> {
    Some(match route {
        "q6-six-rubies" => p(32362, 32262, 11),
        "q6-spike-sword" => p(32567, 32091, 12),
        "q6-stealth-ring" => p(33308, 32283, 12),
        "q6-studded-legs" => p(32000, 32137, 3),
        "q6-studded-shield" => p(32163, 32160, 7),
        _ => return None,
    })
}

pub(super) fn sites(route: &str) -> Option<&'static [(u16, u16)]> {
    Some(match route {
        "q6-six-rubies" => &[(32371, 32262), (32361, 32265)],
        "q6-spike-sword" => &[(32568, 32085)],
        "q6-stealth-ring" => &[(33315, 32277), (33308, 32282)],
        "q6-studded-legs" => &[(32005, 32139)],
        "q6-studded-shield" => &[(32172, 32169), (31983, 32193)],
        _ => return None,
    })
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    route: &str,
) -> TestResult {
    match route {
        "q6-six-rubies" => {
            // The Thais hole drops into the ruby cave. Fire fields cover the cave floor, so the
            // claim walk starts on the clear row beside the hole tile.
            walk_to(owner, admitted, p(32361, 32264, 11), 0).await?;
            step(owner, admitted, StepDirection::South).await?;
            assert_eq!(at(owner, admitted).await?, p(32361, 32265, 12));
            relocate(owner, admitted, p(32368, 32262, 12)).await?;
            // The fire field on the chest closes it. quest_full_six_rubies burns a Destroy Field
            // rune here; this route takes the field away itself and goes on to the claim.
            let chest = p(32371, 32262, 12);
            walk_to(owner, admitted, chest, 1).await?;
            assert_eq!(
                use_object(owner, admitted, chest, 0).await?,
                UseDisposition::NothingToUse
            );
            remove_field(owner, chest)?;
            claim(
                owner,
                admitted,
                h,
                &Claim {
                    at: p(32371, 32262, 12),
                    ordinal: 0,
                    claim: "oteryn:reward-claim.kv.sixrubies",
                    item: "oteryn:item.tibia.i3030",
                    count: 6,
                    held: 6,
                },
            )
            .await
        }
        "q6-spike-sword" => {
            claim(
                owner,
                admitted,
                h,
                &Claim {
                    at: p(32568, 32085, 12),
                    ordinal: 1,
                    claim: "oteryn:reward-claim.kv.spikesword",
                    item: "oteryn:item.tibia.i3271",
                    count: 1,
                    held: 1,
                },
            )
            .await
        }
        "q6-stealth-ring" => {
            // The coffin floor admits only a character that entered the pyramid at its top.
            relocate(owner, admitted, p(33313, 32281, 7)).await?;
            step(owner, admitted, StepDirection::West).await?;
            assert_eq!(at(owner, admitted).await?, p(33312, 32282, 8));
            relocate(owner, admitted, p(33308, 32283, 12)).await?;
            // The pyramid stairs climb from the lower floor into the coffin chamber.
            for (at_coffin, claim_key, item) in [
                (
                    p(33315, 32277, 11),
                    "oteryn:reward-claim.kv.stealhring1",
                    "oteryn:item.tibia.i3084",
                ),
                (
                    p(33315, 32282, 11),
                    "oteryn:reward-claim.kv.stealhring2",
                    "oteryn:item.tibia.i3049",
                ),
            ] {
                claim(
                    owner,
                    admitted,
                    h,
                    &Claim {
                        at: at_coffin,
                        ordinal: 1,
                        claim: claim_key,
                        item,
                        count: 1,
                        held: 1,
                    },
                )
                .await?;
            }
            assert_eq!(at(owner, admitted).await?.floor, -11);
            Ok(())
        }
        "q6-studded-legs" => {
            claim(
                owner,
                admitted,
                h,
                &Claim {
                    at: p(32005, 32139, 3),
                    ordinal: 2,
                    claim: "oteryn:reward-claim.kv.honeyflower",
                    item: "oteryn:item.tibia.i2984",
                    count: 1,
                    held: 1,
                },
            )
            .await
        }
        "q6-studded-shield" => {
            let account = super::super::fixture::id(40);
            owner.release_premium(account, admitted.game_session_id);
            claim(
                owner,
                admitted,
                h,
                &Claim {
                    at: p(32172, 32169, 7),
                    ordinal: 2,
                    claim: "oteryn:reward-claim.kv.bananafree",
                    item: "oteryn:item.tibia.i3587",
                    count: 1,
                    held: 1,
                },
            )
            .await?;
            owner.admit_premium(account, admitted.game_session_id);
            // The second palm stands on a separate platform; the fixture lands there.
            relocate(owner, admitted, p(31982, 32195, 5)).await?;
            claim(
                owner,
                admitted,
                h,
                &Claim {
                    at: p(31983, 32193, 5),
                    ordinal: 2,
                    claim: "oteryn:reward-claim.kv.bananapremium",
                    item: "oteryn:item.tibia.i3587",
                    count: 1,
                    held: 2,
                },
            )
            .await
        }
        _ => Err("classic quest dispatch route".into()),
    }
}

// Claim once, be refused on the replay, then read the durable state back and refuse again.
async fn claim(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    claim: &Claim,
) -> TestResult {
    walk_to(owner, admitted, claim.at, 1).await?;
    reward(owner, admitted, claim.at, claim.ordinal).await?;
    reload(owner, admitted, h, claim).await?;
    assert_eq!(
        use_object(owner, admitted, claim.at, claim.ordinal).await?,
        UseDisposition::NothingToUse,
        "{} stays claimed after the reload",
        claim.claim
    );
    Ok(())
}

async fn reload(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    claim: &Claim,
) -> TestResult {
    let fence = admitted.item_fence.ok_or("reward fence")?;
    let bag = owner
        .root
        .read_character_backpack(owner.character, fence.character_id)
        .await
        .map_err(debug)?
        .ok_or("reloaded backpack")?;
    let held: i64 = bag
        .entries
        .iter()
        .map(|entry| &entry.item)
        .filter(|item| item.definition.production_key == claim.item)
        .map(|item| i64::from(item.quantity))
        .sum();
    assert_eq!(held, claim.held, "{} in the reloaded backpack", claim.item);
    let receipts: Vec<(String, i64)> = sqlx::query_as(
        "SELECT i.definition_production_key, m.quantity
           FROM game_reward_claim_mint_receipts m
           JOIN game_item_instances i USING (item_instance_id)
          WHERE m.character_id=encode($1,'hex')::uuid AND m.claim_production_key=$2 LIMIT 3",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(claim.claim)
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        receipts,
        vec![(claim.item.to_string(), claim.count)],
        "{}",
        claim.claim
    );
    Ok(())
}

pub(super) fn remove_field(owner: &ComposedFreshAdmission<'_, '_, '_>, at: Position) -> TestResult {
    use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::native_combat_cast::base_field::BaseField;
    let map = owner.bundle_map().ok_or("covered reward map")?;
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("active gameplay")?;
    let field = BaseField::visible(map, native, tile(at))
        .map_err(debug)?
        .ok_or("field on the chest")?;
    let key = field.fact.instance_key.clone();
    field.reserve(&key).ok_or("free field")?.publish();
    Ok(())
}
