//! The Boss cooldown tracker: how long each boss is still closed, and the next page.
use super::{fits, press, reads, row_reads, window};
use crate::{
    bevy_shell::click_harness::{Client, SIZES, TestResult, scenario},
    combat_input::PlayCommand,
};
use oteryn_client_runtime::{
    boss_encounter::{BossCooldownEntry, COOLDOWN_PAGE_SIZE, encode_cooldown_list, query_taints},
    raw_feature::FeatureCommand,
};
use oteryn_session::{CommandStatus, GatedCommandResult};

const MINUTE: u64 = 60_000;

fn asked(client: &mut Client) -> TestResult<FeatureCommand> {
    client.command("the cooldowns", |command| match command {
        PlayCommand::Feature(command) => Some(command),
        _ => None,
    })
}

#[test]
fn each_boss_shows_its_time_and_the_next_page_is_asked_for() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, outbox| {
                outbox.bevy_bosstiary_initialize();
                Ok(())
            })?;
            let form =
                crate::play::FeatureForm::of_button("boss_cooldowns").ok_or("no cooldown form")?;
            client.link()?.bevy_feature_form_open(form);
            reads(&mut client, "Refresh to load server cooldowns")?;
            fits(&mut client, 400.)?;
            client.drain();
            press(&mut client, "Refresh")?;
            assert_eq!(asked(&mut client)?, query_taints("").ok_or("query")?);
            // Only a full page has another one behind it.
            let later = (2..COOLDOWN_PAGE_SIZE).map(|at| (format!("a{at:02}"), 30 * 60 * MINUTE));
            let named = [
                ("ferumbras".to_owned(), 0),
                ("mimar_haffar".to_owned(), 20 * 60 * MINUTE + MINUTE / 2),
            ];
            let bosses: Vec<BossCooldownEntry> = later
                .chain(named)
                .map(|(name, left)| BossCooldownEntry {
                    boss_key: format!("oteryn:boss.{name}"),
                    available_at_unix_ms: 1_000 + left,
                })
                .collect();
            client.outbox.bevy_bosstiary_result(&GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload: encode_cooldown_list(1_000, &bosses, true)
                    .map_err(|error| format!("{error:?}"))?,
            });
            row_reads(&mut client, "Ferumbras", &["No Cooldown"])?;
            // The clock runs on between the answer and this check.
            row_reads(&mut client, "Mimar Haffar", &["20h 0"])?;
            reads(&mut client, "More records available: Next page")?;
            client.drain();
            press(&mut client, "Next page")?;
            let cursor = "oteryn:boss.mimar_haffar";
            assert_eq!(asked(&mut client)?, query_taints(cursor).ok_or("page")?);
            press(&mut client, "Close")?;
            client.wait("closed", |app| window(app).is_none())?;
        }
        Ok(())
    })
}
