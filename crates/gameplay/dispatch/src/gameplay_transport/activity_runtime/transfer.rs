impl<'a, 'f, 's> ComposedFreshAdmission<'a, 'f, 's> {
    /// The lifecycle calls this only after its fresh durable retirement witness
    /// and Ground Complete. Minimal session lineage survives lost wire receipts;
    /// completed tokens must not retain the retired physical runtime forever.
    pub(super) async fn retire_and_unregister_activity(
        &self,
        scope: RuntimeScopeRefV1,
        generation: u64,
    ) -> Result<(), ()> {
        let Some(owner) = self.activity_runtimes.get(scope, generation) else {
            return Ok(());
        };
        if owner.template.is_none() {
            return Err(());
        }
        self.prune_completed_activity_entries(scope, generation)
            .await?;
        self.prune_completed_activity_returns(scope, generation)
            .await?;
        let mut runtime = owner.runtime.lock().await;
        self.activity_runtimes
            .retire_and_remove(&owner, &mut runtime)
    }

}
