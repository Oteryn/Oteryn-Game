use super::{Action, HighscoresPanel};
use oteryn_client_runtime::highscores::{
    catalogue, command,
    wire::{HighscoresQuery, decode_highscores_result},
};
use oteryn_client_runtime::server_mechanic::{
    CommandStatus, ServerMechanicCommand, ServerMechanicResponse,
};
pub fn request(p: &mut HighscoresPanel, action: Action) -> Option<ServerMechanicCommand> {
    if !p.selected || p.pending {
        return None;
    }
    p.busy_retry = None;
    p.refresh_expired_snapshot = false;
    let unread_catalogue = p.catalogue_selected && !p.catalogue_loaded;
    if let Action::Submit {
        world,
        world_type,
        category,
        vocation,
    } = action
    {
        if crate::highscores_loyalty::category_selection(category, p.loyalty_selected).is_none()
            || vocation > 5
            || (world_type.is_some() && !p.catalogue_selected)
        {
            return None;
        }
        if unread_catalogue {
            // The query follows the World list, with the filters kept here.
            p.world = world;
            p.world_type = world_type;
            p.category = category;
            p.vocation = vocation;
        }
    }
    if matches!(action, Action::Catalogue)
        || (matches!(action, Action::Refresh | Action::Submit { .. }) && unread_catalogue)
    {
        if !p.catalogue_selected {
            return None;
        }
        p.pending = true;
        p.catalogue_pending = true;
        p.query = None;
        p.reply = None;
        p.feedback = None;
        let (capability, command_type) = if p.battleye_selected {
            (
                catalogue::CAPABILITY_BATTLEYE,
                catalogue::COMMAND_BATTLEYE_CATALOGUE,
            )
        } else {
            (catalogue::CAPABILITY, catalogue::COMMAND_CATALOGUE)
        };
        return Some(ServerMechanicCommand {
            capability,
            command_type,
            payload: Vec::new(),
        });
    }
    p.catalogue_pending = false;
    let mut world_type = p.world_type;
    let mut query = HighscoresQuery {
        world: p.world,
        page_count: true,
        details: true,
        category: p.category,
        vocation: p.vocation,
        page: 1,
        snapshot_id: 0,
    };
    match action {
        Action::Catalogue => return None,
        Action::WorldType(kind) => {
            if !p.catalogue_selected {
                return None;
            }
            world_type = kind;
            query.world = typed_world(p, query.world, kind)?;
        }
        Action::Submit {
            world,
            world_type: kind,
            category,
            vocation,
        } => {
            world_type = kind;
            query.world = world;
            query.category = category;
            query.vocation = vocation;
        }
        Action::Refresh => {}
        Action::World(world) => {
            if p.catalogue_selected
                && let Some(kind) = world_type
                && !p.catalogue.iter().any(|entry| {
                    Some(entry.world) == world.or(p.admitted_world) && entry.world_type == kind
                })
            {
                p.feedback = Some("Choose a World matching the selected World type".into());
                return None;
            }
            query.world = world;
        }
        Action::ShowMe => {
            let reply = p.reply.as_ref()?;
            if reply.own_page.is_none()
                && reply.own_row.as_ref().is_some_and(|own| {
                    own.rank
                        > u64::from(
                            oteryn_client_runtime::highscores::wire::MAX_HIGHSCORES_LIST_ROWS,
                        )
                })
            {
                p.feedback = Some(
                    tr!(
                        "Your rank is outside the published top 1000; your rank remains shown below"
                    )
                    .into(),
                );
                return None;
            }
            let Some(page) = p.own_page() else {
                p.feedback = Some("Your character is not in this World's selected list".into());
                return None;
            };
            query.page = page;
            query.snapshot_id = reply.snapshot_id;
        }
        Action::Filter { category, vocation } => {
            if crate::highscores_loyalty::category_selection(category, p.loyalty_selected).is_none()
                || vocation > 5
            {
                return None;
            }
            query.category = category;
            query.vocation = vocation;
        }
        Action::Last => {
            let reply = p.reply.as_ref()?;
            let last = reply.total_pages?;
            if !p.can_advance() || last > p.page_limit() || last <= reply.page {
                return None;
            }
            query.page = last;
            query.snapshot_id = reply.snapshot_id;
        }
        Action::First => {
            let reply = p.reply.as_ref().filter(|reply| reply.page > 1)?;
            query.page = 1;
            query.snapshot_id = reply.snapshot_id;
        }
        Action::Next | Action::Previous => {
            let reply = p.reply.as_ref()?;
            if matches!(action, Action::Next) {
                if !p.can_advance() {
                    return None;
                }
                query.page = reply.page + 1;
            } else {
                if reply.page <= 1 {
                    return None;
                }
                query.page = reply.page - 1;
            }
            query.snapshot_id = reply.snapshot_id;
        }
    }
    submit_query(p, query, world_type)
}

/// The World to ask for with this World type: the chosen one, or the first one of the type.
pub fn typed_world(
    p: &HighscoresPanel,
    world: Option<oteryn_client_runtime::highscores::wire::WorldId>,
    kind: Option<catalogue::WorldType>,
) -> Option<Option<oteryn_client_runtime::highscores::wire::WorldId>> {
    let target = world.or_else(|| p.reply.as_ref().and_then(|reply| reply.world));
    let mut typed = p
        .catalogue
        .iter()
        .filter(|entry| kind.is_none_or(|kind| entry.world_type == kind))
        .map(|entry| entry.world);
    if typed.clone().any(|id| Some(id) == target) {
        return Some(world);
    }
    typed.next().map(Some)
}

