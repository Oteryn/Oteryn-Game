//! The four tabs of the guild window: each opens its own window in place of the last one, and a
//! chosen row stands for the identifier a player cannot know.
use super::{
    super::services::picks::{row, row_of, tab},
    field,
    guild::{GUILD, Guild},
    id, press, reads, typed, window,
};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault},
    },
};
use bevy::text::EditableText;
use oteryn_protocol_oteryn::{
    guild::{CAPABILITY_GUILD_V1, COMMAND_TYPE_GUILD_QUERY},
    guild_bank::{
        CAPABILITY_GUILD_BANK_V1, COMMAND_TYPE_GUILD_BANK_INTENT, COMMAND_TYPE_GUILD_BANK_QUERY,
        GuildBankAction, GuildBankClaim, GuildBankIntent, GuildBankReply, encode_guild_bank_intent,
        encode_guild_bank_reply,
    },
};

/// A disbanded guild that still owes the player money.
const DISBANDED: [u8; 16] = id(9);

fn opened(size: [u32; 2]) -> TestResult<Played> {
    let guild = Guild::new(2, 3);
    let mut played = Played::new(
        size,
        &[CAPABILITY_GUILD_V1, CAPABILITY_GUILD_BANK_V1],
        &[],
        move |kind, payload| match kind {
            COMMAND_TYPE_GUILD_QUERY => guild.query(payload),
            COMMAND_TYPE_GUILD_BANK_QUERY | COMMAND_TYPE_GUILD_BANK_INTENT => {
                encode_guild_bank_reply(&GuildBankReply {
                    code: 1,
                    bank_balance: 900,
                    guild_balance: 50,
                    claim: 0,
                    entries: Vec::new(),
                    next: None,
                    claims: if kind == COMMAND_TYPE_GUILD_BANK_QUERY {
                        vec![GuildBankClaim {
                            guild: DISBANDED,
                            amount: 70,
                        }]
                    } else {
                        Vec::new()
                    },
                    next_claim: None,
                })
                .map(Answer::accept)
                .map_err(fault)
            }
            _ => Err("no guild command".into()),
        },
    )?;
    let client = &mut played.client;
    client.wait("the guild of the session", |app| {
        Live::play(app).is_some_and(|play| play.link.guild_panel().selected)
    })?;
    client.press_own_key("0040-guild-open")?;
    reads(client, "Berenike\nMember")?;
    Ok(played)
}

#[test]
fn the_tabs_change_the_window_and_close_shuts_all_of_it() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = opened(size)?;
            let client = &mut played.client;
            for (caption, part) in [
                ("Guild wars", "Wars of this session"),
                ("Guildhall", "Vice leaders"),
                ("Guild bank", "Your guild and open claims"),
                ("Guild", "Roster (3):"),
                ("Guild bank", "Your guild and open claims"),
            ] {
                tab(client, caption)?;
                reads(client, part)?;
            }
            press(client, "Close")?;
            client.wait("no form behind the closed one", |app| window(app).is_none())?;
        }
        Ok(())
    })
}

#[test]
fn a_chosen_guild_or_claim_stands_for_its_identifier() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = opened(size)?;
            tab(&mut played.client, "Guild bank")?;
            row(&mut played.client, 0, "Red Rose")?;
            press(&mut played.client, "Claims")?;
            let claim = typed(DISBANDED);
            reads(&mut played.client, &format!("{claim}\n70"))?;
            let guild = typed(GUILD);
            played.client.wait("the own guild in the field", |app| {
                field(app, 0)
                    .and_then(|field| app.world().get::<EditableText>(field))
                    .is_some_and(|text| text.value().to_string() == guild)
            })?;
            row(&mut played.client, 0, &claim)?;
            press(&mut played.client, "Claim")?;
            let expected = encode_guild_bank_intent(&GuildBankIntent {
                guild: DISBANDED,
                action: GuildBankAction::Claim,
            })
            .map_err(fault)?;
            assert_eq!(played.sent(COMMAND_TYPE_GUILD_BANK_INTENT)?, expected);
            // The answer names no open claim any more, so the row is gone.
            played
                .client
                .wait("the claim paid", |app| row_of(app, 0, &claim).is_none())?;
        }
        Ok(())
    })
}
