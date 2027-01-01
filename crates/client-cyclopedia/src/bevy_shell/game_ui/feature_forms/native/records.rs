//! Lists of what the account has: achievements, punishments and Premium. The line below a list
//! describes the picked row.
use super::*;
use crate::bevy_shell::ui::sheet;
use oteryn_client_runtime::premium_overview::State as Premium;
use oteryn_client_ui::sanction_record::{notes, rows as sanction_rows};

pub(super) static ACHIEVEMENTS: Window = Window {
    width: 480.,
    footer: &[0],
    model: achievements,
    build: build_achievements,
    adjust: None,
};
pub(super) static SANCTIONS: Window = Window {
    width: 640.,
    footer: &[0],
    model: sanctions,
    build: |body, page| {
        let titles = [
            local("Punishment", "Kara"),
            local("Applies to", "Dotyczy"),
            tr!("Status"),
            local("Start", "Początek"),
            local("End", "Koniec"),
        ];
        body.header(page, &titles, SANCTION);
        let rows = Rows {
            list: 0,
            columns: SANCTION,
            icon: 0.,
        };
        body.list(page, 162., Cells::Rows(18.), rows);
        body.live(page, 0);
        body.status(page, 28.);
    },
    adjust: None,
};
pub(super) static PREMIUM: Window = Window {
    width: 420.,
    footer: &[0],
    model: premium,
    build: |body, page| {
        for text in 0..3 {
            body.live(page, text);
        }
        body.rule(page);
        let rows = Rows {
            list: 0,
            columns: &[0., 110.],
            icon: 0.,
        };
        body.list(page, 146., Cells::Rows(18.), rows);
        body.live(page, 3);
        body.status(page, 44.);
    },
    adjust: None,
};
const ACHIEVEMENT: &[f32] = &[0., 110., 50., 50.];
const SANCTION: &[f32] = &[100., 95., 60., 140., 0.];
/// The first marks and choices are the kinds; the orders follow.
const KINDS: usize = 3;
const ORDERS: usize = 4;

/// The description of the picked row, or nothing.
fn described(held: &Held, rows: &[Row], texts: &[String]) -> String {
    held.row(0, rows)
        .and_then(|(at, _)| texts.get(at).cloned())
        .unwrap_or_default()
}

fn achievements(link: &PlayLink, view: &FormView, held: &Held) -> Model {
    use oteryn_client_runtime::account_achievements::AchievementCompletion;
    let (completion, shown) = link.achievement_rows();
    let rows: Vec<Row> = shown
        .iter()
        .map(|row| Row {
            key: row.key.clone(),
            cells: vec![
                row.name.clone(),
                if row.secret { tr!("Secret") } else { "" }.into(),
                row.grade.to_string(),
                row.points.to_string(),
            ],
            ..default()
        })
        .collect();
    let descriptions: Vec<String> = shown.into_iter().map(|row| row.description).collect();
    let numbers = |field: usize, count: usize| (0..count).map(move |at| (field, at.to_string()));
    let choices: Vec<_> = numbers(1, KINDS).chain(numbers(2, ORDERS)).collect();
    let mut marks: Vec<bool> = choices
        .iter()
        .map(|(field, value)| held.value(view, *field) == value)
        .collect();
    marks.extend([
        completion == Some(AchievementCompletion::Completed),
        completion == Some(AchievementCompletion::Incomplete),
    ]);
    // The session's text: the totals, its answer, then the lists shown above.
    let mut lines = view.text.lines();
    let totals = lines.next().unwrap_or_default().to_owned();
    Model {
        status: lines.next().unwrap_or_default().to_owned(),
        texts: vec![totals, described(held, &rows, &descriptions)],
        marks,
        choices,
        lists: vec![rows],
        ..default()
    }
}