fn submit_query(
    p: &mut HighscoresPanel,
    query: HighscoresQuery,
    world_type: Option<oteryn_client_runtime::highscores::catalogue::WorldType>,
) -> Option<ServerMechanicCommand> {
    let command = if p.catalogue_selected {
        ServerMechanicCommand {
            capability: 507,
            command_type: 6245,
            payload: oteryn_client_runtime::highscores::catalogue::encode_query(query, world_type)
                .ok()?,
        }
    } else {
        command(query).ok()?
    };
    if (p.world, p.category, p.vocation, p.world_type)
        != (query.world, query.category, query.vocation, world_type)
    {
        p.reply = None;
    }
    p.world_type = world_type;
    p.world = query.world;
    p.category = query.category;
    p.vocation = query.vocation;
    p.query = Some(query);
    p.pending = true;
    p.feedback = None;
    Some(command)
}
pub fn apply_result(p: &mut HighscoresPanel, r: &ServerMechanicResponse) {
    use oteryn_client_runtime::cui3::refusal_detail::{
        MAX_REFUSAL_DETAIL_BYTES, split_command_refusal_detail,
    };
    let detail = match r.status {
        CommandStatus::Rejected | CommandStatus::DuplicateReplay
            if r.payload.len() == MAX_REFUSAL_DETAIL_BYTES =>
        {
            split_command_refusal_detail(&r.payload)
                .ok()
                .and_then(|(base, detail)| if base.is_empty() { detail } else { None })
        }
        _ => None,
    };
    p.busy_retry = detail
        .filter(|reason| {
            *reason == oteryn_client_runtime::cui3::refusal_detail::RefusalDetail::Busy
        })
        .and_then(|_| p.retry_action());
    let refusal = detail.map(|detail| crate::localization::tr(detail.reference_message()));
    if p.catalogue_pending {
        p.catalogue_pending = false;
        p.pending = false;
        if let Some(message) = refusal {
            p.feedback = Some(message.into());
            return;
        }
        if !matches!(
            r.status,
            CommandStatus::Accepted | CommandStatus::DuplicateReplay
        ) {
            p.feedback = Some("The server refused the World catalogue request".into());
            return;
        }
        let decoded = if p.battleye_selected {
            catalogue::decode_battleye_catalogue(&r.payload).map(|rows| {
                rows.into_iter()
                    .map(|row| (row.entry, (row.entry.world, row.battleye)))
                    .unzip()
            })
        } else {
            catalogue::decode_catalogue(&r.payload).map(|entries| (entries, Default::default()))
        };
        if let Ok((catalogue, battleye)) = decoded {
            p.catalogue = catalogue;
            p.battleye = battleye;
            p.catalogue_loaded = true;
            p.feedback = None;
        } else {
            p.feedback = Some("The server returned an invalid World catalogue".into());
        }
        return;
    }
    let Some(query) = p.query.take() else {
        return;
    };
    p.pending = false;
    if let Some(message) = refusal {
        refuse_query(p, message);
        return;
    }
    if !matches!(
        r.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) {
        refuse_query(
            p,
            if r.status == CommandStatus::DuplicateOutcomeExpired {
                tr!("The previous highscores result expired. Refresh to request another page.")
            } else {
                tr!("The server refused the highscores query.")
            },
        );
        return;
    }
    match decode_highscores_result(&r.payload) {
        Ok(reply)
            if query.world.is_none_or(|world| reply.world == Some(world))
                && reply.category == query.category
                && reply.page == query.page
                && (query.snapshot_id == 0 || query.snapshot_id == reply.snapshot_id) =>
        {
            if query.world.is_none() {
                p.admitted_world = reply.world;
            }
            p.reply = Some(reply);
        }
        _ => p.feedback = Some(tr!("The server returned invalid highscores").into()),
    }
}

pub fn refuse_query(panel: &mut HighscoresPanel, message: &str) {
    panel.pending = false;
    panel.query = None;
    panel.feedback = Some(message.into());
}

/// Continue a World catalogue refresh or replace an expired Loyalty snapshot.
pub fn catalogue_continuation(p: &mut HighscoresPanel) -> Option<ServerMechanicCommand> {
    if std::mem::take(&mut p.refresh_expired_snapshot) {
        let query = p.query.take()?;
        if !std::mem::take(&mut p.pending) {
            return None;
        }
        let world_type = p.world_type;
        let feedback = p.feedback.take();
        let command = submit_query(p, query, world_type);
        p.feedback = feedback;
        return command;
    }
    if !p.catalogue_selected || !p.catalogue_loaded || p.reply.is_some() || p.feedback.is_some() {
        return None;
    }
    request(p, Action::Refresh)
}

pub fn world_choices(
    p: &HighscoresPanel,
) -> impl Iterator<Item = &oteryn_client_runtime::highscores::catalogue::Entry> {
    p.catalogue
        .iter()
        .filter(|entry| p.world_type.is_none_or(|kind| entry.world_type == kind))
}
