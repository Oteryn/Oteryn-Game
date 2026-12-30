//! The Outfit Memorial: the second token offer is asked for by its own words, and only the
//! player's Yes confirms the quote.
use super::{fits, press, reads};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault},
    },
    owner::HostOwner,
};
use oteryn_protocol_oteryn::npc_service::{
    self, NpcConversation, NpcConversationState, NpcIntentDisposition, NpcTalkIntent,
    NpcTradeWindow,
};
use oteryn_session::{EntityRef, test_support::wire::DomainSnapshot};

const GNOMALLY: EntityRef = EntityRef {
    identity: super::id(7),
    generation: 2,
};
/// The topic of the first addon in `gnomally.lua`.
const ADDON: &str = "addition to the soil guardian outfit";
const QUOTE: &str = "Do you want to exchange 70 minor crystalline tokens for it?";

/// Gnomally's line, as `npc.rs` (`dispatch`) sends it after the player's words.
fn speaks(played: &mut Played, base: u64, line: &str) -> TestResult {
    let payload = npc_service::encode_npc_conversation(&NpcConversation {
        open: Some((GNOMALLY, NpcConversationState::Open)),
        lines: vec![line.into()],
    })
    .map_err(fault)?;
    played.push(
        npc_service::STATE_DOMAIN_NPC_CONVERSATION,
        base,
        npc_service::DELTA_TYPE_NPC_CONVERSATION_V1,
        payload,
    )?;
    reads(&mut played.client, line)
}

/// Clicks the button; the player says exactly these words to Gnomally and nothing after them.
fn says(played: &mut Played, caption: &str, words: &str) -> TestResult {
    press(&mut played.client, caption)?;
    let sent = played.sent(npc_service::COMMAND_TYPE_NPC_TALK_INTENT)?;
    let expected = NpcTalkIntent {
        npc_actor: GNOMALLY,
        text: words.into(),
    };
    assert_eq!(
        sent,
        npc_service::encode_npc_talk_intent(&expected).map_err(fault)?,
        "{caption}"
    );
    played.client.wait("the answer", |app| {
        Live::play(app).is_some_and(|play| !play.link.npc_dialogue_panel().pending)
    })
}

#[test]
fn the_second_token_offer_is_exchanged_only_after_yes_to_its_quote() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let conversation =
                npc_service::encode_npc_conversation(&NpcConversation::default()).map_err(fault)?;
            let trade =
                npc_service::encode_npc_trade_window(&NpcTradeWindow::default()).map_err(fault)?;
            let domains = [
                (npc_service::STATE_DOMAIN_NPC_CONVERSATION, &conversation),
                (npc_service::STATE_DOMAIN_NPC_TRADE_WINDOW, &trade),
            ]
            .map(|(domain_id, payload)| DomainSnapshot {
                domain_id,
                revision: 0,
                snapshot_type: 1,
                payload,
            });
            // The fifth line finds the player too far away.
            let mut lines = 0;
            let script = move |kind: u32, _: &[u8]| {
                if kind != npc_service::COMMAND_TYPE_NPC_TALK_INTENT {
                    return Err("no talk".into());
                }
                lines += 1;
                Ok(Answer::accept(npc_service::encode_npc_intent_result(
                    if lines == 5 {
                        NpcIntentDisposition::NotInRange
                    } else {
                        NpcIntentDisposition::Ok
                    },
                )))
            };
            let capabilities = [npc_service::CAPABILITY_NPC_SERVICE_V1];
            let mut played = Played::new(size, &capabilities, &domains, script)?;
            let mut owner = played.client.app.world_mut().non_send_mut::<HostOwner>();
            owner.settings.preferences.toolbar_order = Some(vec!["memorial".into()]);
            played.open("memorial")?;
            reads(&mut played.client, "Golden armour | Male")?;
            fits(&mut played.client, 500.)?;
            press(&mut played.client, "Token exchange")?;
            press(&mut played.client, "Next")?;
            reads(&mut played.client, "Soil Guardian first addon | Male")?;
            // Nobody listens yet.
            press(&mut played.client, "Ask selected NPC")?;
            speaks(&mut played, 0, "Hello, how can I help you?")?;

            says(&mut played, "Ask selected NPC", ADDON)?;
            speaks(&mut played, 1, QUOTE)?;
            says(&mut played, "No", "no")?;
            speaks(&mut played, 2, "Maybe next time.")?;
            says(&mut played, "Ask selected NPC", ADDON)?;
            speaks(&mut played, 3, QUOTE)?;
            says(&mut played, "Yes (current quote)", "yes")?;
            speaks(&mut played, 4, "Here you are.")?;

            says(&mut played, "Ask selected NPC", ADDON)?;
            reads(&mut played.client, "Talk refused: Move closer to the NPC")?;
            press(&mut played.client, "Yes (current quote)")?;
            for _ in 0..3 {
                played.client.app.update();
            }
            assert!(
                played
                    .unread(npc_service::COMMAND_TYPE_NPC_TALK_INTENT)
                    .is_empty(),
                "words that no click said"
            );
        }
        Ok(())
    })
}
