impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(super) async fn last_position_capture_is_held(&self, session: GameSessionId) -> bool {
        let Some(track) = self.states.last_positions.tracked(session) else {
            return false;
        };
        matches!(
            self.movement().capture_last_position(&track, session).await,
            Captured::Held(_) | Captured::Vocation(_)
        )
    }

    #[cfg(test)]
    #[allow(
        dead_code,
        reason = "The tutorial vocation case is compiled in only one PG shard"
    )]
    pub(super) fn last_position_checked_for_test(&self, session: GameSessionId) -> Option<Instant> {
        self.states
            .last_positions
            .tracked(session)
            .map(|track| track.checked)
    }

    #[cfg(test)]
    #[allow(
        dead_code,
        reason = "The tutorial vocation case is compiled in only one PG shard"
    )]
    pub(super) fn last_position_cached_for_test(&self, session: GameSessionId) -> bool {
        self.states
            .last_positions
            .tracked(session)
            .is_some_and(|track| track.written.is_some())
    }

    pub(super) async fn final_position_settles(
        &self,
        session: GameSessionId,
        actor: ExactActorRef,
    ) -> bool {
        self.movement().final_position_settles(session, actor).await
    }

    pub(super) async fn final_last_position(
        &self,
        session: GameSessionId,
        actor: ExactActorRef,
    ) -> Option<FinalLastPosition> {
        self.movement().final_last_position(session, actor).await
    }

    pub(super) async fn final_position_store(
        &self,
        store: &FreshAdmissionStore,
        session: GameSessionId,
        actor: ExactActorRef,
    ) -> (FreshAdmissionStore, Option<&'static str>) {
        self.movement()
            .final_position_store(store, session, actor)
            .await
    }

    pub(super) fn report_missing_final_position(missing: Option<&'static str>) {
        super::AdmissionOwners::report_missing_final_position(missing)
    }

    /// §3.3: the durable position of a new runtime actor, read under `fence` before the
    /// first-entry owner step: a pending respawn (step 1), else the last position (steps 3 and
    /// 4). `Err` for a failed read (a storage or fence error): the actor is left unpositioned
    /// and the admission is not playable.
    #[cfg(test)]
    pub(super) async fn read_admission_position(
        &self,
        fence: CurrentCharacterGameplayFence,
    ) -> Result<AdmissionPosition, ()> {
        self.read_login_position(fence)
            .await
            .map(|read| admission_position(&read))
    }

    /// §3.3 in the first-entry owner step, under the Channel-owner lock the caller holds:
    /// initialize `actor` and place it at the cell `decided` selects
    /// ([`initialize_first_entry_at`]), so every owner that reads its position after this step
    /// sees the placed cell.
    #[cfg(test)]
    pub(super) async fn initialize_admitted_position(
        &self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        decided: &AdmissionPosition,
    ) -> Result<FirstEntryPosition, CarrierError> {
        self.initialize_admitted_position_from(runtime, actor, session, decided, None)
            .await
    }

    pub(super) async fn initialize_admitted_position_from(
        &self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        decided: &AdmissionPosition,
        left_house: Option<&HouseLastPosition>,
    ) -> Result<FirstEntryPosition, CarrierError> {
        self.movement()
            .initialize_admitted_position_from(runtime, actor, session, decided, left_house)
            .await
    }

    pub(super) async fn run_last_position_writes(
        &self,
        shutdown: &oteryn_foundation::CancellationToken,
    ) {
        self.movement().run_last_position_writes(shutdown).await;
    }

    pub(super) async fn write_due_last_positions(&self, all: bool) -> usize {
        self.movement().write_due_last_positions(all).await
    }

    pub(in crate::gameplay_transport) async fn record_positions(
        &self,
        journal: &super::channel_journal::ChannelJournal,
    ) {
        self.movement().record_positions(journal).await;
    }

    pub(in crate::gameplay_transport) async fn record_values(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) {
        self.movement().record_values(actor, session).await;
    }
}
