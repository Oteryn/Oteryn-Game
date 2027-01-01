//! Bounded projections of the immutable durable command result.
use std::collections::{BTreeMap, BTreeSet};

use crate::durability::task_board::{TaskBoardCommit, TaskBoardItem, TaskBoardRefusal};
use oteryn_gameplay_quests::quest::task_board::{self, full as rules};
use oteryn_protocol_oteryn::task_board::{self as wire, full as full_wire};

pub fn legacy(commit: &TaskBoardCommit) -> Option<wire::TaskBoardReply> {
    let balances = &commit.view.balances;
    // Legacy replies retain the balance and upgrade view of the retired board.
    // Generated hunts are available through the full reply.
    Some(wire::TaskBoardReply {
        refused: commit.refusal.is_some(),
        selected: 0,
        kills: 0,
        points: balances.points,
        bounty_points: balances.bounty_points,
        talisman_levels: balances.talisman_levels,
        talisman_bonuses: std::array::from_fn(|path| {
            task_board::talisman_bonus(path, balances.talisman_levels[path])
        }),
        talisman_next_costs: std::array::from_fn(|path| {
            task_board::talisman_upgrade_cost_for_path(path, balances.talisman_levels[path])
                .unwrap_or(0)
        }),
        tasks: Vec::new(),
    })
}

fn refusal(value: Option<&TaskBoardRefusal>) -> u8 {
    use rules::TaskBoardRefusal as Rule;
    match value {
        None => 0,
        Some(TaskBoardRefusal::Rule(rule)) => match rule {
            Rule::InvalidInput => 1,
            Rule::WrongState => 2,
            Rule::LevelTooLow => 3,
            Rule::InsufficientResources => 4,
            Rule::Cooldown => 5,
            Rule::LimitReached => 6,
            Rule::AlreadyPurchased => 7,
            Rule::RequiresOutfit => 8,
            Rule::InvalidRandomDraw => 9,
            Rule::MissingCatalogue => 10,
            Rule::ArithmeticOverflow => 11,
            Rule::RetiredAction => 12,
        },
        Some(TaskBoardRefusal::InsufficientItems) => 13,
        Some(TaskBoardRefusal::InsufficientGold) => 14,
        Some(TaskBoardRefusal::UnavailableItem) => 15,
        Some(TaskBoardRefusal::CapacityExceeded) => 16,
        Some(TaskBoardRefusal::UnsupportedEntitlement) => 17,
    }
}

fn offer(task: &rules::BountyTask, extended: bool) -> full_wire::BountyOffer {
    full_wire::BountyOffer {
        elite: extended && task.elite,
        dust: if extended { task.dust } else { 0 },
        race: task.race.clone(),
        required: task.required,
        experience: task.experience,
        points: task.points,
        grade: if extended {
            task.grade
        } else {
            task.grade.min(2)
        },
    }
}

pub(super) fn creature_page<'a>(
    races: impl Iterator<Item = &'a str>,
    page: u16,
    search: String,
) -> Option<Vec<u8>> {
    use full_wire::catalogue::{Page, SIZE};
    let needle = search.trim().to_ascii_lowercase();
    let start = usize::from(page) * SIZE;
    let mut total = 0u16;
    let mut rows = Vec::new();
    for race in races {
        if !needle.is_empty()
            && !race
                .strip_prefix("oteryn:creature.")
                .unwrap_or(race)
                .replace('_', " ")
                .to_ascii_lowercase()
                .contains(&needle)
        {
            continue;
        }
        if usize::from(total) >= start && rows.len() < SIZE {
            rows.push(race.to_owned());
        }
        total = total.checked_add(1)?;
    }
    Page {
        page,
        total,
        search,
        races: rows,
    }
    .encode()
    .ok()
}

#[test]
fn creature_pages_search_the_whole_generation() {
    let source = (0..15)
        .map(|id| format!("oteryn:creature.cave_rat_{id:02}"))
        .collect::<Vec<_>>();
    let bytes =
        creature_page(source.iter().map(String::as_str), 1, "Cave Rat".into()).unwrap_or_default();
    let decoded = full_wire::catalogue::Page::decode(&bytes);
    assert!(decoded.is_ok_and(|p| p.total == 15 && p.races == source[12..] && !p.has_next()));
}

