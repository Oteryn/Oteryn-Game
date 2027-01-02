use super::*;

impl<H: NpcHost> NpcOwner<'_, '_, '_, '_, H> {
    pub(super) async fn select_landing(
        &self,
        command: UseCommand,
        current: crate::durability::character_progression::CurrentCharacterGameplayFence,
        prompt: &mut Prompt,
        routes: Vec<TravelRoute>,
    ) -> Result<(), TravelRefusal> {
        if prompt.cash_alternative.is_none() {
            let occurrence = crate::gameplay_transport::npc_trade_command::derived(
                b"oteryn:npc-travel:v1:0",
                command.game_session_id,
                command.command_id,
            );
            let Ok(diversion) = self
                .root
                .ferry_diversion(
                    current.character_id,
                    occurrence,
                    &prompt.route.service,
                    routes.len(),
                )
                .await
            else {
                return Err(TravelRefusal::UnavailableRoute);
            };
            if let Some(index) = diversion {
                let mut ports = routes;
                ports.sort_by(|a, b| a.route.key.cmp(&b.route.key));
                if let Some(port) = ports.get(index)
                    && port.service == prompt.route.service
                    && port.route.key != prompt.route.route.key
                {
                    // Keep the booked fare and gates. Only divert to an accessible port,
                    // and have the writer recheck both sets of tracks at settlement.
                    let mut diverted = prompt.route.clone();
                    diverted.route.destination = port.route.destination.clone();
                    diverted
                        .route
                        .required_quest_tracks
                        .extend(port.route.required_quest_tracks.iter().cloned());
                    match self
                        .root
                        .quote_npc_travel(
                            self.character,
                            self.holder,
                            current,
                            diverted.clone(),
                            &self.premium_coordinator,
                        )
                        .await
                    {
                        Ok(Ok(_)) => prompt.route = diverted,
                        Ok(Err(TravelRefusal::UnavailableRoute)) => {}
                        Ok(Err(reason)) => return Err(reason),
                        Err(_) => return Err(TravelRefusal::UnavailableRoute),
                    }
                }
            }
        }
        Ok(())
    }
}
