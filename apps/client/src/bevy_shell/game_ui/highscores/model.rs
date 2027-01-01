use super::*;
pub(super) fn request_action(panel: &HighscoresPanel, kind: Kind) -> Option<Request> {
    if !panel.selected || panel.pending {
        return None;
    }
    Some(match kind {
        Kind::PreviousCategory | Kind::Category => {
            let categories =
                oteryn_client_ui::highscores_loyalty::categories(panel.loyalty_selected);
            let current = categories
                .iter()
                .position(|(id, _)| *id == panel.category)?;
            Request::Filter {
                category: categories[(current
                    + if kind == Kind::PreviousCategory {
                        categories.len() - 1
                    } else {
                        1
                    })
                    % categories.len()]
                .0,
                vocation: panel.vocation,
            }
        }
        Kind::PreviousVocation | Kind::Vocation => Request::Filter {
            category: panel.category,
            vocation: (panel.vocation + if kind == Kind::PreviousVocation { 5 } else { 1 }) % 6,
        },
        Kind::PickCategory(category) => {
            oteryn_client_ui::highscores_loyalty::category_selection(
                category,
                panel.loyalty_selected,
            )?;
            Request::Filter {
                category,
                vocation: panel.vocation,
            }
        }
        Kind::PickVocation(vocation)
            if (vocation as usize) < oteryn_client_ui::highscores::VOCATIONS.len() =>
        {
            Request::Filter {
                category: panel.category,
                vocation,
            }
        }
        Kind::Protection(_) | Kind::PickVocation(_) | Kind::Menu(_) | Kind::Dismiss => return None,
        Kind::World(world) => Request::World(world),
        Kind::WorldType(kind) => Request::WorldType(kind),
        Kind::Refresh if panel.catalogue_selected => Request::Catalogue,
        Kind::Refresh => Request::Refresh,
        Kind::First | Kind::Previous => {
            if panel.reply.as_ref()?.page <= 1 {
                return None;
            }
            Request::Previous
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
        Kind::Close | Kind::WorldInput => return None,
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
                .unwrap_or_else(|| oteryn_client_ui::highscores::world_text(id))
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
                row.rank.to_string(),
                row.name.clone(),
                widgets::term(&row.vocation).to_owned(),
                world_label(reply.world, worlds),
                row.level.to_string(),
                row.value.to_string(),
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
                _ => oteryn_client_ui::lfmt!("Last updated {} minutes ago", minutes),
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
