use crate::play::feature_0115_mail::protocol::{accepted, uuid};
use oteryn_client_runtime::{
    guild_war as wire,
    raw_feature::{FeatureCommand, GatedCommandResult},
};
use oteryn_client_ui::guild_war::{Intent, Panel};

pub(in crate::play) fn command(panel: &Panel, intent: Intent) -> Result<FeatureCommand, String> {
    if panel.fields[0].trim().is_empty() {
        return Err(tr!("Choose a guild or a war from the lists first").into());
    }
    let id = uuid(&panel.fields[0])?;
    let request = match intent {
        Intent::Declare => {
            let frag_limit: u16 = panel.fields[1]
                .trim()
                .parse()
                .map_err(|_| tr!("Enter a valid frag limit"))?;
            let duration_days: u16 = panel.fields[2]
                .trim()
                .parse()
                .map_err(|_| tr!("Enter a valid duration in days"))?;
            // Match the ranges enforced by gameplay social-rules.
            if !(10..=1000).contains(&frag_limit) {
                return Err(format!("{} (10–1000)", tr!("Enter a valid frag limit")));
            }
            if !(7..=180).contains(&duration_days) {
                return Err(format!("{} (7–180)", tr!("Enter a valid duration in days")));
            }
            let stake_gold = stake(&panel.fields[3])?;
            if panel.stakes_selected && !panel.fields[4].trim().is_empty() {
                wire::GuildWarIntent::DeclareWithStakes {
                    opponent: id,
                    frag_limit,
                    duration_days,
                    stakes: wire::GuildWarStakes {
                        declaring: stake_gold,
                        opposing: stake(&panel.fields[4])?,
                    },
                }
            } else if stake_gold == 0 {
                wire::GuildWarIntent::Declare {
                    opponent: id,
                    frag_limit,
                    duration_days,
                }
            } else {
                wire::GuildWarIntent::DeclareStaked {
                    opponent: id,
                    frag_limit,
                    duration_days,
                    stake_gold,
                }
            }
        }
        Intent::Accept => wire::GuildWarIntent::Accept { war: id },
        Intent::Refuse => wire::GuildWarIntent::Refuse { war: id },
        Intent::Cancel => wire::GuildWarIntent::Cancel { war: id },
    };
    if request.requires_escrow() && !panel.escrow_selected {
        return Err(tr!("Unavailable in this session").into());
    }
    let payload =
        wire::encode_guild_war_intent(&request).map_err(|_| tr!("Enter a valid UUIDv7"))?;
    Ok(FeatureCommand {
        capability: wire::CAPABILITY_GUILD_WAR_V1,
        kind: wire::COMMAND_TYPE_GUILD_WAR_INTENT,
        payload,
    })
}

fn stake(input: &str) -> Result<u32, String> {
    let input = input.trim();
    if input.is_empty() {
        return Ok(0);
    }
    input
        .parse::<u32>()
        .ok()
        .filter(|amount| *amount <= wire::MAX_GUILD_WAR_STAKE)
        .ok_or_else(|| tr!("Enter valid values for the labelled controls").into())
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
    if !accepted(result) {
        panel.feedback = tr!("The server refused the guild war request").into();
        return;
    }
    match wire::decode_guild_war_result(&result.payload) {
        Ok(reply) if reply.code == 1 => {
            let id = reply
                .war
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>();
            panel.summary = lfmt!("War UUID: {id}", id = id);
            panel.wars.retain(|war| *war != id);
            panel.wars.insert(0, id);
            if let Some(stakes) = reply.stakes {
                panel.summary.push_str(&lfmt!(
                    "\r\nDeclaring guild stake: {} gold\r\nOpposing guild stake: {} gold",
                    stakes.declaring,
                    stakes.opposing
                ));
            }
            panel.feedback = tr!("Guild war request accepted").into();
        }
        Ok(_) => panel.feedback = tr!("The server refused the guild war request").into(),
        Err(_) => panel.feedback = tr!("Invalid guild war reply").into(),
    }
}
