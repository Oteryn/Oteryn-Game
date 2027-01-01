//! What the help signs of the Task Board explain, in the words of the Tibia client.
use crate::bevy_shell::{game_ui::shared::grouped, gameplay_dialogs::popup::context_caption};
use oteryn_client_ui::{localization::tr, task_board::task_board::full::Weekly};

/// The setup of the bounties: the difficulties, the lists and the tokens.
pub(super) fn bounties() -> &'static str {
    context_caption(
        "Select one of three Bounty tasks to complete and earn a reward.\n\n\
         Tasks are grouped by difficulty:\n\n   \
         Beginner tasks include easy creatures.\n   \
         Adept tasks include easy and medium creatures.\n   \
         Expert tasks include medium and hard creatures.\n   \
         Master tasks include hard and challenging creatures.\n\n\
         You can change the difficulty at any time, but it only takes effect\n\
         when selecting your next task.\n\n\
         Use the Preferred List to customise which tasks can appear when\n\
         you roll.\n\n\
         Tasks can be re-rolled using Reroll Tokens. One token can be\n\
         claimed for free each day. You can store up to 10 Reroll Tokens at\n\
         a time.\n\n\
         There is a chance for Silver and Gold tasks to appear, which grant\n\
         greater rewards.",
        "Wybierz jedno z trzech zleceń, wykonaj je i odbierz nagrodę.\n\n\
         Zlecenia są podzielone według trudności:\n\n   \
         Beginner: łatwe potwory.\n   \
         Adept: łatwe i średnie potwory.\n   \
         Expert: średnie i trudne potwory.\n   \
         Master: trudne i bardzo trudne potwory.\n\n\
         Trudność możesz zmienić w każdej chwili, ale działa ona dopiero\n\
         przy wyborze następnego zlecenia.\n\n\
         Na liście preferowanych ustalisz, jakie zlecenia mogą się\n\
         pojawić przy losowaniu.\n\n\
         Zlecenia losuje się ponownie za żetony. Jeden żeton dziennie\n\
         odbierzesz za darmo. Możesz mieć najwyżej 10 żetonów.\n\n\
         Czasem trafi się srebrne lub złote zlecenie, które daje\n\
         większą nagrodę.",
    )
}

/// Why no further token can be claimed.
pub(super) fn token_limit() -> &'static str {
    context_caption(
        "You have reached the maximum of 10 Reroll Tokens.\n\
         Complete tasks or reroll to make room for more.",
        "Masz już najwyższą liczbę 10 żetonów.\n\
         Wykonaj zlecenia lub losuj ponownie, aby zrobić miejsce.",
    )
}

/// The creatures of one difficulty.
pub(super) fn difficulty(level: u8) -> &'static str {
    match level {
        0 => context_caption(
            "Beginner tasks include easy creatures.",
            "Beginner: łatwe potwory.",
        ),
        1 => context_caption(
            "Adept tasks include easy and medium creatures.",
            "Adept: łatwe i średnie potwory.",
        ),
        2 => context_caption(
            "Expert tasks include medium and hard creatures.",
            "Expert: średnie i trudne potwory.",
        ),
        _ => context_caption(
            "Master tasks include hard and challenging creatures.",
            "Master: trudne i bardzo trudne potwory.",
        ),
    }
}

pub(super) fn talisman() -> &'static str {
    context_caption(
        "Upgrades to your Bounty Talisman are permanent and bound to\n\
         your character.\n\n\
         Equip your Bounty Talisman to activate its effects, but they only\n\
         apply when battling creatures from your active Bounty Task.\n\n\
         You can buy a Bounty Talisman from any Jeweller for 5,000 gold.",
        "Ulepszenia talizmanu są trwałe i przypisane do twojej postaci.\n\n\
         Załóż talizman, aby działał. Działa on tylko w walce z potworami\n\
         z twojego bieżącego zlecenia.\n\n\
         Talizman kupisz u każdego jubilera za 5,000 złota.",
    )
}

pub(super) fn soulseals() -> &'static str {
    context_caption(
        "You receive 1 Soulseal for each completed task. Soulseals can be\n\
         used in the Soulpit. Click the obelisk there, then your character to\n\
         open a menu where you can select a creature you want to\n\
         challenge on your own.",
        "Za każde wykonane zadanie dostajesz 1 Soulseal. Użyjesz ich\n\
         w Soulpicie: kliknij tam obelisk i wybierz potwora, z którym\n\
         chcesz walczyć w pojedynkę.",
    )
}

pub(super) fn needed_level(level: u32) -> String {
    format!(
        "{} {level}",
        context_caption(
            "The minimum level to start this difficulty is",
            "Najniższy poziom dla tej trudności to"
        )
    )
}

/// The tasks of the week that are done: kills and deliveries.
pub(super) fn done(weekly: &Weekly) -> [usize; 2] {
    let kills = weekly.kills.iter();
    let deliveries = weekly.deliveries.iter();
    [
        kills.filter(|task| task.current >= task.required).count(),
        deliveries.filter(|task| task.delivered).count(),
    ]
}

pub(super) fn progress(weekly: &Weekly) -> String {
    let [kills, deliveries] = done(weekly);
    format!(
        "{}: {kills}\n{}: {deliveries}\n{}: {}",
        tr!("Kill Tasks"),
        tr!("Delivery Tasks"),
        context_caption("Total", "Razem"),
        kills + deliveries
    )
}

/// How the points of the week add up, with the amounts of the server's `task_board_full.rs`.
pub(super) fn points(weekly: &Weekly) -> String {
    let [kills, deliveries] = done(weekly).map(|tasks| u64::try_from(tasks).unwrap_or_default());
    let each = match weekly.difficulty {
        0 => 25,
        1 => 50,
        2 => 100,
        _ => 110,
    };
    let base = kills * each + deliveries * DELIVERY_POINTS;
    let multiplier = u64::from(weekly.multiplier);
    let points = context_caption("Hunting Task Points", "Punkty zadań");
    format!(
        "{points}:\n\n   {kills} * {each}  ({})\n+ {deliveries} * {DELIVERY_POINTS}  ({})\n= {}  \
         {}\nx {multiplier}  {}\n= {}  {points}",
        tr!("Kill Tasks"),
        tr!("Delivery Tasks"),
        grouped(base),
        context_caption("base points", "punkty podstawowe"),
        context_caption("reward multiplier", "mnożnik nagrody"),
        grouped(base * multiplier)
    )
}
const DELIVERY_POINTS: u64 = 75;
