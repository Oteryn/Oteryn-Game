//! What the tab of the round picture says, read from the panel; the drawing is in `perks`.
use super::*;

#[derive(PartialEq)]
pub(super) enum Chosen {
    Nothing(String),
    Slice {
        points: u16,
        capacity: u16,
        dedication: Vec<String>,
        conviction: String,
        details: Vec<String>,
    },
    Vessel {
        slot: u8,
        name: String,
        lines: Vec<String>,
        gem: Option<u8>,
        open: bool,
    },
    Perk {
        name: String,
        points: u32,
        maximum: u32,
        stages: Vec<(bool, String, Vec<String>)>,
    },
}
#[derive(PartialEq)]
pub(super) struct Steps {
    pub shown: bool,
    pub add: bool,
    pub remove: bool,
    pub left: String,
    pub hint: String,
}
#[derive(PartialEq)]
pub(super) struct Information {
    pub presets: bool,
    /// The points, the gain of each point, the conviction perk and what it gives.
    pub slice: Option<Vec<String>>,
    pub gift: Vec<String>,
    pub waiting: bool,
}
#[derive(PartialEq)]
pub(super) struct Book {
    pub presets: bool,
    pub rows: Vec<(String, u32)>,
    pub current: Option<usize>,
    pub editable: bool,
    pub changed: bool,
    pub vessels: Vec<u8>,
}
#[derive(PartialEq)]
pub(super) struct Gains {
    pub summary: bool,
    pub dedication: Vec<String>,
    pub conviction: Vec<String>,
    /// Name, points, the points of the next stage and the stage.
    pub revelations: Vec<(String, u32, u32, usize)>,
}
/// The points of a domain; the server may count more for a full Revelation Mastery slice.
fn domain_points(panel: &WheelPanel, domain: usize) -> u32 {
    model::SLOT_DOMAINS
        .iter()
        .zip(panel.points)
        .filter(|(slice, _)| usize::from(**slice) == domain)
        .map(|(_, points)| u32::from(points))
        .sum()
}
/// The stage the server names for the build, or the one the points reach.
pub(super) fn stage(panel: &WheelPanel, domain: usize) -> usize {
    let Some(perk) = diagram::metadata(panel).and_then(|reply| reply.revelations.get(domain))
    else {
        return 0;
    };
    let plain = |text: &str| -> String {
        text.chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|letter| letter.to_ascii_lowercase())
            .collect()
    };
    let name = plain(&perk.name);
    let points = domain_points(panel, domain);
    let reached = perk
        .stages
        .iter()
        .take_while(|stage| points >= stage.minimum_points)
        .count();
    lines(panel)
        .iter()
        .filter_map(|line| line.split_once(": revelation stage "))
        .find(|(key, _)| plain(key) == name)
        .and_then(|(_, stage)| stage.trim().parse().ok())
        .unwrap_or(reached)
}

/// What the build gives: that of the drawn points, or of the saved ones while they are not valid.
fn lines(panel: &WheelPanel) -> &[String] {
    match diagram::current(panel).or_else(|| diagram::metadata(panel)) {
        Some(reply) if panel.dirty() && !reply.draft.is_empty() => &reply.draft,
        Some(reply) => &reply.current,
        None => &[],
    }
}

/// What a full slice gives; a vessel slice gives what the server's vessels say.
fn conviction(panel: &WheelPanel, name: &str, full_slot: &[String]) -> Vec<String> {
    if !model::is_vessel_node(name) {
        return full_slot.to_vec();
    }
    let bonus = panel
        .vessel_board
        .as_ref()
        .map_or(1, |board| board.node_bonus);
    vec![model::vessel_node_perk(bonus)]
}

