//! The status windows a key opens: what is asked, what the answer shows, and a refused Refresh.
use super::{press, reads, row_reads, window};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        batch17_script::{Answer, Played, fault},
        texts,
    },
};
use oteryn_protocol_oteryn::{
    daily_boost::{
        CAPABILITY_DAILY_BOOST_V1, COMMAND_TYPE_DAILY_BOOST_QUERY, DailyBoostView, encode_view,
    },
    party_effects::{CAPABILITY_PARTY_EFFECTS_V1, COMMAND_TYPE_PARTY_EFFECTS_QUERY, PartyEffects},
    potion_durations::{
        CAPABILITY_POTION_DURATIONS_V1, COMMAND_TYPE_POTION_DURATIONS_QUERY, PotionDuration,
        PotionDurations,
    },
    world_event::{
        CAPABILITY_WORLD_EVENT_V1, COMMAND_TYPE_WORLD_EVENT_QUERY, WorldEventState,
        encode_world_event_state,
    },
};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, PoisonError},
};

/// What the server answers each query with now; it refuses a query that has no entry.
#[derive(Clone, Default)]
struct Replies(Arc<Mutex<BTreeMap<u32, Vec<u8>>>>);

impl Replies {
    fn set(&self, kind: u32, payload: Vec<u8>) {
        let mut replies = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        replies.insert(kind, payload);
    }

    fn refuse(&self, kind: u32) {
        let mut replies = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        replies.remove(&kind);
    }

    fn answer(&self, kind: u32) -> Answer {
        let replies = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        replies.get(&kind).map_or_else(
            || Answer::reject(Vec::new()),
            |it| Answer::accept(it.clone()),
        )
    }

    fn join(&self, size: [u32; 2], capabilities: &[u32]) -> TestResult<Played> {
        let replies = self.clone();
        Played::new(size, capabilities, &[], move |kind, _| {
            Ok(replies.answer(kind))
        })
    }
}

/// The next query of this type carries nothing.
fn asked(played: &mut Played, kind: u32) -> TestResult {
    assert_eq!(played.sent(kind)?, Vec::<u8>::new(), "query {kind}");
    Ok(())
}

/// Waits until the shown window no longer reads this.
fn without(played: &mut Played, part: &str) -> TestResult {
    played.client.wait(&format!("{part} gone"), |app| {
        window(app).is_some_and(|root| !texts(app.world(), root).contains(part))
    })
}

fn event(reset_epoch: u64, announcement: &str) -> TestResult<Vec<u8>> {
    // `announcement` of `world_event.rs` in `crates/gameplay/durability` makes both states.
    let state = WorldEventState {
        reset_epoch,
        active: !announcement.is_empty(),
        announcement: announcement.to_owned(),
    };
    Ok(encode_world_event_state(&state).map_err(fault)?)
}

#[test]
fn ctrl_n_shows_the_world_event_its_end_and_a_refusal() -> TestResult {
    const KIND: u32 = COMMAND_TYPE_WORLD_EVENT_QUERY;
    // `announcement_for_epoch` of `crates/gameplay/world-change/src/scheduled.rs`.
    const GATHERING: &str = "World gathering is active until the next server save.";
    scenario(|| {
        for size in SIZES {
            let replies = Replies::default();
            replies.set(KIND, event(20_451, GATHERING)?);
            let mut played = replies.join(size, &[CAPABILITY_WORLD_EVENT_V1])?;
            played.client.press_chord("CTRL+N")?;
            asked(&mut played, KIND)?;
            reads(&mut played.client, GATHERING)?;
            reads(&mut played.client, "Reset epoch: 20451")?;

            replies.set(KIND, event(20_452, "")?);
            press(&mut played.client, "Refresh")?;
            asked(&mut played, KIND)?;
            reads(&mut played.client, "No active world event")?;
            reads(&mut played.client, "Reset epoch: 20452")?;
            without(&mut played, GATHERING)?;

            replies.refuse(KIND);
            press(&mut played.client, "Refresh")?;
            asked(&mut played, KIND)?;
            reads(
                &mut played.client,
                "The server refused the world-event query",
            )?;
            assert_eq!(played.unread(KIND), Vec::<Vec<u8>>::new());
        }
        Ok(())
    })
}

