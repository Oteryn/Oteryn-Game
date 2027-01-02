//! One native proposal starts the sequence. Each deadline still belongs to
//! the exact issuer, so death or a change of owner cancels the remaining work.
use super::*;

impl Pending {
    /// Map preparation and admission must agree on the same landing.
    pub fn selection(&self) -> Result<u64, AttackError> {
        if self.source.kind == Kind::Maxxen {
            return SPAWNS
                .landing_sequence
                .get(self.landing)
                .map(|&(index, _)| index)
                .filter(|index| *index < SPAWNS.landings)
                .ok_or(AttackError::InvalidSource);
        }
        CallbackSpawnOwner::draw(self.source.content, &self.proposal, "selection")
    }
}

impl CallbackSpawnOwner {
    pub(super) fn next_landing(
        &mut self,
        runtime: &ChannelRuntimeV1,
        fence: Option<&ScopeRuntimeFence>,
        stamp: RuntimeWorkStamp,
        mut pending: Pending,
        now: SemanticTimeMicros,
    ) -> Result<(), AttackError> {
        if pending.source.kind != Kind::Maxxen {
            return Ok(());
        }
        pending.landing += 1;
        let Some(&(_, delay)) = SPAWNS.landing_sequence.get(pending.landing) else {
            return Ok(());
        };
        let fence = match fence {
            Some(fence) => fence,
            None => runtime.owner_fence().map_err(|_| AttackError::StaleOwner)?,
        };
        let due = now
            .get()
            .checked_add(delay)
            .ok_or(AttackError::NumericOverflow)?;
        // The drained occurrence freed one slot in both bounded queues.
        pending.token = self.next;
        let next = self
            .next
            .checked_add(1)
            .ok_or(AttackError::NumericOverflow)?;
        self.timers
            .schedule(
                fence,
                stamp,
                Timer,
                Work(pending.token),
                Some(pending.proposal.issuer),
                SemanticTimeMicros::from_micros(due),
            )
            .map_err(|_| AttackError::LedgerFull)?;
        self.next = next;
        self.pending.push(pending);
        Ok(())
    }
}

impl CallbackSpawnOwner {
    // Standalone summons have no parent room. Only children admitted by the
    // native boss carry that room's qualified anchors into their own cast.
    pub(super) fn prepare_sites(
        &mut self,
        source: &SourceCallbackSpawn,
    ) -> Result<Vec<SourceSpawnPlacement>, AttackError> {
        if source.kind != Kind::Maxxen
            || !source
                .children
                .iter()
                .any(|child| child.native_source().is_some())
        {
            return Ok(Vec::new());
        }
        self.linked
            .try_reserve(1)
            .map_err(|_| AttackError::LedgerFull)?;
        SPAWNS
            .landing_sequence
            .iter()
            .map(|(index, _)| source.location(&format!("{}{index}", SPAWNS.landing_prefix), false))
            .collect()
    }

    pub fn release_sites(&self, actor: ExactActorRef) -> Option<&[SourceSpawnPlacement]> {
        self.linked
            .iter()
            .find(|(issuer, _)| *issuer == actor)
            .map(|(_, sites)| sites.as_slice())
    }
}
