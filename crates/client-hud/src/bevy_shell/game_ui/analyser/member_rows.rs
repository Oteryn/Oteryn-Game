//! Each member of the party hunt with the balance, the damage and the healing
//! (`PartyHuntAnalyser:updateWindow`).
use super::*;
use crate::bevy_shell::ui::sheet;
use crate::bevy_shell::{game_ui::shared::grouped, hints::Hint};
use oteryn_client_runtime::analyser::party::Member;
use oteryn_client_ui_bevy as source;

/// As the totals of the same window call it.
const BALANCE: [&str; 2] = ["Balance", "Bilans"];
const PLAIN: Color = Color::srgb_u8(198, 198, 198);

#[derive(Clone, PartialEq)]
struct Line {
    name: String,
    leader: bool,
    /// The server knows what this member took and spent.
    known: bool,
    /// `None` while a price is missing.
    balance: Option<i128>,
    /// `None` while the server has no numbers of this member.
    totals: Option<[u64; 4]>,
}

#[derive(Component)]
pub(super) struct List {
    generation: u64,
    shown: Vec<Line>,
}

/// One member, by name.
#[derive(Component)]
pub struct Row(pub String);

/// The balance of a member.
#[derive(Component)]
pub struct Balance;

pub(super) fn spawn(commands: &mut Commands, parent: Entity, generation: u64) {
    commands.spawn((
        ChildOf(parent),
        List {
            generation,
            shown: Vec::new(),
        },
        sheet::styled(
            "analyser.members",
            Node {
                width: percent(100.),
                flex_direction: FlexDirection::Column,
                flex_shrink: 0.,
                ..default()
            },
        ),
    ));
}

fn line(member: &Member, leader: Option<&str>) -> Line {
    let known = member.available && !member.incomplete;
    let priced = known && member.unpriced_loot == 0 && member.unpriced_supplies == 0;
    Line {
        name: member.name.clone(),
        leader: leader == Some(member.name.as_str()),
        known,
        balance: priced.then(|| i128::from(member.loot_value) - i128::from(member.supply_cost)),
        totals: member.available.then_some([
            member.loot_value,
            member.supply_cost,
            member.damage,
            member.healing,
        ]),
    }
}

fn signed(value: i128) -> String {
    let amount = grouped(u64::try_from(value.unsigned_abs()).unwrap_or(u64::MAX));
    if value < 0 {
        format!("-{amount}")
    } else {
        amount
    }
}

pub(super) fn colour(balance: Option<i128>) -> Color {
    match balance {
        None => PLAIN,
        Some(0..) => Color::srgb_u8(0x44, 0xad, 0x25),
        Some(_) => Color::srgb_u8(0xff, 0x98, 0x54),
    }
}

pub(super) fn project(
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut lists: Query<(Entity, &mut List)>,
    mut commands: Commands,
) {
    let Some(play) = &owner.play else { return };
    for (entity, mut list) in &mut lists {
        if list.generation != owner.generation() {
            continue;
        }
        let panel = play.link.analyser_panel();
        let party = play.link.party_panel();
        let leader = party
            .state
            .as_ref()
            .and_then(|state| state.members.iter().find(|member| member.leader))
            .map(|member| member.name.as_str());
        // A pasted log only has a split; its numbers never stand among the live ones.
        let lines: Vec<_> = if panel.party_import.is_some() {
            Vec::new()
        } else {
            panel
                .party
                .iter()
                .map(|member| line(member, leader))
                .collect()
        };
        if list.shown == lines {
            continue;
        }
        commands.entity(entity).despawn_children();
        for line in &lines {
            row(&mut commands, entity, &skins, line);
        }
        list.shown = lines;
    }
}

fn row(commands: &mut Commands, list: Entity, skins: &Skins, line: &Line) {
    let [loot, supplies, damage, healing] = line.totals.map_or_else(
        || std::array::from_fn(|_| "-".to_owned()),
        |totals| totals.map(grouped),
    );
    let balance = line.balance.map_or_else(|| "-".to_owned(), signed);
    let row = commands
        .spawn((
            ChildOf(list),
            Row(line.name.clone()),
            Hint(lfmt!(
                "Loot: {}\nSupplies: {}\nBalance: {}",
                loot,
                supplies,
                balance
            )),
            Pickable::default(),
            sheet::styled(
                "analyser.member",
                Node {
                    width: percent(100.),
                    flex_direction: FlexDirection::Column,
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        ))
        .id();
    let name = if !line.known {
        Color::srgb_u8(0x70, 0x70, 0x70)
    } else if line.leader {
        Color::srgb_u8(0xff, 0xda, 0x34)
    } else {
        PLAIN
    };
    let text = |commands: &mut Commands, parent: Entity, value: &str, colour: Color| {
        commands
            .spawn(source::text(value, source::font(skins.font.clone(), false)))
            .try_insert((TextColor(colour), ChildOf(parent)))
            .id()
    };
    text(commands, row, &line.name, name);
    for (label, value, colour) in [
        (
            BALANCE[usize::from(labels::polish())],
            balance,
            colour(line.balance),
        ),
        (tr!("Damage"), damage, PLAIN),
        (tr!("Healing"), healing, PLAIN),
    ] {
        let pair = commands
            .spawn((
                ChildOf(row),
                Pickable::IGNORE,
                sheet::styled(
                    "analyser.member.value",
                    Node {
                        width: percent(100.),
                        justify_content: JustifyContent::SpaceBetween,
                        ..default()
                    },
                ),
            ))
            .id();
        text(commands, pair, &format!("{label}:"), PLAIN);
        let number = text(commands, pair, &value, colour);
        if BALANCE.contains(&label) {
            commands.entity(number).try_insert(Balance);
        }
    }
}
