//! What the tab of the round picture says, read from the panel; the drawing is in `perks`.
use super::*;

#[derive(PartialEq)]
pub(super) enum Chosen {
    Nothing(String),
    Slice(Slice),
    Vessel {
        slot: u8,
        name: String,
        lines: Vec<String>,
        gem: Option<u8>,
        open: bool,
    },
    Perk {
        name: String,
        about: &'static str,
        points: u32,
        maximum: u32,
        stages: Vec<(bool, String, Vec<String>)>,
        /// Whether the button for the state of Gift of Life works now, on that perk only.
        gift: Option<bool>,
    },
}
/// A line about a perk and whether it counts now; a spell augment names its level.
#[derive(Clone, PartialEq)]
pub(super) struct Detail {
    pub reached: bool,
    pub level: Option<usize>,
    pub text: String,
}
#[derive(Clone, PartialEq)]
pub(super) struct Slice {
    pub points: u16,
    pub capacity: u16,
    /// What the points give now, and below the pointer what one of them gives.
    pub dedication: Vec<String>,
    pub each: String,
    pub conviction: String,
    pub about: &'static str,
    /// What the perk gives.
    pub details: Vec<Detail>,
}
#[derive(PartialEq)]
pub(super) struct Steps {
    pub shown: bool,
    pub add: bool,
    pub remove: bool,
    pub left: String,
    pub hint: String,
    /// Why points cannot be taken back now.
    pub kept: &'static str,
}
#[derive(PartialEq)]
pub(super) struct Information {
    pub presets: bool,
    /// The slice under the pointer, or else the chosen one.
    pub slice: Option<Slice>,
    /// Whether this character can use its wheel.
    pub eligible: bool,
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
    pub dedication: Vec<words::Row>,
    pub conviction: Vec<words::Row>,
    /// What the vessels and the mods of their gems give together.
    pub vessels: Vec<String>,
    /// What the revelation perks add to damage and healing, in thousandths, once it is known.
    pub damage: Option<u64>,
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

/// What the perk of a slice gives, and whether it does so now. A spell augment has two levels:
/// each full slice of the same perk, wherever it is, counts for one.
fn conviction(
    panel: &WheelPanel,
    reply: &oteryn_client_runtime::wheel_presentation::Reply,
    index: usize,
) -> Vec<Detail> {
    let Some(node) = reply.nodes.get(index) else {
        return Vec::new();
    };
    let full = panel.points[index] >= node.capacity;
    if model::is_vessel_node(&node.name) {
        let bonus = panel
            .vessel_board
            .as_ref()
            .map_or(1, |board| board.node_bonus);
        return vec![Detail {
            reached: full,
            level: None,
            text: words::vessel_slice(bonus),
        }];
    }
    if let Some(stages) = words::augment(&node.name) {
        let reached = reply
            .nodes
            .iter()
            .zip(panel.points)
            .filter(|(other, points)| other.name == node.name && *points >= other.capacity)
            .count();
        return stages
            .into_iter()
            .enumerate()
            .map(|(level, text)| Detail {
                reached: level < reached,
                level: Some(level),
                text: text.to_owned(),
            })
            .collect();
    }
    node.full_slot
        .iter()
        .filter_map(|line| words::full(line))
        .map(|text| Detail {
            reached: full,
            level: None,
            text,
        })
        .collect()
}

/// What the points of a slice give together.
fn dedication(points: u16, per_point: &[String]) -> Vec<String> {
    per_point
        .iter()
        .map(|line| words::total(line, points))
        .collect()
}
/// "Each point: +2 Hit Points"; empty while the server told nothing.
fn each(per_point: &[String]) -> String {
    if per_point.is_empty() {
        return String::new();
    }
    let gains: Vec<_> = per_point.iter().map(|line| words::each(line)).collect();
    lfmt!("Each point: {}", gains.join(", "))
}

/// What the full vessel slices and the mods of the gems in the vessels give.
pub(super) fn vessels(panel: &WheelPanel) -> Vec<String> {
    let damage = lines(panel)
        .iter()
        .find_map(|line| words::vessel_damage(line));
    damage
        .map(words::damage_and_healing)
        .into_iter()
        .chain(wording::gem_totals(panel))
        .collect()
}

/// What the tab says about one slice.
fn slice(
    panel: &WheelPanel,
    reply: &oteryn_client_runtime::wheel_presentation::Reply,
    index: usize,
) -> Option<Slice> {
    let node = reply.nodes.get(index)?;
    let points = panel.points[index];
    Some(Slice {
        points,
        capacity: node.capacity,
        dedication: dedication(points, &node.per_point),
        each: each(&node.per_point),
        conviction: node.name.clone(),
        about: words::about(&node.name),
        details: conviction(panel, reply, index),
    })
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
            slice(panel, reply, index).map_or_else(|| Chosen::Nothing(String::new()), Chosen::Slice)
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
                    |gem| wording::gem_name(panel, gem.quality),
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
                about: words::about(&perk.name),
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
                            words::stage_effects(&stage.effects),
                        )
                    })
                    .collect(),
                gift: (perk.name == "Gift of Life")
                    .then(|| panel.pending.is_none() && state.saving.is_none()),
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
        kept: "",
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
        if points > 0 && !reply.removal_permitted {
            next.kept = words::removal_refused();
        }
    }
    next
}

pub(super) fn information(panel: &WheelPanel, state: &State) -> Information {
    let chosen = match state.pick {
        Pick::Slice(index) => Some(index),
        _ => None,
    };
    let reply = diagram::metadata(panel).filter(|reply| reply.nodes.len() == 36);
    let slice = state
        .hover
        .or(chosen)
        .and_then(|index| slice(panel, reply?, index));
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
        eligible: reply.is_none_or(|reply| reply.eligible),
        gift,
        waiting: panel.pending.is_some() || state.saving.is_some(),
    }
}

pub(super) fn gains(panel: &WheelPanel, state: &State) -> Gains {
    let mut next = Gains {
        summary: state.summary,
        dedication: Vec::new(),
        conviction: Vec::new(),
        vessels: vessels(panel),
        damage: diagram::metadata(panel).map(|_| 0),
        revelations: Vec::new(),
    };
    let mut dedication = words::DEDICATION.map(words::Gain::nothing);
    for line in lines(panel) {
        // Gems have their own box, and the revelation perks their own list.
        if let Some(damage) = words::revelation_damage(line) {
            next.damage = Some(next.damage.unwrap_or(0).saturating_add(damage));
        }
        if line.starts_with("Socketed gem ")
            || line.contains(": revelation stage ")
            || line.contains(" · ")
        {
            continue;
        }
        match words::Gain::read(line).filter(words::Gain::dedicated) {
            Some(gain) => {
                for row in &mut dedication {
                    if row.name == gain.name {
                        *row = gain;
                    }
                }
            }
            None => next.conviction.extend(words::conviction(line)),
        }
    }
    if diagram::metadata(panel).is_some() {
        next.dedication = dedication.iter().map(words::Gain::entry).collect();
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
