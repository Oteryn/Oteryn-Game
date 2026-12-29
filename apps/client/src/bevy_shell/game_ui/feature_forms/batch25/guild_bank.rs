//! The Guild bank window: the amount and the direction of the money, one request for two clicks,
//! and the typed name that Disband needs.
use super::{captioned, fill, id, press, reads, typed, window};
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault},
    },
};
use oteryn_protocol_oteryn::guild_bank::{
    CAPABILITY_GUILD_BANK_V1, COMMAND_TYPE_GUILD_BANK_INTENT, COMMAND_TYPE_GUILD_BANK_QUERY,
    GuildBankAction, GuildBankIntent, GuildBankQuery, GuildBankReply, decode_guild_bank_intent,
    decode_guild_bank_query, encode_guild_bank_intent, encode_guild_bank_query,
    encode_guild_bank_reply,
};
use oteryn_session::test_support::wire::CommandStatus;

const GUILD: [u8; 16] = id(5);
const NAME: &str = "Red Rose";

/// What the amount becomes, the button, the amount and what the window then shows.
type Case = (fn(u64) -> GuildBankAction, &'static str, u64, &'static str);

/// `guild_bank_wire` (`dispatch-social`, `guild_bank.rs`): balances only with code 1, and the
/// ledger only for a query.
fn answer(code: u8, personal: u64, guild: u64) -> Result<Vec<u8>, String> {
    encode_guild_bank_reply(&GuildBankReply {
        code,
        bank_balance: personal,
        guild_balance: guild,
        claim: 0,
        entries: Vec::new(),
        next: None,
        claims: Vec::new(),
        next_claim: None,
    })
    .map_err(fault)
}

/// The two accounts as the server keeps them.
struct Bank {
    personal: u64,
    guild: u64,
}

impl Bank {
    fn intent(&mut self, payload: &[u8]) -> Result<Vec<u8>, String> {
        match decode_guild_bank_intent(payload).map_err(fault)?.action {
            // 4: the balance does not cover the amount.
            GuildBankAction::Deposit(amount) if amount > self.personal => answer(4, 0, 0),
            GuildBankAction::Withdraw(amount) if amount > self.guild => answer(4, 0, 0),
            GuildBankAction::Deposit(amount) => {
                self.personal -= amount;
                self.guild += amount;
                answer(1, self.personal, self.guild)
            }
            GuildBankAction::Withdraw(amount) => {
                self.personal += amount;
                self.guild -= amount;
                answer(1, self.personal, self.guild)
            }
            // `disband_reply`: 2 for a name that is not the guild's.
            GuildBankAction::Disband(name) => answer(if name == NAME { 1 } else { 2 }, 0, 0),
            other @ GuildBankAction::Claim => Err(fault(other)),
        }
    }
}

/// Opens the window with its keys and types the guild.
fn open(client: &mut Client) -> TestResult {
    client.wait("the guild bank of the session", |app| {
        Live::play(app).is_some_and(|play| play.link.guild_bank_panel().selected)
    })?;
    client.press_chord("Ctrl+Alt+B")?;
    reads(client, "Guild bank")?;
    fill(client, 0, &typed(GUILD))
}

fn opened(size: [u32; 2]) -> TestResult<Played> {
    let mut bank = Bank {
        personal: 900,
        guild: 50,
    };
    let mut played = Played::new(
        size,
        &[CAPABILITY_GUILD_BANK_V1],
        &[],
        move |kind, payload| {
            let reply = match kind {
                COMMAND_TYPE_GUILD_BANK_QUERY => {
                    decode_guild_bank_query(payload).map_err(fault)?;
                    answer(1, bank.personal, bank.guild)
                }
                COMMAND_TYPE_GUILD_BANK_INTENT => bank.intent(payload),
                _ => Err("no guild bank command".into()),
            };
            reply.map(Answer::accept)
        },
    )?;
    open(&mut played.client)?;
    Ok(played)
}

fn sent(played: &mut Played, action: GuildBankAction) -> TestResult {
    let payload = played.sent(COMMAND_TYPE_GUILD_BANK_INTENT)?;
    let expected = encode_guild_bank_intent(&GuildBankIntent {
        guild: GUILD,
        action,
    })
    .map_err(fault)?;
    assert_eq!(payload, expected);
    Ok(())
}

