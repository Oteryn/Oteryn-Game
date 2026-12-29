use super::{
    public_house_catalogue::{AuctionProperty, HouseCatalogue},
    *,
};
use crate::durability::house_ownership::{HouseAuctionCatalogue, HouseAuctionProperty};

pub(super) struct HouseAuctions<'a, 'f, 's> {
    pub(super) root: &'a DurabilityRoot,
    pub(super) authority: &'a ReconciledCharacterAuthority<'f, 's>,
    pub(super) node: &'a NodeIncarnationProof,
    pub(super) premium:
        &'a crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator,
    pub(super) catalogue: HouseAuctionCatalogue<'a>,
}

fn listing_qualification_due(round: u32) -> bool {
    round.is_multiple_of(12)
}

impl HouseAuctions<'_, '_, '_> {
    pub(super) async fn run(self, houses: &HouseCatalogue, stop: &CancellationToken) {
        DurabilityRoot::with_background_holder(self.run_loop(houses, stop)).await;
    }

    async fn run_loop(self, houses: &HouseCatalogue, stop: &CancellationToken) {
        let mut pending = match houses.auctions() {
            Ok(properties) => properties,
            Err(()) => {
                event("event=house_auction_catalogue action=qualification_failed");
                return;
            }
        };
        let mut cursor = None;
        let mut round = 0_u32;
        loop {
            if listing_qualification_due(round) {
                let Some(retry) = self.qualify_listings(pending, stop).await else {
                    return;
                };
                pending = retry;
            }
            round = round.wrapping_add(1);

            let Some(result) = super::super::cancellation::first(
                self.root
                    .due_house_auctions(self.catalogue.scope.world_id(), cursor),
                stop.cancelled(),
            )
            .await
            else {
                return;
            };
            if let Ok(batch) = result {
                cursor = batch.last().map(|request| request.auction);
                for request in batch {
                    if super::super::cancellation::first(
                        self.root.house_settlement(
                            self.authority,
                            self.node,
                            self.premium,
                            request,
                        ),
                        stop.cancelled(),
                    )
                    .await
                    .is_none()
                    {
                        return;
                    }
                }
            }
            if super::super::cancellation::first(
                tokio::time::sleep(std::time::Duration::from_secs(5)),
                stop.cancelled(),
            )
            .await
            .is_none()
            {
                return;
            }
        }
    }
    async fn qualify_listings(
        &self,
        pending: Vec<AuctionProperty>,
        stop: &CancellationToken,
    ) -> Option<Vec<AuctionProperty>> {
        let mut retry = Vec::new();
        for (key, kind, rent, tiles) in pending {
            let property = HouseAuctionProperty {
                key: &key,
                kind,
                rent,
                tiles: &tiles,
            };
            match super::super::cancellation::first(
                self.root.qualify_house_auction(
                    self.authority,
                    self.node,
                    &self.catalogue,
                    property,
                ),
                stop.cancelled(),
            )
            .await
            {
                None => return None,
                Some(Ok(true)) => continue,
                Some(Err(error)) if error.is_holder_unavailable() => {
                    retry.push((key, kind, rent, tiles));
                    // The next listing would meet the same busy connection at once.
                    let now = tokio::time::Instant::now();
                    super::super::cancellation::first(
                        self.root.wait_holder_retry(
                            now + std::time::Duration::from_millis(100),
                            now + std::time::Duration::from_secs(1),
                        ),
                        stop.cancelled(),
                    )
                    .await?;
                }
                Some(Ok(false) | Err(_)) => retry.push((key, kind, rent, tiles)),
            }
        }
        Some(retry)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn house_listings_are_qualified_on_startup_and_every_twelfth_pass() {
        let rounds: Vec<_> = (0..37)
            .filter(|&round| super::listing_qualification_due(round))
            .collect();
        assert_eq!(rounds, [0, 12, 24, 36]);
    }

    use super::*;
    use crate::bestiary_postgres_harness::{Harness, TestResult, debug, runtime, scope};

    #[test]
    fn house_auction_worker_retries_listing_after_epoch_initialization() -> TestResult {
        let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
            return Ok(());
        };
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || scenario(admin).map_err(|error| error.to_string()))?
            .join()
            .map_err(|_| "house auction worker PG thread panicked")??;
        Ok(())
    }

    fn scenario(admin: String) -> TestResult {
        runtime()?.block_on(async {
            let h = Harness::create(admin, "auction_worker_epoch", false).await?;
            let result: TestResult = async {
                let scope = scope()?;
                let digest = [1; 32];
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
                let generation = h.root.read_runtime_scope_assignment(scope).await.map_err(debug)?
                    .ok_or("channel assignment")?.ownership_generation;
                let premium = crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
                    std::sync::Arc::default(), None, None, Some(h.root.clone())
                );
                let worker = HouseAuctions {
                    root: &h.root,
                    authority: &authority,
                    node: &h.node,
                    premium: &premium,
                    catalogue: HouseAuctionCatalogue {
                        scope, generation, reset_epoch: 0, map_revision: "house-epoch-map", content_digest: digest,
                    },
                };
                let stop = CancellationToken::new();
                let house = "oteryn:content.house.worker_epoch";
                let pending = vec![(house.into(), "private_house", 100, vec![[42, 42, -7]])];
                let retry = DurabilityRoot::with_background_holder(worker.qualify_listings(pending, &stop))
                    .await.ok_or("worker stopped")?;
                assert_eq!(retry.len(), 1, "missing epoch must retain the property");
                sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month)
                  VALUES(encode($1,'hex')::uuid,0,$2,'house-epoch-map',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp(123),'1970-01')")
                    .bind(scope.world_id().as_bytes().as_slice()).bind(digest.as_slice()).execute(&h.pool).await?;
                sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,0)")
                    .bind(scope.world_id().as_bytes().as_slice()).execute(&h.pool).await?;
                let retry = DurabilityRoot::with_background_holder(worker.qualify_listings(retry, &stop))
                    .await.ok_or("worker stopped")?;
                assert!(retry.is_empty());
                let listed: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_house_current_auction_catalogue WHERE house_key=$1)")
                    .bind(house).fetch_one(&h.pool).await?;
                assert!(listed);
                Ok(())
            }.await;
            let cleanup = h.cleanup().await;
            result?;
            cleanup
        })
    }
}
