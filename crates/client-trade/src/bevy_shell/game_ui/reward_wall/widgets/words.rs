//! What the reward wall explains under the pointer, in the words of `game_rewardwall.lua`.
use super::{pictures::Stage, *};

pub(in super::super) fn streak() -> String {
    local(
        "This is your reward streak. As long as you claim your daily reward once between two \
         regular server saves, your reward streak keeps rising. A higher streak gives a better \
         chance to gain double weapon proficiency XP. The best bonus is reached at a reward \
         streak of 7.",
        "To twoja seria nagród. Rośnie, dopóki odbierasz nagrodę dzienną raz między kolejnymi \
         zapisami serwera. Dłuższa seria daje większą szansę na podwójne doświadczenie w \
         posługiwaniu się bronią. Najlepszą premię daje seria 7.",
    )
    .into()
}

pub(in super::super) fn time_left() -> String {
    local(
        "Claim your daily reward before the next server save to raise your reward streak by 1.",
        "Odbierz nagrodę dzienną przed następnym zapisem serwera, aby zwiększyć serię o 1.",
    )
    .into()
}

pub(super) fn jokers() -> String {
    local(
        "Daily Reward Jokers help you to keep your reward streak. If there is a day on which \
         you're unable to claim your daily reward, you can use a joker to continue your streak. \
         The more jokers you have, the more days you can cover.\nTo be on the safe side, \
         remember to collect your reward on a daily basis.",
        "Jokery pomagają utrzymać serię nagród. Gdy jednego dnia nie odbierzesz nagrody, joker \
         pozwala kontynuować serię. Im więcej masz jokerów, tym więcej dni możesz opuścić.\n\
         Na wszelki wypadek odbieraj nagrodę codziennie.",
    )
    .into()
}

pub(super) fn tokens() -> String {
    local(
        "Instant Reward Access lets you claim your daily reward without visiting a reward shrine.",
        "Żeton zdalnego odbioru pozwala odebrać nagrodę dzienną bez kapliczki nagród.",
    )
    .into()
}

/// One step of the streak bonus; `chance` is the one the player has.
pub(super) fn step(level: u8, chance: u8) -> String {
    let locked = if level > chance {
        local(" (Locked)", " (zablokowane)")
    } else {
        ""
    };
    localized_format!(
        "Double weapon proficiency XP chance: {}%{}\nThis bonus is active if you reached a reward streak of at least {}.",
        "Szansa na podwójne doświadczenie w posługiwaniu się bronią: {}%{}\nPremia działa od serii {}.",
        level,
        locked,
        level
    )
}

pub(super) fn reward(free: Tier, premium: Tier) -> String {
    localized_format!(
        "Reward for Free Accounts:\n{}\n\nReward for Premium Accounts:\n{}",
        "Nagroda dla kont darmowych:\n{}\n\nNagroda dla kont premium:\n{}",
        tier_text(free),
        tier_text(premium)
    )
}

pub(super) fn stage(stage: Stage, panel: &DailyRewardPanel) -> String {
    match stage {
        Stage::Collected => localized_format!(
            "You have already collected this daily reward.\nThe daily rewards follow a specific cycle where each day you claim it, you get another reward. The cycle repeats after {} claimed rewards. You will be able to claim this daily reward again as soon as you have reached this position in the next cycle.",
            "Ta nagroda dzienna jest już odebrana.\nNagrody tworzą cykl: każdego dnia odbierasz inną. Cykl powtarza się po {} odebranych nagrodach. Tę nagrodę odbierzesz ponownie, gdy dojdziesz do tego miejsca w następnym cyklu.",
            CYCLE_DAYS
        ),
        Stage::Locked => local(
            "This daily reward is still locked.\nFirst collect the previous daily rewards of this cycle.",
            "Ta nagroda dzienna jest jeszcze zablokowana.\nNajpierw odbierz wcześniejsze nagrody z tego cyklu.",
        )
        .into(),
        Stage::Today => {
            let mut text = String::from(local(
                "The daily reward can be claimed now.",
                "Nagrodę dzienną można teraz odebrać.",
            ));
            if panel.remote_claim_available() {
                text.push_str(local(
                    "\nIf you claim this reward now, it will cost you one Instant Reward Access.",
                    "\nOdbiór tej nagrody teraz zużyje jeden żeton zdalnego odbioru.",
                ));
            }
            if panel.wall.is_some_and(|wall| !wall.claim_enabled) {
                text.push_str(local(
                    "\nGet your daily reward for free by visiting a reward shrine.",
                    "\nOdbierz nagrodę dzienną za darmo przy kapliczce nagród.",
                ));
            }
            text
        }
    }
}
