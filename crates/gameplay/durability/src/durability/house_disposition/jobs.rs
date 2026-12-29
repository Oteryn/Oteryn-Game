use super::*;

/// Whether World `$1` has a due House disposition, a committed staff decision about one, or a
/// Guildhall whose rent, auction, release or disband is due.
const DUE_HOUSES: &str = "SELECT EXISTS(SELECT 1 FROM game_house_dispositions
    WHERE world_id=encode($1,'hex')::uuid AND state IN(1,2)
      AND due_at<=game_house_calendar_milliseconds(statement_timestamp()))
  OR EXISTS(SELECT 1 FROM game_house_admin_jobs WHERE world_id=encode($1,'hex')::uuid)
  OR EXISTS(SELECT 1 FROM game_house_properties q
    WHERE q.world_id=encode($1,'hex')::uuid AND q.kind='guildhall' AND (
      (q.owner_guild_id IS NOT NULL AND (q.paid_until<=clock_timestamp() OR q.state=5
        OR EXISTS(SELECT 1 FROM game_house_dispositions d WHERE d.world_id=q.world_id
             AND d.house_key=q.house_key AND d.state=3 AND d.released_at IS NULL)
        OR EXISTS(SELECT 1 FROM game_guilds g WHERE g.guild_id=q.owner_guild_id AND g.state=3)))
      OR EXISTS(SELECT 1 FROM game_house_auctions a WHERE a.world_id=q.world_id
           AND a.house_key=q.house_key
           AND (a.ends_at<=clock_timestamp() OR EXISTS(SELECT 1 FROM game_house_bids b
             JOIN game_guilds g ON g.guild_id=b.guild_id
             WHERE b.auction_id=a.auction_id AND b.state=1 AND g.state=3))
           AND (NOT a.settled OR EXISTS(SELECT 1 FROM game_house_bids b
             WHERE b.auction_id=a.auction_id AND b.state=1)))))";

impl DurabilityRoot {
    /// Reload due work using a current execution Channel in the same World, without an actor.
    /// Background advances one selected house; foreground traverses all candidates.
    /// A native error aborts that house's transaction without retry.
    pub async fn drain_house_dispositions(
        &self,
        permit: &super::super::spell_owner_commit::SpellLanePermit,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        scope: RuntimeScopeRefV1,
        generation: u64,
    ) -> Result<()> {
        self.with_background_operation(self.drain_house_disposition_unit(
            permit, authority, node, scope, generation,
        )).await
    }

    async fn drain_house_disposition_unit(
        &self,
        permit: &super::super::spell_owner_commit::SpellLanePermit,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        scope: RuntimeScopeRefV1,
        generation: u64,
    ) -> Result<()> {
        let due = authority
            .record_for(self)
            .map_err(|_| HouseDispositionError::Rejected)?;
        if !self
            .finds_scope_work(due, node, scope, generation, DUE_HOUSES)
            .await?
        {
            return Ok(());
        }
        let guildhalls = super::guildhall::candidates(self, permit, authority, node, scope, generation).await?;
        let recovery = authority
            .record_for(self)
            .map_err(|_| HouseDispositionError::Rejected)?;
        let discovery_recovery = recovery.clone();
        let discovery_node = node.clone();
        let p = scope_payload(scope, generation)?;
        let discovery_p = p.clone();
        let mut context = permit;
        let candidates = self
            .issue_semantic_pass_in_turn()
            .await?
            .run_with_context(&mut context, move |holder, deadline, permit| {
                Box::pin(async move {
                    let mut tx =
                        super::super::spell_item_transaction::begin_spell_owner_transaction(
                            holder, deadline,
                        )
                        .await?;
                    super::super::spell_item_transaction::assert_spell_item_scope_with_recovery(
                        &mut tx,
                        permit,
                        &discovery_recovery,
                        &discovery_node,
                        scope,
                        generation,
                    )
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?;
                    let result = port(&mut tx, &discovery_node, "candidates", &discovery_p).await?;
                    let candidates = result
                        .as_array()
                        .ok_or(DurabilityError::InvalidStoredState)?
                        .iter()
                        .map(|op| {
                            op.as_str()
                                .map(str::to_owned)
                                .ok_or(DurabilityError::InvalidStoredState)
                        })
                        .collect::<std::result::Result<Vec<_>, _>>()?;
                    let candidates = adm_g12::candidates(&mut tx, &discovery_p, candidates).await?;
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(candidates)
                })
            })
            .await?;
        let count = candidates.len() + guildhalls.len();
        if count == 0 { return Ok(()); }
        let selected = self.next_house_disposition(count);
        let mut failure = None;
        for (index, house) in guildhalls.iter().enumerate() {
            if selected.is_some_and(|selected| selected != index) { continue; }
            if let Err(error) = super::guildhall::advance(self, permit, authority, node, scope, generation, house.clone()).await {
                if selected.is_none() { return Err(error); }
                failure = Some(error);
            }
        }
        for (index, operation) in candidates.into_iter().enumerate() {
            if selected.is_some_and(|selected| selected != index + guildhalls.len()) { continue; }
            let record = recovery.clone();
            let node = node.clone();
            let mut p = p.clone();
            p["operation"] = operation.clone().into();
            let result=self.issue_semantic_pass_in_turn().await?.run_with_context(&mut context,move |holder,deadline,permit|Box::pin(async move {
                let mut tx=super::super::spell_item_transaction::begin_spell_owner_transaction(holder,deadline).await?;
                super::super::spell_item_transaction::assert_spell_item_scope_with_recovery(&mut tx,permit,&record,&node,scope,generation)
                    .await.map_err(|_|DurabilityError::Unavailable)?;
                adm_g12::advance(&mut tx,&node,&p,&operation).await?;
                commit_semantic_transaction(tx,deadline).await?;
                Ok(())
            })).await;
            if let Err(error) = result {
                failure = Some(error.into());
            }
        }
        failure.map_or(Ok(()), Err)
    }
}
