use crate::play::feature_0115_mail::protocol::{accepted, uuid};
use oteryn_client_runtime::raw_feature::{CommandStatus, FeatureCommand, GatedCommandResult};
use oteryn_client_ui::guild_bank::{Intent, Panel};
use oteryn_session::property_services::guild_bank as wire;

pub(in crate::play) fn command(panel: &Panel, intent: Intent) -> Result<FeatureCommand, String> {
    let guild = || uuid(&panel.fields[0]);
    let (kind, payload) = match intent {
        Intent::Refresh | Intent::Older | Intent::Claims | Intent::MoreClaims => {
            let claims = matches!(intent, Intent::Claims | Intent::MoreClaims);
            if intent == Intent::Older && panel.loaded_guild != panel.fields[0] {
                return Err(tr!("Refresh this guild before paging").into());
            }
            let query = wire::GuildBankQuery {
                guild: if claims { None } else { Some(guild()?) },
                before: if intent == Intent::Older {
                    Some(panel.next.ok_or(tr!("No older ledger entries"))?)
                } else {
                    None
                },
                after_claim: if intent == Intent::MoreClaims {
                    Some(panel.next_claim.ok_or(tr!("No more open claims"))?)
                } else {
                    None
                },
            };
            (
                wire::COMMAND_TYPE_GUILD_BANK_QUERY,
                wire::encode_guild_bank_query(&query),
            )
        }
        Intent::Deposit | Intent::Withdraw | Intent::Claim => {
            let action = if intent == Intent::Claim {
                wire::GuildBankAction::Claim
            } else {
                let amount = panel.fields[1]
                    .trim()
                    .parse()
                    .map_err(|_| tr!("Enter a positive amount"))?;
                if intent == Intent::Deposit {
                    wire::GuildBankAction::Deposit(amount)
                } else {
                    wire::GuildBankAction::Withdraw(amount)
                }
            };
            (
                wire::COMMAND_TYPE_GUILD_BANK_INTENT,
                wire::encode_guild_bank_intent(&wire::GuildBankIntent {
                    guild: guild()?,
                    action,
                }),
            )
        }
    };
    Ok(FeatureCommand {
        capability: wire::CAPABILITY_GUILD_BANK_V1,
        kind,
        payload: payload.map_err(|_| tr!("Invalid guild UUID or amount"))?,
    })
}
pub(super) fn disband_command(
    panel: &Panel,
    confirmation: String,
) -> Result<FeatureCommand, String> {
    let guild = uuid(&panel.fields[0])?;
    let payload = wire::encode_guild_bank_intent(&wire::GuildBankIntent {
        guild,
        action: wire::GuildBankAction::Disband(confirmation),
    })
    .map_err(|_| "Enter the exact guild name to confirm disbanding.")?;
    Ok(FeatureCommand {
        capability: wire::CAPABILITY_GUILD_BANK_V1,
        kind: wire::COMMAND_TYPE_GUILD_BANK_INTENT,
        payload,
    })
}

pub(in crate::play) fn apply(
    panel: &mut Panel,
    command: &FeatureCommand,
    result: &GatedCommandResult,
) {
    if !panel.pending || panel.pending_kind != command.kind {
        return;
    }
    panel.pending = false;
    // Keep the last confirmed view when the transport refuses a request.
    // Changing the selected guild invalidates that view in the editor.
    if result.status != CommandStatus::Rejected {
        panel.summary.clear();
        panel.claims.clear();
        panel.next = None;
        panel.next_claim = None;
    }
    if !accepted(result) {
        panel.feedback = if result.status == CommandStatus::DuplicateOutcomeExpired {
            tr!("The server no longer has the result of this guild bank request. Refresh to check its outcome.")
        } else {
            tr!("The server refused the guild bank request")
        }
        .into();
        return;
    }
    let Ok(reply) = wire::decode_guild_bank_reply(&result.payload) else {
        panel.feedback = tr!("Invalid guild bank reply").into();
        return;
    };
    if reply.code != 1 {
        panel.feedback = match reply.code {
            2 => tr!("Guild bank access denied"),
            3 => tr!("Guild is disbanding"),
            4 | 5 => balance_feedback(command, reply.code),
            6 => tr!("Junior characters cannot transact"),
            7 => tr!("No open claim"),
            _ => tr!("Guild bank request refused"),
        }
        .into();
        return;
    }
    panel.next = reply.next;
    panel.next_claim = reply.next_claim;
    panel.loaded_guild = panel.fields[0].clone();
    panel.summary = lfmt!(
        "Personal bank: {}\r\nGuild bank: {}\r\nClaim: {}",
        reply.bank_balance,
        reply.guild_balance,
        reply.claim
    );
    for entry in reply.entries {
        let (label, id, kind) = match entry.source {
            wire::GuildBankEntrySource::Actor(id) => (
                tr!("Actor"),
                id,
                match entry.kind {
                    1 => tr!("Deposit"),
                    2 => tr!("Withdrawal"),
                    3 => tr!("Disband payout"),
                    4 => tr!("Hall reserve"),
                    5 => tr!("Hall refund"),
                    _ => tr!("Hall payment"),
                },
            ),
            wire::GuildBankEntrySource::War(id) => (
                tr!("War"),
                id,
                if entry.kind == 2 {
                    tr!("War reserve")
                } else {
                    tr!("War settlement")
                },
            ),
        };
        let id: String = id.iter().map(|byte| format!("{byte:02x}")).collect();
        let id = if matches!(entry.source, wire::GuildBankEntrySource::War(_)) {
            format!(
                "{}-{}-{}-{}-{}",
                &id[..8],
                &id[8..12],
                &id[12..16],
                &id[16..20],
                &id[20..]
            )
        } else {
            id
        };
        panel.summary.push_str(&lfmt!(
            "\r\n#{}: {} {} ({} → {}) — {}: {}",
            entry.ordinal,
            kind,
            entry.amount,
            entry.before,
            entry.after,
            label,
            id
        ));
    }
    for claim in reply.claims {
        let id: String = claim
            .guild
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        panel
            .summary
            .push_str(&lfmt!("\r\nOpen claim: {id} — {}", claim.amount, id = id));
        panel.claims.push((id, claim.amount.to_string()));
    }
    panel.feedback = tr!("Guild bank confirmed by the server").into();
}

fn balance_feedback(command: &FeatureCommand, code: u8) -> &'static str {
    let intent = (command.kind == wire::COMMAND_TYPE_GUILD_BANK_INTENT)
        .then(|| wire::decode_guild_bank_intent(&command.payload).ok())
        .flatten();
    match (code, intent.map(|intent| intent.action)) {
        (4, Some(wire::GuildBankAction::Deposit(_))) => tr!("Insufficient personal bank balance"),
        (4, Some(wire::GuildBankAction::Withdraw(_))) => tr!("Insufficient guild bank balance"),
        (4, _) => tr!("Insufficient balance"),
        (_, Some(wire::GuildBankAction::Deposit(_))) => tr!("Guild bank balance limit reached"),
        (_, Some(wire::GuildBankAction::Withdraw(_) | wire::GuildBankAction::Claim)) => {
            tr!("Personal bank balance limit reached")
        }
        _ => tr!("Balance limit reached"),
    }
}
