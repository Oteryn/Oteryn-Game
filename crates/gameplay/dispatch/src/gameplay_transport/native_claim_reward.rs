//! A bound authored map claim borrows the fenced quest exchange owner. The
//! registry digest, allocation and callback identity must agree before any write.
#[cfg(test)]
use oteryn_gameplay_quests::quest::reward_callbacks;

#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::native_claim_reward::admits_forgemaster_claim;
#[cfg(test)]
use oteryn_gameplay_dispatch_items::gameplay_transport::native_claim_reward::callback;
#[cfg(test)]
use oteryn_gameplay_quests::quest::QuestStateCatalogue;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    use crate::content::world_reward_claims::{RewardClaimBase, RewardClaimTile, UniqueEntry};
    struct Base;
    struct Tile;
    impl RewardClaimBase for Base {
        type Tile<'a> = Tile;
        fn tile(&self, x: u16, y: u16, floor: i8) -> Option<Tile> {
            (x == 32552 && y == 32200 && floor == -11).then_some(Tile)
        }
    }
    impl RewardClaimTile for Tile {
        fn depths(&self) -> &[u8] {
            &[0, 0]
        }
        fn unique(&self, _: u8) -> Option<UniqueEntry> {
            None
        }
        fn appearance(&self, ordinal: u8) -> Option<u16> {
            (ordinal == 1).then_some(4240)
        }
    }
    #[test]
    fn engclaim_m34_allocation_authority_rejects_changed_digest() -> Result<(), String> {
        let report =
            crate::content::world_reward_claims::bind_embedded_reward_claims(&Base, &|_| true)
                .map_err(|e| e.to_string())?;
        let mut claim = report
            .served
            .into_iter()
            .find(|c| c.key.as_str().ends_with("kingdom_of_kormarak.corpse"))
            .ok_or("corpse")?;
        let bound = claim.placements.first().ok_or("placement")?;
        assert_eq!(
            callback(None, &claim, bound)
                .ok_or("exact allocation")?
                .give
                .ok_or("items")?
                .additional
                .len(),
            3
        );
        claim.authority_digest[0] ^= 1;
        assert!(callback(None, &claim, &claim.placements[0]).is_none());
        Ok(())
    }

    #[test]
    fn nrwicked_native_claim_resolves_active_catalogue_callback() -> Result<(), String> {
        let report =
            crate::content::world_reward_claims::bind_embedded_reward_claims(&Base, &|_| true)
                .map_err(|error| error.to_string())?;
        let mut claim = report
            .served
            .into_iter()
            .find(|claim| claim.key.as_str().ends_with("kingdom_of_kormarak.corpse"))
            .ok_or("corpse claim")?;
        let placement = claim.placements.first_mut().ok_or("placement")?;
        let mut authored = reward_callbacks::load()?
            .into_iter()
            .find(|callback| Some(&callback.key) == placement.reward_callback.as_ref())
            .ok_or("source callback")?;
        authored.key = "oteryn:quest-reward/nrwicked-catalogue-fixture".into();
        for storage in &mut authored.storage {
            storage.track.push_str("/nrwicked-catalogue");
        }
        placement.reward_callback = Some(authored.key.clone());
        let tracks = authored
            .storage
            .iter()
            .map(|storage| {
                serde_json::json!({
                    "key": storage.track, "initial": storage.minimum,
                    "minimum": storage.minimum, "maximum": storage.maximum.max(storage.set)
                })
            })
            .chain(authored.requires.iter().map(|required| {
                serde_json::json!({
                    "key": required.track, "initial": required.minimum,
                    "minimum": required.minimum, "maximum": required.maximum,
                })
            }))
            .collect::<Vec<_>>();
        let document = serde_json::json!({
            "schema": 1,
            "quests": [{
                "quest": authored.quest,
                "recipe_sha256": "1".repeat(64),
                "sources": ["native chest catalogue test fixture"],
                "tracks": tracks,
                "stages": [{
                    "key": "claim", "completes": authored.completes,
                    "trigger": {"kind": "npc_dialogue", "callback": authored}
                }]
            }]
        });
        let bindings = oteryn_gameplay_quests::quest::authored_bindings::Bindings::parse(
            &serde_json::to_vec(&document).map_err(|error| error.to_string())?,
        )?;
        let base = QuestStateCatalogue::empty("content-1").ok_or("base catalogue")?;
        let catalogue = bindings.attach(&base)?;
        let placement = claim.placements.first().ok_or("placement")?;
        assert!(callback(None, &claim, placement).is_none());
        let transition = catalogue
            .transition(&authored.key)
            .ok_or("claim transition")?;
        let validate = oteryn_gameplay_quests::quest::admission_binding::validate_for_catalogue;
        validate(&catalogue, transition, true)?;
        assert!(validate(&catalogue, transition, false).is_err());
        assert_eq!(
            callback(Some(&catalogue), &claim, placement),
            Some(authored)
        );
        Ok(())
    }
}