fn build_achievements(body: &mut Body, page: Entity) {
    body.live(page, 0);
    let line = body.row(page, 12.);
    for (action, mark) in [(4, KINDS + ORDERS), (5, KINDS + ORDERS + 1)] {
        body.check(line, action, mark, true);
    }
    body.header(
        page,
        &[tr!("Name"), "", tr!("Grade"), tr!("Points")],
        ACHIEVEMENT,
    );
    let rows = Rows {
        list: 0,
        columns: ACHIEVEMENT,
        icon: 0.,
    };
    body.list(page, 194., Cells::Rows(16.), rows);
    let place = body.node(
        page,
        sheet::styled(
            "achievements.answer",
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                overflow: Overflow::clip(),
                ..default()
            },
        ),
    );
    body.live(place, 1);
    let line = body.row(page, 5.);
    for action in [1, 2] {
        body.button(line, Some(action));
    }
    let filters = body.panel(page, 0., "");
    let line = body.row(filters, 5.);
    body.label(line, tr!("Search"));
    body.field(line, 0, px(180.));
    body.button(line, Some(3));
    let line = body.row(filters, 12.);
    for (at, name) in [tr!("All"), tr!("Regular"), tr!("Secret")]
        .into_iter()
        .enumerate()
    {
        body.check_choice(line, name, at, at, true);
    }
    let line = body.row(filters, 12.);
    body.label(line, tr!("Sort"));
    for (at, name) in [tr!("Name"), tr!("Points"), tr!("Grade"), tr!("Earned")]
        .into_iter()
        .enumerate()
    {
        body.check_choice(line, name, KINDS + at, KINDS + at, true);
    }
    body.status(page, 28.);
}

fn sanctions(link: &PlayLink, _: &FormView, held: &Held) -> Model {
    let panel = link.sanctions_panel();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |now| i64::try_from(now.as_millis()).unwrap_or(i64::MAX));
    let shown = sanction_rows(&panel, now);
    let reasons: Vec<String> = shown
        .iter()
        .map(|row| lfmt!("Reason: {reason}", reason = row.reason))
        .collect();
    let rows: Vec<Row> = shown
        .into_iter()
        .enumerate()
        .map(|(at, row)| Row {
            key: at.to_string(),
            cells: vec![
                row.kind.into(),
                row.scope.into(),
                row.status.into(),
                row.start,
                row.end.unwrap_or_default(),
            ],
            ink: (!row.active).then_some(GREY),
            chosen: at == 0,
            ..default()
        })
        .collect();
    Model {
        status: notes(&panel).join("\n"),
        texts: vec![described(held, &rows, &reasons)],
        lists: vec![rows],
        ..default()
    }
}

/// The session's answer in the player's language. That a read worked is no news: the window
/// shows what it brought.
fn premium_answer(feedback: &str) -> &str {
    match feedback {
        "Premium observation received from your game session." => "",
        "Premium overview is unavailable in this session." => local(
            "Premium overview is unavailable in this session.",
            "Stan Premium jest niedostępny w tej sesji.",
        ),
        "Invalid Premium observation refused." | "Inconsistent Premium observation refused." => {
            local(
                "The server sent an invalid Premium status.",
                "Serwer wysłał nieprawidłowy stan Premium.",
            )
        }
        "Current Premium authority is unavailable. Last known data is unconfirmed." => local(
            "Current Premium authority is unavailable. Last known data is unconfirmed.",
            "Serwer nie zna teraz stanu Premium. Pokazano ostatnie znane dane.",
        ),
        "The session has ended." => tr!("The session has ended."),
        _ => feedback,
    }
}