pub fn full(
    commit: &TaskBoardCommit,
    include_results: bool,
    canonical_items: Option<&BTreeMap<u16, TaskBoardItem>>,
) -> Option<full_wire::Reply> {
    let view = &commit.view;
    let data = &view.data;
    let balances = &view.balances;
    let weekly_results = if include_results {
        if let Some(board) = data.weekly.as_ref().filter(|board| board.finished) {
            let (points, soulseals) = board.rewards().ok()?;
            Some(full_wire::WeeklyResults {
                period: u64::try_from(board.period).ok()?,
                points,
                soulseals,
            })
        } else {
            None
        }
    } else {
        None
    };
    let board = data.weekly.as_ref().filter(|board| !board.finished);
    let weekly = if let Some(board) = board {
        let (points, seals) = board.rewards().ok()?;
        let (_, _, multiplier) = board.completion_summary().ok()?;
        let experience = rules::weekly_experience(view.level, board.difficulty).ok()?;
        let mut kills = board
            .kills
            .iter()
            .map(|task| full_wire::KillTask {
                race: task.race.clone(),
                required: task.required,
                current: task.current,
            })
            .collect::<Vec<_>>();
        kills.push(full_wire::KillTask {
            race: String::new(),
            required: board.any_required,
            current: board.any_kills,
        });
        full_wire::Weekly {
            started: true,
            difficulty: board.difficulty,
            expanded: data.expansion,
            multiplier: u8::try_from(multiplier).ok()?,
            kill_experience: experience,
            delivery_experience: experience,
            pending_points: u64::from(points),
            pending_soulseals: u64::from(seals),
            kills,
            deliveries: board
                .deliveries
                .iter()
                .map(|task| {
                    let item = match canonical_items {
                        Some(items) => view
                            .delivery_definition_refs
                            .get(&task.item_id)
                            .copied()
                            .or_else(|| {
                                items
                                    .get(&task.item_id)
                                    .map(|item| item.definition_ref.get())
                            })?,
                        None => u32::from(task.item_id),
                    };
                    Some(full_wire::DeliveryTask {
                        item,
                        required: task.required,
                        current: if task.delivered {
                            task.required
                        } else {
                            view.delivery_available
                                .get(&task.item_id)
                                .copied()
                                .unwrap_or(0)
                        },
                        delivered: task.delivered,
                    })
                })
                .collect::<Option<_>>()?,
        }
    } else {
        full_wire::Weekly {
            started: false,
            difficulty: 0,
            expanded: data.expansion,
            multiplier: 1,
            kill_experience: 0,
            delivery_experience: 0,
            pending_points: 0,
            pending_soulseals: 0,
            kills: Vec::new(),
            deliveries: Vec::new(),
        }
    };
    let bounty = &data.bounty;
    let active = bounty.active.as_ref();
    let mut talisman = [full_wire::TalismanPath::default(); 4];
    for (path, target) in talisman.iter_mut().enumerate() {
        let level = balances.talisman_levels[path];
        *target = full_wire::TalismanPath {
            level: u16::try_from(level).ok()?,
            bonus: u16::try_from(task_board::talisman_bonus(path, level)).ok()?,
            next_cost: u16::try_from(
                task_board::talisman_upgrade_cost_for_path(path, level).unwrap_or(0),
            )
            .ok()?,
        };
    }
    let shop = rules::SHOP_OFFERS
        .iter()
        .map(|item| {
            let at_limit =
                item.kind == rules::TaskBoardShopKind::Promotion && data.promotion_points >= 50;
            Some(full_wire::ShopOffer {
                index: item.id,
                kind: match item.kind {
                    rules::TaskBoardShopKind::Item => 0,
                    rules::TaskBoardShopKind::Mount => 1,
                    rules::TaskBoardShopKind::Outfit => 2,
                    rules::TaskBoardShopKind::ItemDouble => 3,
                    rules::TaskBoardShopKind::Promotion => 4,
                },
                price: if at_limit {
                    0
                } else {
                    rules::shop_price(item, data.promotion_points).ok()?
                },
                primary: if item.kind == rules::TaskBoardShopKind::Promotion {
                    u32::from(data.promotion_points.min(50))
                } else {
                    u32::from(item.appearance_or_item)
                },
                secondary: u32::from(item.second_item.unwrap_or(0)),
                addon: item.addon,
                bought: at_limit || data.shop_purchases.contains(&item.id),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(full_wire::Reply {
        weekly_results,
        refusal: refusal(commit.refusal.as_ref()),
        period: u64::try_from(view.period).ok()?,
        points: u64::try_from(balances.points).ok()?,
        bounty_points: u64::try_from(balances.bounty_points).ok()?,
        soulseals: u64::try_from(balances.soulseals).ok()?,
        weekly,
        bounty: full_wire::Bounty {
            elite: include_results && bounty.elite,
            daily_bounty_claimed_for_committed_reset: view
                .daily_reset_day
                .is_some_and(|day| data.daily_bounty_claimed_for_committed_reset(day)),
            state: match bounty.state {
                rules::BountyStatus::None => 0,
                rules::BountyStatus::Selection => 1,
                rules::BountyStatus::Active => 2,
                rules::BountyStatus::Completed => 3,
            },
            difficulty: bounty.difficulty,
            selected: active.map_or(Some(0), |task| task.slot.checked_add(1))?,
            current: active.map_or(0, |task| task.current),
            rerolls: view.reroll_tokens,
            daily_reroll_at: if canonical_items.is_some() {
                view.daily_reroll_at
            } else {
                0
            },
            offers: bounty
                .offers
                .iter()
                .map(|task| offer(task, include_results))
                .collect(),
            active: active.map(|task| offer(task, include_results)),
            lists: bounty
                .lists
                .iter()
                .map(|slot| full_wire::ListSlot {
                    unlocked: slot.unlocked,
                    preferred: slot.preferred.clone().unwrap_or_default(),
                    unwanted: slot.unwanted.clone().unwrap_or_default(),
                })
                .collect(),
        },
        talisman,
        shop,
    })
}

pub fn markers(
    commit: &TaskBoardCommit,
    generation: Option<([u8; 32], &[crate::domain::bestiary::BestiaryRace])>,
    has_native_definition: impl Fn(&str, &str) -> bool,
) -> full_wire::Markers {
    let generation_progress = generation.map(|(digest, races)| {
        // The database stores stable keys. Convert to the one-based Bestiary
        // IDs only within this generation's ordered catalogue.
        let completed = commit
            .view
            .bestiary_counts
            .iter()
            .filter_map(|(key, count)| {
                let index = races.binary_search_by(|race| race.key().cmp(key)).ok()?;
                (*count >= races[index].final_kill_threshold()).then_some(index + 1)
            })
            .collect::<BTreeSet<_>>();
        (digest, races, completed)
    });
    let complete = |task_generation: Option<[u8; 32]>, key: &str| -> Option<()> {
        let (digest, races, completed) = generation_progress.as_ref()?;
        if key.is_empty() || task_generation.as_ref() != Some(digest) {
            return None;
        }
        let index = races.binary_search_by(|race| race.key().cmp(key)).ok()?;
        (completed.contains(&(index + 1))
            && has_native_definition(key, races[index].definition_revision()))
        .then_some(())
    };
    let mut markers = full_wire::Markers::default();
    let data = &commit.view.data;
    if let Some(weekly) = data.weekly.as_ref().filter(|board| !board.finished) {
        for (index, task) in weekly
            .kills
            .iter()
            .take(full_wire::MAX_KILL_TASKS)
            .enumerate()
        {
            if complete(task.content_generation, &task.race).is_some() {
                markers.weekly_bestiary |= 1 << index;
            }
        }
    }
    let bounty = &data.bounty;
    let offers = bounty
        .offers
        .iter()
        .take(full_wire::MAX_BOUNTY_OFFERS)
        .enumerate()
        .map(|(index, task)| (1 << index, task));
    let active = bounty
        .active
        .iter()
        .map(|task| (full_wire::ACTIVE_BOUNTY_MARKER, task));
    for (bit, task) in offers.chain(active) {
        if task.rarity_bonus_raised_grade == Some(true) && task.grade > 0 {
            markers.bounty_rarity_bonus |= bit;
        }
        if complete(task.content_generation, &task.race).is_some() {
            markers.bounty_bestiary |= bit;
        }
    }
    markers
}
