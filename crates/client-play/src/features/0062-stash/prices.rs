//! Resolve the displayed stash row before reading NPC and market prices for its active definition.
use super::*;
use crate::{combat_input::PlayCommand, play::PlayLink};
use oteryn_client_runtime::{raw_feature::FeatureCommand, stash::StashCommand};
use oteryn_client_ui::stash::StashPanel;
use oteryn_session::{
    CommandStatus, SessionError, analyser_catalogue as npc, market, market_details, stash,
};

impl Mailbox {
    pub(in crate::play) fn invalidate_stash_prices(&mut self) {
        self.stash_price = None;
    }
}

impl PlayLink {
    pub fn stash_request_prices(
        &self,
        expected: &StashPanel,
        handle: [u8; 16],
        reuse_quote: bool,
    ) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if reuse_quote
            && mailbox
                .stash_price
                .as_ref()
                .is_some_and(|(row, _)| *row == handle)
        {
            return true;
        }
        let panel = &mailbox.stash;
        if panel != expected
            || !panel.open
            || !panel.selected
            || panel.pending
            || !panel
                .rows
                .iter()
                .any(|row| row.handle == handle && !row.migration_required)
        {
            return false;
        }
        if let Some((pending, None)) = mailbox.stash_price {
            return pending == handle;
        }
        let Some(serial) = mailbox.stash_price_serial.checked_add(1) else {
            return false;
        };
        mailbox.stash_price_serial = serial;
        let feedback = self
            .commands
            .send(PlayCommand::StashPrices {
                row: handle,
                serial,
            })
            .is_err()
            .then(|| tr!("The session has ended").to_owned());
        mailbox.stash_price = Some((handle, feedback));
        true
    }

    pub fn stash_price_feedback(&self, handle: [u8; 16]) -> Option<String> {
        let mailbox = lock(&self.mailbox);
        let (row, value) = mailbox.stash_price.as_ref()?;
        (mailbox.stash.open && mailbox.stash.selected && !mailbox.stash.pending && *row == handle)
            .then(|| value.clone())
            .flatten()
    }
}

impl Outbox {
    pub(in crate::play) async fn stash_show_prices(
        &self,
        session: &mut impl Stepper,
        handle: [u8; 16],
        serial: u64,
    ) -> Result<(), SessionError> {
        let browse = {
            let mailbox = lock(&self.0);
            if mailbox.stash_price_serial != serial || mailbox.stash_price != Some((handle, None)) {
                return Ok(());
            }
            preflight::browse(&mailbox.stash, handle).ok_or(SessionError::SessionUnusable)?
        };
        let result = prices(session, &browse, handle, || {
            let mailbox = lock(&self.0);
            !mailbox.logout_pending()
                && mailbox.stash_price_serial == serial
                && mailbox.stash_price == Some((handle, None))
        })
        .await?;
        let mut mailbox = lock(&self.0);
        if mailbox.stash.open
            && mailbox.stash_price_serial == serial
            && mailbox.stash_price == Some((handle, None))
            && let Some(row) = mailbox.stash.rows.iter().find(|row| row.handle == handle)
        {
            mailbox.stash_price = Some((handle, Some(format!("{}\n{result}", row.definition_key))));
        }
        Ok(())
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl Outbox {
    pub fn bevy_stash_price_fixture(&self, handle: [u8; 16], serial: u64, text: &str) {
        let mut mailbox = lock(&self.0);
        assert_eq!(mailbox.stash_price_serial, serial);
        assert_eq!(mailbox.stash_price, Some((handle, None)));
        mailbox.stash_price = Some((handle, Some(text.into())));
    }
}

/// A repeated answer to the same command is an answer as well.
fn answered(status: CommandStatus) -> bool {
    matches!(
        status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    )
}

async fn prices(
    session: &mut impl Stepper,
    browse: &StashCommand,
    row: [u8; 16],
    current: impl Fn() -> bool,
) -> Result<String, SessionError> {
    if !session.feature_selected(stash::CAPABILITY_STASH_ACTIONS_V1) {
        return Ok("Stash price lookup is unavailable in this session".into());
    }
    let (_, _, valid) = preflight::reopen(session, browse, row).await?;
    if !valid || !current() {
        return Ok("Refresh the stash and select the item again".into());
    }
    let inspect = FeatureCommand {
        capability: stash::CAPABILITY_STASH_ACTIONS_V1,
        kind: stash::COMMAND_TYPE_STASH_ROW_ACTION,
        payload: stash::encode_stash_row_intent(stash::StashRowIntent {
            row,
            action: stash::StashRowAction::Inspect,
        })
        .map_err(|_| SessionError::SessionUnusable)?,
    };
    let reply = session.feature(&inspect).await?;
    if !answered(reply.status) {
        return Ok("Refresh the stash and select the item again".into());
    }
    let Ok(definition) = stash::decode_stash_row_result(&reply.payload) else {
        return Ok("Stash price lookup is unavailable in this session".into());
    };
    let definition = definition.get();
    let mut npc_value = "unavailable".to_owned();
    if current()
        && session.feature_selected(oteryn_session::analyser_transport::CAPABILITY_ANALYSER_V1)
        && session.feature_selected(npc::CAPABILITY_ANALYSER_NPC_PRICES_V1)
    {
        let reply = session
            .feature(&FeatureCommand {
                capability: npc::CAPABILITY_ANALYSER_NPC_PRICES_V1,
                kind: npc::COMMAND_TYPE_ANALYSER_NPC_PRICES,
                payload: npc::encode_request(&[definition])
                    .map_err(|_| SessionError::SessionUnusable)?,
            })
            .await?;
        if answered(reply.status)
            && let Ok(quotes) = npc::decode_npc_prices(&reply.payload)
            && let [(id, price)] = quotes.as_slice()
            && *id == definition
        {
            npc_value =
                price.map_or_else(|| "no NPC buyer".into(), |value| format!("{value} gold"));
        }
    }
    let mut market_value = "unavailable".to_owned();
    if current() && session.feature_selected(market::CAPABILITY_MARKET_V1) {
        let reply = session
            .feature(&FeatureCommand {
                capability: market::CAPABILITY_MARKET_V1,
                kind: market_details::COMMAND_TYPE_MARKET_DETAILS,
                payload: market_details::encode_query(&market_details::Query::Statistics {
                    definition,
                })
                .map_err(|_| SessionError::SessionUnusable)?,
            })
            .await?;
        if answered(reply.status)
            && let Ok(details) = market_details::decode_reply(&reply.payload)
        {
            match details {
                market_details::Reply::Statistics(stats) if stats.definition == definition => {
                    market_value = stats.average.map_or_else(
                        || "no completed trades".into(),
                        |value| format!("{value} gold"),
                    );
                }
                market_details::Reply::Refused { code }
                    if code == market_details::STATISTICS_RATE_LIMITED =>
                {
                    market_value = "try again later".into();
                }
                _ => {}
            }
        }
    }
    Ok(format!(
        "NPC buyback average: {npc_value}\n30-day market average: {market_value}"
    ))
}