pub(super) fn chosen(panel: &WheelPanel, state: &State) -> Chosen {
    let Some(reply) = diagram::metadata(panel).filter(|reply| reply.nodes.len() == 36) else {
        return Chosen::Nothing(
            if panel.pending.is_some() || panel.diagram.pending.is_some() {
                oteryn_client_ui::tr!("Waiting for the server…").into()
            } else {
                oteryn_client_ui::tr!("Wheel allocation is unavailable in this session.").into()
            },
        );
    };
    match state.pick {
        Pick::None => Chosen::Nothing(String::new()),
        Pick::Slice(index) => {
            let Some(node) = reply.nodes.get(index) else {
                return Chosen::Nothing(String::new());
            };
            let details = conviction(panel, &node.name, &node.full_slot);
            Chosen::Slice {
                points: panel.points[index],
                capacity: node.capacity,
                dedication: node.per_point.clone(),
                conviction: node.name.clone(),
                details,
            }
        }
        Pick::Vessel(slot) => {
            let Some(vessel) = wording::vessels(panel).into_iter().nth(usize::from(slot)) else {
                return Chosen::Nothing(String::new());
            };
            let gem = vessel.gem.and_then(|id| wording::gem(panel, id));
            Chosen::Vessel {
                slot,
                name: gem.map_or_else(
                    || tr!("Vessel contains no gem").into(),
                    |gem| wording::gem_name(gem.quality),
                ),
                lines: gem
                    .map(|gem| {
                        wording::modifiers(gem)
                            .into_iter()
                            .flat_map(|modifier| {
                                let grade = wording::active_grade(panel, modifier);
                                let effects = wording::effects(panel, modifier, grade);
                                std::iter::once(format!(
                                    "{} ({})",
                                    wording::modifier_name(panel, modifier),
                                    wording::GRADES[usize::from(grade)]
                                ))
                                .chain(effects)
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
                gem: gem.map(|gem| gem.quality),
                open: vessel.open,
            }
        }
        Pick::Perk(domain) => {
            let Some(perk) = reply.revelations.get(domain) else {
                return Chosen::Nothing(String::new());
            };
            let points = domain_points(panel, domain);
            let reached = stage(panel, domain);
            Chosen::Perk {
                name: perk.name.clone(),
                points,
                maximum: perk
                    .stages
                    .get(reached)
                    .or(perk.stages.last())
                    .map_or(0, |stage| stage.minimum_points),
                stages: perk
                    .stages
                    .iter()
                    .enumerate()
                    .map(|(index, stage)| {
                        (
                            index < reached,
                            lfmt!("Stage {} ({} points)", index + 1, stage.minimum_points),
                            stage.effects.clone(),
                        )
                    })
                    .collect(),
            }
        }
    }
}

pub(super) fn steps(panel: &WheelPanel, state: &State) -> Steps {
    let reply = diagram::metadata(panel).filter(|reply| reply.nodes.len() == 36);
    let spent: u32 = panel.points.iter().map(|points| u32::from(*points)).sum();
    let left = reply.map_or(0, |reply| reply.available.saturating_sub(spent));
    let mut next = Steps {
        shown: false,
        add: false,
        remove: false,
        left: reply.map_or_else(
            || "-".into(),
            |reply| format!("{left} / {}", reply.available),
        ),
        hint: String::new(),
    };
    let Some(reply) = reply else {
        return next;
    };
    let grades = reply.available.saturating_sub(reply.unlock_points);
    next.hint = match state
        .level
        .map(|level| level.saturating_sub(50))
        .filter(|points| *points <= reply.unlock_points)
    {
        Some(points) => lfmt!(
            "Level: {points}\nTasks and pilgrimage: {}\nEnhanced mods: {grades}",
            reply.unlock_points - points,
            points = points,
            grades = grades
        ),
        None => lfmt!(
            "Level, tasks and pilgrimage: {}\nEnhanced mods: {grades}",
            reply.unlock_points,
            grades = grades
        ),
    };
    if let Pick::Slice(index) = state.pick
        && let Some(node) = reply.nodes.get(index)
    {
        let editable = changeable(panel, state) && reply.eligible;
        let points = panel.points[index];
        next.shown = true;
        next.add = editable
            && points < node.capacity
            && left > 0
            && reply.unlock_points >= node.minimum_points
            && diagram::open(reply, &panel.points)[index];
        next.remove = editable && points > 0 && reply.removal_permitted;
    }
    next
}

pub(super) fn information(panel: &WheelPanel, state: &State) -> Information {
    let slice = state.hover.and_then(|index| {
        let node = diagram::metadata(panel)?.nodes.get(index)?;
        let mut lines = vec![format!("{} / {}", panel.points[index], node.capacity)];
        lines.extend(node.per_point.iter().cloned());
        lines.push(node.name.clone());
        lines.extend(conviction(panel, &node.name, &node.full_slot));
        Some(lines)
    });
    let mut gift = Vec::new();
    if let Some((stage, seconds)) = panel.gift_status {
        gift.push(match (stage, seconds) {
            (0, _) => oteryn_client_ui::tr!("Gift of Life is locked.").into(),
            (_, 0) => lfmt!("Gift of Life stage {stage} · Ready", stage = stage),
            _ => lfmt!(
                "Gift of Life stage {stage} · Cooldown {seconds} s",
                stage = stage,
                seconds = seconds
            ),
        });
    }
    if let Some(message) = panel.gift_activation_feedback {
        gift.push(message.into());
    } else if let Some(activation) = panel.gift_activation {
        gift.push(
            if activation.0.is_some() {
                oteryn_client_ui::tr!("Gift of Life has activated.")
            } else {
                oteryn_client_ui::tr!("No Gift of Life activation recorded.")
            }
            .into(),
        );
    }
    Information {
        presets: state.presets,
        slice,
        gift,
        waiting: panel.pending.is_some() || state.saving.is_some(),
    }
}

pub(super) fn gains(panel: &WheelPanel, state: &State) -> Gains {
    let mut next = Gains {
        summary: state.summary,
        dedication: Vec::new(),
        conviction: Vec::new(),
        revelations: Vec::new(),
    };
    for line in lines(panel) {
        // Gems have their own box, and the revelation perks their own list.
        if line.starts_with("Socketed gem ")
            || line.contains(": revelation stage ")
            || line.contains(" · ")
        {
            continue;
        }
        let list = if [
            "Maximum health",
            "Maximum mana",
            "Capacity",
            "Mitigation multiplier",
        ]
        .iter()
        .any(|name| line.starts_with(name))
        {
            &mut next.dedication
        } else {
            &mut next.conviction
        };
        list.push(line.clone());
    }
    if let Some(reply) = diagram::metadata(panel) {
        next.revelations = reply
            .revelations
            .iter()
            .enumerate()
            .map(|(domain, perk)| {
                let reached = stage(panel, domain);
                let wanted = perk
                    .stages
                    .get(reached)
                    .or(perk.stages.last())
                    .map_or(0, |stage| stage.minimum_points);
                (
                    perk.name.clone(),
                    domain_points(panel, domain),
                    wanted,
                    reached,
                )
            })
            .collect();
    }
    next
}

/// The presets by name without regard to case, with the points of each.
pub fn presets_of(panel: &WheelPanel) -> Vec<(String, u32)> {
    let mut rows: Vec<_> = panel
        .preset_book
        .0
        .iter()
        .map(|(name, code)| {
            let body = code.split('#').next().unwrap_or_default();
            let points = body
                .trim_start_matches("OW1:")
                .trim_start_matches("oteryn://wheel/v1/")
                .split(',')
                .filter_map(|points| points.trim().parse::<u32>().ok())
                .sum();
            (name.clone(), points)
        })
        .collect();
    rows.sort_by_cached_key(|(name, _)| name.to_lowercase());
    rows
}