/// The server's name or description of a Premium benefit in the player's language.
fn benefit(text: &str) -> &str {
    match text {
        "Premium channels" => local("Premium channels", "Kanały Premium"),
        "Enter Premium-only channels when the world and channel permit it." => local(
            "Enter Premium-only channels when the world and channel permit it.",
            "Wchodź na kanały tylko dla Premium, jeśli świat i kanał na to pozwalają.",
        ),
        "Promotion benefits" => local("Promotion benefits", "Korzyści z promocji"),
        "Use promotion benefits while the character has the required promotion." => local(
            "Use promotion benefits while the character has the required promotion.",
            "Korzystaj z promocji, gdy postać ją ma.",
        ),
        "Premium spells" => local("Premium spells", "Zaklęcia Premium"),
        "Use learned Premium spells when vocation, level and other spell rules permit it." => {
            local(
                "Use learned Premium spells when vocation, level and other spell rules permit it.",
                "Używaj poznanych zaklęć Premium, jeśli pozwalają na to profesja i poziom.",
            )
        }
        "Private channels" => local("Private channels", "Prywatne kanały"),
        "Create private channels where the channel service is available." => local(
            "Create private channels where the channel service is available.",
            "Twórz prywatne kanały rozmów tam, gdzie są dostępne.",
        ),
        "House services" => local("House services", "Usługi domów"),
        "Qualify for Premium-gated house services, subject to ownership and world rules." => local(
            "Qualify for Premium-gated house services, subject to ownership and world rules.",
            "Korzystaj z usług domów dla Premium, zgodnie z zasadami świata.",
        ),
        _ => text,
    }
}

fn premium(link: &PlayLink, view: &FormView, held: &Held) -> Model {
    let (feedback, facts) = link.premium_overview_facts();
    let answer = premium_answer(&feedback);
    let mut status: Vec<String> = Vec::new();
    if !answer.is_empty() {
        status.push(answer.into());
    }
    let Some(facts) = facts else {
        // The window asks by itself when it opens.
        status.push(if view.pending {
            tr!("Waiting for the server").into()
        } else {
            tr!("\nPremium status unavailable. Refresh to try again.")
                .trim()
                .into()
        });
        return Model {
            status: status.join("\n"),
            lists: vec![Vec::new()],
            ..default()
        };
    };
    // An account without Premium has nothing to confirm.
    let claimed = matches!(facts.state, Premium::Active | Premium::Unavailable);
    if !facts.current && claimed {
        status.push(
            local(
                "Current access is not confirmed; refresh for a new observation.",
                "To ostatnie znane dane. Odśwież, aby zobaczyć obecny stan.",
            )
            .into(),
        );
    }
    let state = match facts.state {
        Premium::Active => tr!("Active"),
        Premium::Expired => tr!("Expired"),
        Premium::Revoked => tr!("Revoked"),
        Premium::Scheduled => local("Starts later", "Zacznie się później"),
        Premium::None => tr!("None"),
        Premium::Unavailable => local("Unknown", "Nieznany"),
    };
    let mut texts = vec![format!("{}: {state}", tr!("Status"))];
    match facts.until_ms {
        Some(until) => {
            let (days, hours) = (facts.left_seconds / 86_400, facts.left_seconds / 3_600 % 24);
            texts.push(format!(
                "{}: {}",
                local("Ends", "Koniec"),
                oteryn_client_ui::house::format_ownership_date(until)
            ));
            let day = if days == 1 {
                local("day", "dzień")
            } else {
                local("days", "dni")
            };
            let hour = if hours == 1 {
                local("hour", "godz.")
            } else {
                local("hours", "godz.")
            };
            let left = if days > 0 {
                format!("{days} {day}, {hours} {hour}")
            } else {
                let minutes = facts.left_seconds / 60 % 60;
                format!("{hours} {hour}, {minutes} min")
            };
            texts.push(format!("{}: {left}", local("Remaining", "Pozostało")));
        }
        None => texts.extend([String::new(), String::new()]),
    }
    let rows: Vec<Row> = facts
        .features
        .iter()
        .enumerate()
        .map(|(at, (title, available, _))| Row {
            key: title.clone(),
            cells: vec![
                benefit(title).into(),
                if *available {
                    local("Available", "Dostępne")
                } else if !claimed {
                    local("Needs Premium", "Wymaga Premium")
                } else {
                    local("Not confirmed", "Niepotwierdzone")
                }
                .into(),
            ],
            ink: (!available).then_some(GREY),
            chosen: at == 0,
            ..default()
        })
        .collect();
    let descriptions: Vec<String> = facts
        .features
        .iter()
        .map(|(.., text)| benefit(text).to_owned())
        .collect();
    texts.push(described(held, &rows, &descriptions));
    Model {
        status: status.join("\n"),
        texts,
        lists: vec![rows],
        ..default()
    }
}
