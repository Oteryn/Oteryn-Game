//! The server left a request without an answer: its window is told, stays usable and does not
//! repeat the request without end.
use super::*;
use crate::combat_input::PlayCommand;
use crate::play::mailbox::{lock, logout::unsent::Fate};
use oteryn_client_runtime::{
    charm_progression::catalogue as bestiary,
    daily_reward::daily_reward::CAPABILITY_DAILY_REWARD_V2, imbuement_details as imbue,
    inventory::ItemHandle, raw_feature::FeatureCommand,
};
use oteryn_client_ui::inspection::{Request, decode_request};
use std::time::Instant;

fn unanswered(outbox: &crate::play::Outbox, capability: u32, kind: u32, payload: Vec<u8>) {
    outbox.settle_interrupted(
        PlayCommand::Feature(FeatureCommand {
            capability,
            kind,
            payload,
        }),
        true,
    );
}

#[test]
fn an_unanswered_inspection_permission_lets_the_opposite_choice_out_and_stops_repeating()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, mut commands, outbox) = play_channel();
    let mut settings = crate::play::SettingsState::new(None);
    lock(&link.mailbox).discovery.inspection.selected = true;
    let sent = |command| match command {
        PlayCommand::ServerMechanic(command) => {
            decode_request(&command.payload).map_err(|error| format!("{error:?}"))
        }
        other => Err(format!("unexpected {other:?}")),
    };
    let permission = |action| Request::Permission {
        action,
        target: None,
    };
    settings.preferences.gameplay.allow_inspection = true;
    for attempt in 0..3 {
        settings.sync_local_preferences(&link);
        let command = commands.try_recv()?;
        assert_eq!(sent(command.clone())?, permission(4));
        outbox.settle_interrupted(command, true);
        let mut mailbox = lock(&link.mailbox);
        let panel = &mut mailbox.discovery.inspection;
        assert!(!panel.pending);
        assert_eq!(panel.feedback, Fate::Unknown.text());
        let (_, at) = panel.permission_retry_at.ok_or("no retry time")?;
        assert!(at > Instant::now(), "the change repeats at once");
        if attempt < 2 {
            panel.permission_retry_at = Some((true, Instant::now()));
        } else {
            assert!(
                at > Instant::now() + Duration::from_secs(3600),
                "the change repeats without end"
            );
        }
    }
    settings.preferences.gameplay.allow_inspection = false;
    settings.sync_local_preferences(&link);
    assert_eq!(sent(commands.try_recv()?)?, permission(5));
    Ok(())
}

#[test]
fn unanswered_reward_wall_details_are_told_and_not_repeated() {
    let (link, _commands, outbox) = play_channel();
    {
        let panel = &mut lock(&link.mailbox).daily_reward;
        panel.pending = true;
        panel.details_pending = true;
        panel.details_attempted = true;
    }
    unanswered(&outbox, CAPABILITY_DAILY_REWARD_V2, 738, Vec::new());
    let mailbox = lock(&link.mailbox);
    let panel = &mailbox.daily_reward;
    assert!(!panel.pending && !panel.details_pending);
    assert!(panel.details_attempted, "the open wall asks again at once");
    assert_eq!(panel.feedback, Some(Fate::Unknown.text()));
}

#[test]
fn unanswered_shrine_reads_are_told_and_free_the_shrine() {
    let (link, _commands, outbox) = play_channel();
    {
        let panel = &mut lock(&link.mailbox).imbue;
        panel.details_pending = Some(ItemHandle::MIN);
        panel.details_attempted = true;
    }
    unanswered(
        &outbox,
        imbue::CAPABILITY_IMBUEMENT_AFFORDABILITY_V1,
        imbue::COMMAND_TYPE_IMBUEMENT_AFFORDABILITY,
        Vec::new(),
    );
    {
        let panel = &mut lock(&link.mailbox).imbue;
        assert_eq!(panel.details_pending, None);
        assert!(
            panel.details_attempted,
            "the open shrine asks again at once"
        );
        assert_eq!(panel.details_feedback, Some(Fate::Unknown.text()));
        panel.pending = true;
        panel.protection_pending = Some(ItemHandle::MIN);
    }
    unanswered(
        &outbox,
        imbue::CAPABILITY_IMBUEMENT_AFFORDABILITY_V1,
        imbue::COMMAND_TYPE_IMBUEMENT_PROTECTION,
        Vec::new(),
    );
    let mailbox = lock(&link.mailbox);
    assert_eq!(mailbox.imbue.protection_pending, None);
    assert!(!mailbox.imbue.pending, "the shrine waits for ever");
    assert_eq!(mailbox.imbue.feedback, Some(Fate::Unknown.text()));
}

#[test]
fn an_unanswered_animus_bonus_frees_the_bestiary() -> Result<(), String> {
    let (link, _commands, outbox) = play_channel();
    let request = |race| bestiary::Request {
        after: 0,
        race,
        category: 0,
    };
    {
        let panel = &mut lock(&link.mailbox).properties.charm_progression;
        panel.pending = true;
        panel.pending_kind = bestiary::COMMAND_TYPE_BESTIARY_ANIMUS_XP_QUERY;
        panel.catalogue.animus_pending = Some(request(7));
        panel.catalogue.animus_list.pending = Some(request(0));
    }
    let lost = |race| -> Result<(), String> {
        unanswered(
            &outbox,
            oteryn_session::animus_mastery::CAPABILITY_ANIMUS_MASTERY_XP_V1,
            bestiary::COMMAND_TYPE_BESTIARY_ANIMUS_XP_QUERY,
            bestiary::encode_request(request(race)).map_err(|error| format!("{error:?}"))?,
        );
        Ok(())
    };
    lost(0)?;
    let panel = link.charm_progression_panel();
    assert_eq!(panel.catalogue.animus_list.pending, None);
    assert!(
        panel.pending,
        "the list page ended the player's own request"
    );
    lost(7)?;
    let panel = link.charm_progression_panel();
    assert!(!panel.pending, "the Bestiary waits for ever");
    assert_eq!(panel.catalogue.animus_pending, None);
    assert_eq!(panel.feedback, tr!("Animus XP bonus unavailable"));
    Ok(())
}
