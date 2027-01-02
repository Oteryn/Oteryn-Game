//! The words of the reward calendar, in English and Polish.
use super::{Language, current};
use crate::bevy_shell::gameplay_dialogs::popup::context_caption;
use oteryn_client_ui::daily_reward::{CalendarDay, Reward, RewardAmount, RewardKind};

const MONTHS: [[&str; 2]; 12] = [
    ["January", "stycznia"],
    ["February", "lutego"],
    ["March", "marca"],
    ["April", "kwietnia"],
    ["May", "maja"],
    ["June", "czerwca"],
    ["July", "lipca"],
    ["August", "sierpnia"],
    ["September", "września"],
    ["October", "października"],
    ["November", "listopada"],
    ["December", "grudnia"],
];

fn polish() -> bool {
    current() == Language::Pl
}

pub(super) fn title() -> &'static str {
    context_caption("Reward Calendar", "Kalendarz nagród")
}

pub(super) fn intro(goal: u32) -> [String; 2] {
    let goal = if polish() {
        format!("Odbierz {goal} nagród z kalendarza, aby dostać nagrodę końcową.")
    } else {
        format!("Claim {goal} rewards of the calendar to get the end reward.")
    };
    let bonus = context_caption(
        "Every day you claim also raises your experience bonus.",
        "Każdy odebrany dzień zwiększa też premię do doświadczenia.",
    );
    [goal, bonus.into()]
}

pub(super) fn progress() -> &'static str {
    context_caption("Progress:", "Postęp:")
}

pub(super) fn claimed_of(claimed: u32, goal: u32) -> String {
    if polish() {
        format!("Odebrane nagrody: {claimed} z {goal}")
    } else {
        format!("Claimed rewards: {claimed} of {goal}")
    }
}

pub(super) fn bonus() -> &'static str {
    context_caption(
        "Your experience bonus from the calendar.",
        "Twoja premia do doświadczenia z kalendarza.",
    )
}

pub(super) fn claim() -> &'static str {
    context_caption("Claim", "Odbierz")
}
pub(super) fn claimed() -> &'static str {
    context_caption("Claimed", "Odebrano")
}
pub(super) fn missed() -> &'static str {
    context_caption("Missed", "Minęło")
}
pub(super) fn close() -> &'static str {
    context_caption("Close", "Zamknij")
}
pub(super) fn available() -> &'static str {
    context_caption("Available for:", "Dostępne przez:")
}
pub(super) fn unlocks() -> &'static str {
    context_caption("Unlocks in:", "Otwarcie za:")
}
pub(super) fn later() -> &'static str {
    context_caption(
        "This reward is not available yet.",
        "Ta nagroda nie jest jeszcze dostępna.",
    )
}
pub(super) fn refused() -> &'static str {
    context_caption(
        "The server does not support calendar rewards yet. Nothing was claimed.",
        "Serwer nie obsługuje jeszcze nagród z kalendarza. Nic nie odebrano.",
    )
}

pub(super) fn date(day: &CalendarDay) -> String {
    let month = usize::from(day.month).checked_sub(1);
    let Some([english, polish_name]) = month.and_then(|month| MONTHS.get(month)) else {
        return day.day.to_string();
    };
    if polish() {
        format!("{:02} {polish_name}", day.day)
    } else {
        format!("{english} {:02}", day.day)
    }
}

pub(super) fn amount(amount: RewardAmount) -> String {
    match amount {
        RewardAmount::Count(count) => format!("+{count} x"),
        RewardAmount::Tenths(tenths) if tenths % 10 == 0 => format!("+{}%", tenths / 10),
        RewardAmount::Tenths(tenths) => format!("+{}.{}%", tenths / 10, tenths % 10),
    }
}

/// The name of a reward, with the time of a bonus behind it.
pub(super) fn name(reward: Reward) -> String {
    let name = match reward.kind {
        RewardKind::PreyWildcards => context_caption("Prey Wildcards", "Karty Prey"),
        RewardKind::CosmeticTokens => context_caption("Cosmetic Tokens", "Żetony kosmetyczne"),
        RewardKind::HuntingTaskPoints => {
            context_caption("Hunting Task Points", "Punkty zadań łowieckich")
        }
        RewardKind::Presents => {
            context_caption("Presents from Santa Claus", "Prezenty od Mikołaja")
        }
        RewardKind::Onslaught => context_caption("Onslaught", "Onslaught"),
        RewardKind::BountyPoints => context_caption("Bounty Points", "Punkty zleceń"),
        RewardKind::Transcendence => context_caption("Transcendence", "Transcendence"),
        RewardKind::Loot => context_caption("Loot", "Łupy"),
        RewardKind::WeaponProficiencyXp => context_caption(
            "Weapon Proficiency XP",
            "Doświadczenie w posługiwaniu się bronią",
        ),
        RewardKind::Momentum => context_caption("Momentum", "Momentum"),
        RewardKind::Ruse => context_caption("Ruse", "Ruse"),
        RewardKind::BestiaryProgress => context_caption(
            "Chance for Extra Bestiary Progress",
            "Szansa na dodatkowy postęp w bestiariuszu",
        ),
        RewardKind::Amplification => context_caption("Amplification", "Amplification"),
        RewardKind::BountyTaskXp => context_caption("Bounty Task XP", "Doświadczenie za zlecenia"),
    };
    match reward.minutes {
        0 => name.into(),
        minutes if minutes % 60 == 0 => lasting(name, &format!("{}h", minutes / 60)),
        minutes => lasting(name, &format!("{minutes}min")),
    }
}

fn lasting(name: &str, time: &str) -> String {
    let link = context_caption("for", "na");
    format!("{name} {link} {time}")
}

/// The date and every reward of a day, one in a line.
pub(super) fn whole_day(day: &CalendarDay) -> String {
    let mut text = date(day);
    for reward in &day.rewards {
        text.push('\n');
        text.push_str(&amount(reward.amount));
        text.push(' ');
        text.push_str(&name(*reward));
    }
    text
}
