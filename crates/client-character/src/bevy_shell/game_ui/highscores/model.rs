use super::*;
use oteryn_client_runtime::highscores::{catalogue::WorldType, wire::WorldId};

/// The four filters the player sets before Submit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Draft {
    world: Option<WorldId>,
    world_type: Option<WorldType>,
    category: u32,
    vocation: u32,
}
impl Draft {
    pub(super) fn of(panel: &HighscoresPanel) -> Self {
        Self {
            world: panel.world,
            world_type: panel.world_type,
            category: panel.category,
            vocation: panel.vocation,
        }
    }

    /// The panel with the picked filters in place of those of its list.
    pub(super) fn shown(draft: Option<Self>, panel: &HighscoresPanel) -> HighscoresPanel {
        let mut shown = panel.clone();
        if let Some(draft) = draft {
            shown.world = draft.world;
            shown.world_type = draft.world_type;
            shown.category = draft.category;
            shown.vocation = draft.vocation;
        }
        shown
    }
}

/// The filters after this pick, or `None` for a choice the server does not offer.
pub(super) fn pick(shown: &HighscoresPanel, kind: Kind) -> Option<Draft> {
    let mut draft = Draft::of(shown);
    match kind {
        Kind::PickCategory(category) => {
            oteryn_client_ui::highscores_loyalty::category_selection(
                category,
                shown.loyalty_selected,
            )?;
            draft.category = category;
        }
        Kind::PickVocation(vocation)
            if (vocation as usize) < oteryn_client_ui::highscores::VOCATIONS.len() =>
        {
            draft.vocation = vocation;
        }
        Kind::World(world) => draft.world = world,
        Kind::WorldType(kind) if shown.catalogue_selected => {
            draft.world = oteryn_client_ui::highscores::typed_world(shown, draft.world, kind)?;
            draft.world_type = kind;
        }
        _ => return None,
    }
    Some(draft)
}

pub(super) fn request_action(panel: &HighscoresPanel, kind: Kind) -> Option<Request> {
    if !panel.selected || panel.pending {
        return None;
    }
    Some(match kind {
        Kind::Submit => Request::Submit {
            world: panel.world,
            world_type: panel.world_type,
            category: panel.category,
            vocation: panel.vocation,
        },
        Kind::First | Kind::Previous => {
            if panel.reply.as_ref()?.page <= 1 {
                return None;
            }
            if kind == Kind::First {
                Request::First
            } else {
                Request::Previous
            }
        }
        Kind::Last | Kind::Next => {
            if !panel.can_advance() {
                return None;
            }
            if matches!(kind, Kind::Last)
                && panel
                    .reply
                    .as_ref()
                    .is_some_and(|r| r.total_pages.is_some())
            {
                Request::Last
            } else {
                Request::Next
            }
        }
        Kind::Own => {
            panel.own_page()?;
            Request::ShowMe
        }
        Kind::Close
        | Kind::Dismiss
        | Kind::Menu(_)
        | Kind::PickCategory(_)
        | Kind::PickVocation(_)
        | Kind::Protection(_)
        | Kind::World(_)
        | Kind::WorldType(_) => return None,
    })
}
pub(super) struct Row {
    pub cells: [String; 6],
    pub color: Color,
    pub background: Color,
}
pub(super) fn world_label(
    world: Option<oteryn_client_runtime::highscores::wire::WorldId>,
    worlds: &[(oteryn_client_runtime::highscores::wire::WorldId, String)],
) -> String {
    world.map_or_else(
        || oteryn_client_ui::tr!("Current world").into(),
        |id| {
            worlds
                .iter()
                .find(|(known, _)| *known == id)
                .map(|(_, name)| name.clone())
                .unwrap_or_else(|| widgets::local("Unknown world", "Nieznany świat").to_owned())
        },
    )
}
pub(super) fn table_rows<'a>(
    panel: &'a HighscoresPanel,
    worlds: &'a [(oteryn_client_runtime::highscores::wire::WorldId, String)],
) -> impl Iterator<Item = Row> + 'a {
    panel.reply.iter().flat_map(move |reply| {
        reply.rows.iter().enumerate().map(move |(index, row)| Row {
            cells: [
                format!("{}.", row.rank),
                row.name.clone(),
                widgets::term(&row.vocation).to_owned(),
                world_label(reply.world, worlds),
                row.level.to_string(),
                super::super::shared::grouped(row.value),
            ],
            color: if reply
                .own_row
                .as_ref()
                .is_some_and(|own| own.name == row.name && own.rank == row.rank)
            {
                Color::srgb_u8(0x60, 0xf8, 0x60)
            } else {
                source::TEXT_COLOR
            },
            background: if index % 2 == 0 {
                Color::srgb_u8(48, 48, 48)
            } else {
                Color::srgb_u8(60, 60, 60)
            },
        })
    })
}
pub(super) fn updated_text(panel: &HighscoresPanel, now: i64) -> String {
    panel
        .reply
        .as_ref()
        .map(|reply| {
            let minutes = now.saturating_sub(reply.computed_at).max(0) / 60000;
            match minutes {
                0 => oteryn_client_ui::tr!("Last updated just now").into(),
                1 => oteryn_client_ui::tr!("Last updated 1 minute ago").into(),
                2..60 => oteryn_client_ui::lfmt!("Last updated {} minutes ago", minutes),
                _ => oteryn_client_ui::lfmt!("Last updated {} h ago", (minutes + 30) / 60),
            }
        })
        .unwrap_or_default()
}

/// Which list the table shows. The place in the table is kept only while this stays the same.
pub(super) type TableKey = (
    Option<oteryn_client_runtime::highscores::wire::WorldId>,
    Option<oteryn_client_runtime::highscores::catalogue::WorldType>,
    u32,
    u32,
    Option<u32>,
);

pub(super) fn table_key(panel: &HighscoresPanel) -> TableKey {
    (
        panel.world,
        panel.world_type,
        panel.category,
        panel.vocation,
        panel.reply.as_ref().map(|reply| reply.page),
    )
}
