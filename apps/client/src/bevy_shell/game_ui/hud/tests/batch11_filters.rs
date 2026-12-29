//! Every filter button of the battle list under a real pointer in the whole client.
use super::super::battle::Filter;
use super::*;
use crate::bevy_shell::click_harness::{Client, SIZES, TestResult, scenario};
use oteryn_client_runtime::{cui3::battle_metadata::PlayerMetadata, party_skull::PartyIcon};

/// One creature of each kind that a filter names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Npc,
    Monster,
    Summon,
    /// A skulled player of this vocation, in no party and in another guild.
    Vocation(u8),
    NoSkull,
    PartyMember,
    Guildmate,
}
use Kind::{Guildmate, Monster, NoSkull, Npc, PartyMember, Summon, Vocation};

pub(super) const KINDS: [Kind; 11] = [
    Npc,
    Monster,
    Summon,
    Vocation(1),
    Vocation(2),
    Vocation(3),
    Vocation(4),
    Vocation(5),
    NoSkull,
    PartyMember,
    Guildmate,
];
const PLAYERS: [Kind; 8] = [
    Vocation(1),
    Vocation(2),
    Vocation(3),
    Vocation(4),
    Vocation(5),
    NoSkull,
    PartyMember,
    Guildmate,
];
/// `doCreatureFitFilters` in `game_battle/battle.lua`: what each button hides. A summon is a
/// monster there.
const HIDES: [(Filter, &[Kind]); 12] = [
    (Filter::Players, &PLAYERS),
    (Filter::Npcs, &[Npc]),
    (Filter::Monsters, &[Monster, Summon]),
    (Filter::Summons, &[Summon]),
    (Filter::NonSkull, &[NoSkull]),
    (Filter::Party, &[PartyMember]),
    (Filter::Guild, &[Guildmate]),
    (Filter::Vocation(1), &[Vocation(1)]),
    (Filter::Vocation(2), &[Vocation(2)]),
    (Filter::Vocation(3), &[Vocation(3)]),
    (Filter::Vocation(4), &[Vocation(4)]),
    (Filter::Vocation(5), &[Vocation(5)]),
];

/// The creatures of `KINDS`, side by side below the player.
pub(super) fn rows() -> Vec<(Kind, WorldSpatialEntity)> {
    KINDS
        .into_iter()
        .zip(1_u8..)
        .map(|(kind, number)| {
            let mut entity = row(7);
            entity.entity.identity = [number; 16];
            entity.position.x = 94 + i32::from(number);
            entity.position.y = 101;
            entity.kind = match kind {
                Npc => EntityKind::Npc,
                Monster | Summon => EntityKind::Creature,
                _ => EntityKind::Player,
            };
            (kind, entity)
        })
        .collect()
}

pub(super) fn client(size: [u32; 2]) -> TestResult<Client> {
    Client::new(size, |owner, outbox| {
        let rows = rows();
        let of = |wanted: Kind| {
            rows.iter()
                .find_map(|(kind, row)| (*kind == wanted).then_some(row.entity))
        };
        let summon = of(Summon).ok_or("summon")?;
        let master = of(Vocation(1)).ok_or("master")?;
        let players = rows
            .iter()
            .filter(|(_, row)| row.kind == EntityKind::Player)
            .map(|(kind, row)| {
                (
                    PartyIcon {
                        entity: row.entity,
                        shield: if *kind == PartyMember { 4 } else { 0 },
                        skull: if *kind == NoSkull { 0 } else { 3 },
                    },
                    PlayerMetadata {
                        entity: row.entity,
                        vocation: match kind {
                            Vocation(vocation) => Some(*vocation),
                            _ => None,
                        },
                        same_guild: Some(*kind == Guildmate),
                    },
                )
            })
            .collect();
        let entities: Vec<_> = rows.iter().map(|(_, row)| *row).collect();
        outbox.bevy_hud_fixture(&entities, None);
        outbox.bevy_battle_facts(players, (summon, master));
        let play = owner.play.as_mut().ok_or("play")?;
        play.view = play.view.clone().with_entities(entities)?;
        Ok(())
    })
}

/// The kinds that the battle list shows.
fn listed(app: &mut App) -> Vec<Kind> {
    rows()
        .into_iter()
        .filter(|(_, row)| attack_control(app, row.entity).is_some())
        .map(|(kind, _)| kind)
        .collect()
}

pub(super) fn button(app: &mut App, wanted: Filter) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &HudAction)>()
        .iter(world)
        .find_map(|(entity, action)| {
            matches!(action.command, Command::BattleFilter(filter) if filter == wanted)
                .then_some(entity)
        })
}

#[test]
fn each_battle_filter_click_hides_its_own_kind_and_the_next_click_shows_it() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = client(size)?;
            client.wait("a row of each kind", |app| listed(app) == KINDS)?;
            for (filter, hidden) in HIDES {
                let name = format!("{filter:?}");
                let rest: Vec<Kind> = KINDS
                    .into_iter()
                    .filter(|kind| !hidden.contains(kind))
                    .collect();
                let mut seen = Vec::new();
                for expected in [rest.as_slice(), KINDS.as_slice()] {
                    client.click(&name, |app| button(app, filter))?;
                    client
                        .wait("the filtered list", |app| {
                            seen = listed(app);
                            seen == expected
                        })
                        .map_err(|error| format!("{name}: {error}; shown {seen:?}"))?;
                }
            }
        }
        Ok(())
    })
}
