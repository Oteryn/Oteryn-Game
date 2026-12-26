//! Gnomally's quote belongs to the current NPC conversation. The fenced
//! inventory planner resolves payment and promotion together on confirmation.
use super::*;
use crate::quest::npc_rules::RenownAction;
use crate::quest::rule_bindings::NPC_RULES;

const RANK: &str = NPC_RULES.rank;
const LINE: &str = NPC_RULES.line;
const TOKEN: &str = NPC_RULES.token;
const QUOTED: i32 = NPC_RULES.quoted;
// A paid NPC hand-in can read up to 500 stacks of 100.
const MAX_PAYABLE: i32 = NPC_RULES.max_payable;
// Larger quotes all lead to the same insufficient-inventory reply.
const UNPAYABLE_TOPIC: i32 = QUOTED + MAX_PAYABLE + 1;
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Promotion {
    renown: i64,
    stage: i64,
    achievement: &'static str,
}

fn promotions() -> Result<&'static [Promotion], NpcRuleError> {
    static DATA: std::sync::OnceLock<Result<[Promotion; 4], NpcRuleError>> =
        std::sync::OnceLock::new();
    DATA.get_or_init(|| {
        let rows: [Promotion; 4] = serde_json::from_str(include_str!(
            "../../../../../../content/quests/gnomally-promotions.json"
        ))
        .map_err(|e| NpcRuleError::Json(e.to_string()))?;
        let mut achievements = std::collections::BTreeSet::new();
        if rows
            .windows(2)
            .any(|pair| pair[0].renown >= pair[1].renown || pair[0].stage >= pair[1].stage)
            || rows.iter().any(|row| {
                row.renown <= 0
                    || row.stage <= NPC_RULES.initial_rank
                    || row.achievement.is_empty()
                    || !achievements.insert(row.achievement)
            })
        {
            return Err(NpcRuleError::Invalid("Gnomally promotion order".into()));
        }
        Ok(rows)
    })
    .as_ref()
    .map(|rows| rows.as_slice())
    .map_err(Clone::clone)
}

type Response = (Vec<NpcRuleEffect>, Vec<String>);

pub(super) fn resolve(
    action: RenownAction,
    rule: &NpcRule,
    input: &NpcRuleInput<'_>,
    state: &mut Staged<'_>,
    storage_only: bool,
) -> Result<Option<Response>, NpcRuleError> {
    let mut effects = Vec::new();
    let mut reply = rule.reply.clone();
    let quoted = input.topic - QUOTED;
    let topic = match action {
        RenownAction::Relations => {
            let renown = state.track(RANK)?.max(0).to_string();
            for line in &mut reply {
                *line = line.replace("$renown", &renown);
            }
            NPC_RULES.relations
        }
        RenownAction::Ask => NPC_RULES.ask,
        RenownAction::Quote => {
            let Some(amount) = input
                .message
                .split(|ch: char| !ch.is_ascii_digit())
                .find(|part| !part.is_empty())
                .and_then(|digits| digits.parse::<i64>().ok())
            else {
                return Ok(None);
            };
            if !(1..(1_i64 << 53)).contains(&amount) {
                return Ok(None);
            }
            for line in &mut reply {
                *line = line
                    .replace("$tokens", &amount.to_string())
                    .replace("$renown", &(amount * NPC_RULES.per_token).to_string());
            }
            if amount <= i64::from(MAX_PAYABLE) {
                QUOTED + amount as i32
            } else {
                UNPAYABLE_TOPIC
            }
        }
        RenownAction::Confirm if input.topic == UNPAYABLE_TOPIC => {
            reply.clone_from(&rule.inventory_failure_reply);
            0
        }
        RenownAction::Confirm if (1..=MAX_PAYABLE).contains(&quoted) => {
            if storage_only {
                return Err(NpcRuleError::MissingNativeResolution(TOKEN.into()));
            }
            let amount = quoted as u32;
            if item_count(&state.inventory, TOKEN, None)? < u64::from(amount) {
                reply.clone_from(&rule.inventory_failure_reply);
            } else {
                let next = state.track(RANK)?.max(0) + i64::from(amount) * NPC_RULES.per_token;
                effects.push(NpcRuleEffect::TakeItem {
                    item: TOKEN.into(),
                    count: amount,
                    subtype: None,
                    optional: false,
                });
                effects.push(NpcRuleEffect::Set {
                    track: RANK.into(),
                    value: next,
                });
                let promoted = promotions()?
                    .iter()
                    .rev()
                    .find(|row| next >= row.renown)
                    .map_or(NPC_RULES.initial_rank, |row| row.stage);
                if promoted > state.track(LINE)? {
                    effects.push(NpcRuleEffect::Set {
                        track: LINE.into(),
                        value: promoted,
                    });
                    effects.push(NpcRuleEffect::MagicEffect {
                        effect: "CONST_ME_MAGIC_BLUE".into(),
                    });
                    for row in promotions()?.iter().take_while(|row| row.stage <= promoted) {
                        effects.push(NpcRuleEffect::Achievement {
                            name: row.achievement.into(),
                        });
                    }
                }
                for line in &mut reply {
                    *line = line.replace("$renown", &next.to_string());
                }
            }
            0
        }
        RenownAction::Cancel if (QUOTED + 1..=UNPAYABLE_TOPIC).contains(&input.topic) => 0,
        _ => return Ok(None),
    };
    effects.push(NpcRuleEffect::SetTopic { value: topic });
    Ok(Some((effects, reply)))
}