#[test]
fn the_typed_amount_goes_in_and_comes_out_and_a_short_balance_is_named() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = opened(size)?;
            press(&mut played.client, "Refresh")?;
            let query = GuildBankQuery {
                guild: Some(GUILD),
                before: None,
                after_claim: None,
            };
            assert_eq!(
                played.sent(COMMAND_TYPE_GUILD_BANK_QUERY)?,
                encode_guild_bank_query(&query).map_err(fault)?
            );
            reads(&mut played.client, "Personal bank: 900\r\nGuild bank: 50")?;
            press(&mut played.client, "Deposit")?;
            reads(&mut played.client, "Enter a positive amount")?;
            let cases: [Case; 4] = [
                (
                    GuildBankAction::Deposit,
                    "Deposit",
                    901,
                    "Insufficient personal bank balance",
                ),
                (
                    GuildBankAction::Deposit,
                    "Deposit",
                    250,
                    "Personal bank: 650\r\nGuild bank: 300",
                ),
                (
                    GuildBankAction::Withdraw,
                    "Withdraw",
                    301,
                    "Insufficient guild bank balance",
                ),
                (
                    GuildBankAction::Withdraw,
                    "Withdraw",
                    120,
                    "Personal bank: 770\r\nGuild bank: 180",
                ),
            ];
            for (action, button, amount, answer) in cases {
                fill(&mut played.client, 1, &amount.to_string())?;
                press(&mut played.client, button)?;
                sent(&mut played, action(amount))?;
                reads(&mut played.client, answer)?;
            }
            assert!(played.unread(COMMAND_TYPE_GUILD_BANK_INTENT).is_empty());
        }
        Ok(())
    })
}

#[test]
fn a_second_click_before_the_answer_sends_nothing() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = Live::new(size, &[CAPABILITY_GUILD_BANK_V1], &[])?;
            open(&mut live.client)?;
            for (button, action, balances) in [
                ("Deposit", GuildBankAction::Deposit(100), (800, 150)),
                ("Withdraw", GuildBankAction::Withdraw(100), (900, 50)),
            ] {
                let client = &mut live.client;
                fill(client, 1, "100")?;
                press(client, button)?;
                reads(client, "Waiting for the server")?;
                let (_, place) = client.shown(button, |app| captioned(app, button))?;
                client.player_click_at(place.center())?;
                let (id, payload) = live.request(COMMAND_TYPE_GUILD_BANK_INTENT)?;
                let expected = GuildBankIntent {
                    guild: GUILD,
                    action,
                };
                assert_eq!(payload, encode_guild_bank_intent(&expected).map_err(fault)?);
                let (personal, guild) = balances;
                let reply = answer(1, personal, guild)?;
                live.reply(id, CommandStatus::Accepted, &reply)?;
                live.reads(
                    &format!("Personal bank: {personal}\r\nGuild bank: {guild}"),
                    window,
                )?;
                // The next command is this query and not the money a second time.
                press(&mut live.client, "Refresh")?;
                let (id, _) = live.request(COMMAND_TYPE_GUILD_BANK_QUERY)?;
                live.reply(id, CommandStatus::Accepted, &reply)?;
                live.reads("Guild bank confirmed by the server", window)?;
            }
        }
        Ok(())
    })
}

#[test]
fn disbanding_sends_the_typed_name_and_another_name_is_refused() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = opened(size)?;
            press(&mut played.client, "Disband")?;
            reads(
                &mut played.client,
                "Enter the exact guild name to confirm disbanding.",
            )?;
            assert!(played.unread(COMMAND_TYPE_GUILD_BANK_INTENT).is_empty());
            for (name, answer) in [
                ("Red Ros", "Guild bank access denied"),
                (NAME, "Guild bank confirmed by the server"),
            ] {
                fill(&mut played.client, 2, name)?;
                press(&mut played.client, "Disband")?;
                sent(&mut played, GuildBankAction::Disband(name.into()))?;
                reads(&mut played.client, answer)?;
            }
            assert!(played.unread(COMMAND_TYPE_GUILD_BANK_INTENT).is_empty());
        }
        Ok(())
    })
}