#[test]
fn ctrl_b_shows_the_boosted_creature_the_boss_and_both_experience_boosts() -> TestResult {
    const KIND: u32 = COMMAND_TYPE_DAILY_BOOST_QUERY;
    const BOOSTS: u32 = COMMAND_TYPE_POTION_DURATIONS_QUERY;
    scenario(|| {
        for size in SIZES {
            let replies = Replies::default();
            // `daily_boost_command` of `crates/gameplay/dispatch` answers with the day's choice.
            let day = DailyBoostView {
                reset_epoch: 20_451,
                creature_key: "oteryn:creature.cave_rat".into(),
                boss_key: "oteryn:boss.dragon_lord".into(),
            };
            replies.set(KIND, encode_view(&day).map_err(fault)?);
            let boost = |source, percent, minutes: u64| PotionDuration {
                source,
                item_id: 0,
                percent,
                remaining_ms: minutes * 60_000,
            };
            replies.set(BOOSTS, durations(vec![boost(3, 50, 90), boost(4, 25, 30)])?);
            let mut played = replies.join(
                size,
                &[CAPABILITY_DAILY_BOOST_V1, CAPABILITY_POTION_DURATIONS_V1],
            )?;
            played.client.press_chord("CTRL+ALT+SHIFT+D")?;
            asked(&mut played, KIND)?;
            asked(&mut played, BOOSTS)?;
            for line in [
                "Boosted creature: Cave Rat",
                "Boosted boss: Dragon Lord",
                "Reset epoch: 20451",
                "Daily Reward XP boost: +25% (0:30 h remaining)",
                "Store XP boost: +50% (1:30 h remaining)",
            ] {
                reads(&mut played.client, line)?;
            }

            replies.refuse(KIND);
            press(&mut played.client, "Refresh")?;
            asked(&mut played, KIND)?;
            reads(&mut played.client, "The server refused the action")?;
            without(&mut played, "Cave Rat")?;
            assert_eq!(played.unread(KIND), Vec::<Vec<u8>>::new());
        }
        Ok(())
    })
}

/// The page `party_effects_page` of `crates/gameplay/dispatch-social` builds.
fn party(shared_active: bool, protect_ms: u32) -> TestResult<Vec<u8>> {
    let effects = PartyEffects {
        in_party: true,
        shared_enabled: true,
        shared_active,
        eligible: shared_active,
        bonuses: [6, 12, 7, 13, 50],
        party_spell_remaining_ms: [0, protect_ms, 0, 0, 0],
    };
    effects.encode().ok_or_else(|| "party effects".into())
}

#[test]
fn the_party_effects_key_shows_the_bonuses_and_a_party_spell_that_runs_out() -> TestResult {
    const KIND: u32 = COMMAND_TYPE_PARTY_EFFECTS_QUERY;
    scenario(|| {
        let replies = Replies::default();
        replies.set(KIND, party(false, 3_000)?);
        let mut played = replies.join(SIZES[0], &[CAPABILITY_PARTY_EFFECTS_V1])?;
        played.client.press_chord("CTRL+ALT+SHIFT+P")?;
        asked(&mut played, KIND)?;
        reads(&mut played.client, "Protect Party")?;
        for (name, value) in [
            ("Shared experience", "Enabled, waiting for eligibility"),
            ("Eligible", "No"),
            ("Damage reduction", "6%"),
            ("Auto attack", "12%"),
            ("Spell damage", "7%"),
            ("Spell healing", "13%"),
            ("Mantra", "+50"),
        ] {
            row_reads(&mut played.client, name, &[value])?;
        }
        without(&mut played, "Protect Party")?;
        row_reads(&mut played.client, "Mantra", &["+50"])?;

        replies.set(KIND, party(true, 120_000)?);
        press(&mut played.client, "Refresh")?;
        asked(&mut played, KIND)?;
        row_reads(&mut played.client, "Shared experience", &["\nActive"])?;
        row_reads(&mut played.client, "Eligible", &["Yes"])?;
        row_reads(&mut played.client, "Protect Party", &["\n1"])?;

        replies.refuse(KIND);
        press(&mut played.client, "Refresh")?;
        asked(&mut played, KIND)?;
        reads(
            &mut played.client,
            "Party effects could not be refreshed. Try Refresh.",
        )?;
        without(&mut played, "Shared experience")
    })
}

/// The page `potion_durations_page` of `crates/gameplay/dispatch-core` builds.
fn durations(active: Vec<PotionDuration>) -> TestResult<Vec<u8>> {
    let page = PotionDurations { active };
    page.encode().ok_or_else(|| "potion durations".into())
}

#[test]
fn the_potion_key_counts_the_effects_down_and_drops_the_one_that_ends() -> TestResult {
    const KIND: u32 = COMMAND_TYPE_POTION_DURATIONS_QUERY;
    scenario(|| {
        let potion = |source, item_id, remaining_ms| PotionDuration {
            source,
            item_id,
            percent: 0,
            remaining_ms,
        };
        let replies = Replies::default();
        replies.set(
            KIND,
            durations(vec![potion(1, 36_727, 3_000), potion(2, 7_439, 600_000)])?,
        );
        let mut played = replies.join(SIZES[0], &[CAPABILITY_POTION_DURATIONS_V1])?;
        played.client.press_chord("CTRL+ALT+SHIFT+T")?;
        asked(&mut played, KIND)?;
        row_reads(&mut played.client, "Wealth Duplex", &["00:0"])?;
        without(&mut played, "Wealth Duplex")?;
        row_reads(&mut played.client, "Berserk potion", &["09:5"])?;

        // A refused refresh says so and keeps the running effect.
        replies.refuse(KIND);
        press(&mut played.client, "Refresh")?;
        reads(
            &mut played.client,
            "Potion durations could not be refreshed. Try Refresh.",
        )?;
        row_reads(&mut played.client, "Berserk potion", &["09:"])?;

        replies.set(KIND, durations(Vec::new())?);
        press(&mut played.client, "Refresh")?;
        reads(&mut played.client, "No active potion effects")?;
        without(&mut played, "Berserk potion")
    })
}
