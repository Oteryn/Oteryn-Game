//! A33: using, turning, breaking, eating, stepping on and throwing at the things fixed on the
//! map. The ids, results, texts, effects and times come from
//! tools/qualification/cue_audit/a33_use.tsv, which a33_use.py writes from Crystal 201189f8 (the
//! source column names the file and line). Every id is tried on one public placed sample that the
//! test finds in the served map; full_row_a33_more.rs holds the action of each family.
//! OTERYN_E2E_ROW_PART 0 (the default) uses and turns things, part 1 is everything else.
//! OTERYN_E2E_A33_BATCH=start:len selects rows of that part.
use super::*;
use full_row_a17::{Steps, require};
use full_row_a32::{
    Atlas, Client, Slots, WALKER, WITNESS, amount, batch, enter, first_part, leave, point, scope,
    walker, world_atlas,
};

const TABLE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tools/qualification/cue_audit/a33_use.tsv"
));
const BATCH: &str = "OTERYN_E2E_A33_BATCH";
/// The release of a lost session takes at most 160 s (character_release.rs), a case far less.
const CASE_SECONDS: u64 = 300;

#[derive(Debug)]
pub(super) struct Case {
    pub(super) family: &'static str,
    pub(super) name: &'static str,
    /// The carried item that is used on the thing, 0 for the bare hand.
    pub(super) tool: u32,
    pub(super) before: u16,
    /// What it becomes, 0 for nothing; the poses of a turned thing in their order.
    pub(super) after: Vec<u16>,
    /// What the player gains, one of several; for a switch what the next use makes of it.
    pub(super) product: &'static str,
    /// What falls to the ground there.
    pub(super) ground: Option<(u32, u32)>,
    /// Shown at the thing (`at`) or at the player (`me`).
    pub(super) effect: Option<(&'static str, u32)>,
    /// The possible texts.
    pub(super) texts: Vec<&'static str>,
    /// Seconds until the thing is the old one again.
    pub(super) back: Option<u64>,
    pub(super) note: &'static str,
    source: &'static str,
}

impl Case {
    /// A `name=value` of the note.
    pub(super) fn noted(&self, name: &str) -> Option<&'static str> {
        self.note
            .split(',')
            .filter_map(|field| field.split_once('='))
            .find(|(field, _)| *field == name)
            .map(|(_, value)| value)
    }

    fn supplies(&self) -> TestResult<Vec<(u32, u32)>> {
        let mut wanted = Vec::new();
        if self.tool != 0 {
            wanted.push((self.tool, 1));
        }
        if let Some(carry) = self.noted("carry") {
            wanted.push(amount(carry)?);
        }
        Ok(wanted)
    }
}

/// Where a thrown item lands from here: `x/y/z` of the table, with z growing downwards.
pub(super) fn landing(case: &Case, at: TilePos) -> TestResult<TilePos> {
    let shift = case.noted("shift").ok_or("expected a shift in the note")?;
    let fields: Vec<_> = shift.split('/').collect();
    let &[x, y, z] = fields.as_slice() else {
        return Err(format!("expected x/y/z, saw {shift:?}").into());
    };
    let moved = town_actions::offset(at, x.parse()?, y.parse()?)
        .ok_or_else(|| format!("{at:?} shifted by {shift} leaves the map"))?;
    Ok(TilePos {
        floor: moved.floor - z.parse::<i8>()?,
        ..moved
    })
}

fn cases() -> TestResult<Vec<Case>> {
    TABLE
        .lines()
        .skip(1)
        .map(|line| -> TestResult<Case> {
            let fields: Vec<&'static str> = line.split('\t').collect();
            let &[
                family,
                name,
                tool,
                before,
                after,
                product,
                ground,
                effect,
                texts,
                back,
                note,
                source,
            ] = fields.as_slice()
            else {
                return Err(format!("expected 12 columns, saw {line:?}").into());
            };
            Ok(Case {
                family,
                name,
                tool: tool.parse()?,
                before: before.parse()?,
                after: after.split('/').map(str::parse).collect::<Result<_, _>>()?,
                product,
                ground: (!ground.is_empty()).then(|| amount(ground)).transpose()?,
                effect: effect
                    .split_once(':')
                    .map(|(place, id)| TestResult::Ok((place, id.parse()?)))
                    .transpose()?,
                texts: texts.split('|').filter(|text| !text.is_empty()).collect(),
                back: (!back.is_empty()).then(|| back.parse()).transpose()?,
                note,
                source,
            })
        })
        .collect()
}

/// A public place of the case: outside houses, with a free tile beside it where the player can
/// log out, and fit for what the family does there.
fn fits(atlas: &Atlas, case: &Case, at: TilePos) -> bool {
    let world = atlas.world;
    let open = |at: TilePos| world.facts().house_id(at).is_none();
    let Ok((stand, _)) = atlas.beside(at) else {
        return false;
    };
    if !open(at) || !open(stand) || !atlas.may_leave(stand) {
        return false;
    }
    match case.family {
        "trap" => world.enterable(at) && !full_row_a18::protected(world, at),
        "wall" => !world.enterable(at),
        "fall" => landing(case, at)
            .is_ok_and(|to| world.enterable(to) && !world.floors().contains(to) && open(to)),
        "squelcher" => case
            .noted("at")
            .is_some_and(|place| point(place).ok() == Some(at)),
        _ => true,
    }
}

/// The first fitting place of every case: the index of the case, the tile and the id there.
fn samples(atlas: &Atlas, batch: &[&Case]) -> TestResult<BTreeMap<usize, (TilePos, u16)>> {
    let mut wanted: BTreeMap<u16, Vec<usize>> = BTreeMap::new();
    for (index, case) in batch.iter().enumerate() {
        if case.family != "rotate_refused" {
            wanted.entry(case.before).or_default().push(index);
        }
    }
    let refused = batch
        .iter()
        .position(|case| case.family == "rotate_refused");
    let rotatable: std::collections::BTreeSet<u16> = cases()?
        .iter()
        .filter(|case| case.family == "rotate")
        .map(|case| case.before)
        .collect();
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let mut found = BTreeMap::new();
    oteryn_world_bundle::bundle::visit(&bytes, |manifest, sector| {
        let floor = sector.floor;
        for spot in &sector.tiles {
            let at = TilePos {
                x: spot.x,
                y: spot.y,
                floor,
            };
            let ids: Vec<Option<u16>> = spot
                .items
                .iter()
                .map(|item| {
                    crate::map::palette_appearance(&manifest.palette[item.palette as usize].key)
                })
                .collect();
            for (item, id) in spot.items.iter().zip(&ids) {
                let Some(id) = *id else { continue };
                // The same thing twice on a tile would hide which one changed.
                if item.depth != 0 || ids.iter().filter(|other| **other == Some(id)).count() != 1 {
                    continue;
                }
                if item.attrs.unique.is_some()
                    && rotatable.contains(&id)
                    && let Some(index) = refused
                    && !found.contains_key(&index)
                    && let Some(case) = batch.get(index)
                    && fits(atlas, case, at)
                {
                    found.insert(index, (at, id));
                }
                for &index in wanted.get(&id).into_iter().flatten() {
                    let Some(case) = batch.get(index) else {
                        continue;
                    };
                    // A script of its own may sit on a numbered thing (destroy.lua refuses them).
                    let numbered = item.attrs.unique.is_some()
                        || item.attrs.action.is_some()
                        || item.attrs.teleport.is_some();
                    if (!numbered || matches!(case.family, "vein" | "squelcher"))
                        && !found.contains_key(&index)
                        && fits(atlas, case, at)
                    {
                        found.insert(index, (at, id));
                    }
                }
            }
        }
        Ok(())
    })?;
    Ok(found)
}

/// What the player did before in this run and Crystal remembers for hours or days.
#[derive(Default)]
pub(super) struct Memory {
    pub(super) dug: bool,
    pub(super) vain: bool,
}

/// One case at its place.
pub(super) struct Stage<'a> {
    pub(super) clients: &'a SeamClients<'a>,
    pub(super) atlas: &'a Atlas,
    pub(super) case: &'a Case,
    pub(super) at: TilePos,
    /// The thing that is there now.
    pub(super) id: u16,
    pub(super) stand: TilePos,
    pub(super) direction: StepDirection,
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut steps = Steps::new("A33");
    Box::pin(journey(&mut steps, clients)).await;
    steps.finish("things-on-the-map");
}

async fn journey(steps: &mut Steps, clients: &SeamClients<'_>) {
    let Some((cases, atlas)) = steps
        .check("table", 60, async {
            let (start, len) = batch(BATCH)?;
            let first = first_part()?;
            let chosen: Vec<Case> = cases()?
                .into_iter()
                .filter(|case| {
                    matches!(case.family, "switch" | "rotate" | "rotate_refused") == first
                })
                .skip(start)
                .take(len)
                .collect();
            require(
                !chosen.is_empty(),
                ("expected rows in the batch", start, len),
            )?;
            Ok((chosen, world_atlas(clients)?))
        })
        .await
    else {
        return;
    };
    let batch: Vec<&Case> = cases.iter().collect();
    let Some(places) = steps
        .check("places", 120, async { samples(&atlas, &batch) })
        .await
    else {
        return;
    };
    character_prep::declare_seeded(
        "A33.full",
        "a level 1000 knight with Premium, placement, an empty stomach, tools and pearls to throw",
        "reach one placed sample of every thing without the journey and the shopping",
    );
    let Some(slots) = steps
        .check(
            "walker",
            240,
            walker(clients, "NODE_BOOT_P02_ACCOUNT", "sweep-knight"),
        )
        .await
    else {
        return;
    };
    let mut memory = Memory::default();
    for (index, case) in batch.iter().enumerate() {
        match places.get(&index) {
            Some(&place) => {
                steps
                    .check(
                        case.name,
                        CASE_SECONDS,
                        Box::pin(play(clients, &slots, &atlas, case, place, &mut memory)),
                    )
                    .await;
            }
            None => steps.blocked(
                &[case.name],
                "no placed sample outside houses, without a number and with a free tile beside it",
            ),
        }
    }
}

/// Put both players there, act, and take them away again.
async fn play(
    clients: &SeamClients<'_>,
    slots: &Slots,
    atlas: &Atlas,
    case: &Case,
    (at, id): (TilePos, u16),
    memory: &mut Memory,
) -> TestResult {
    let clients = &scope(clients, slots);
    let (stand, direction) = atlas.beside(at)?;
    let stage = Stage {
        clients,
        atlas,
        case,
        at,
        id,
        stand,
        direction,
    };
    // A thing thrown down or up is seen only on the floor where it lands.
    let scene = if case.family == "fall" {
        landing(case, at)?
    } else {
        at
    };
    let spot = character_prep::nearby_start(atlas.world, scene, |near| {
        near != stand
            && near != at
            && near != scene
            && atlas.clear(near)
            && atlas.may_leave(near)
            && atlas.world.facts().house_id(near).is_none()
    })
    .ok_or_else(|| format!("{} at {at:?}: no free tile for a second player", case.name))?;
    let mut witness = enter(clients, WITNESS, spot, "second player at the thing").await?;
    let walker = full_e2ef4::keep_alive(&mut witness, ready(&stage)).await;
    let result = match walker {
        Ok(mut walker) => {
            let result = Box::pin(full_row_a33_more::act(
                &stage,
                &mut walker,
                &mut witness,
                memory,
            ))
            .await;
            leave(atlas, walker).await;
            result
        }
        Err(error) => Err(format!("preparation: {error}").into()),
    };
    leave(atlas, witness).await;
    let faults = result.unwrap_or_else(|error| vec![error.to_string()]);
    if faults.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{} thing {id} at {at:?}, player at {stand:?}: {}; oracle: {}",
        case.name,
        faults.join("; "),
        case.source
    )
    .into())
}

/// The player beside the thing with what the case needs in the pack.
async fn ready(stage: &Stage<'_>) -> TestResult<Client> {
    if stage.case.family == "food" {
        hungry(stage.clients).await?;
    }
    let mut client = enter(stage.clients, WALKER, stage.stand, "beside the thing").await?;
    let prepared: TestResult = async {
        let wanted = if matches!(stage.case.family, "trash" | "fall" | "wall") {
            let carried = full_row_w19b::carried(&client)?;
            if full_row_a33_more::THROWN
                .iter()
                .any(|id| carried.contains_key(id))
            {
                Vec::new()
            } else {
                full_row_a33_more::THROWN
                    .iter()
                    .map(|&id| (id, 1))
                    .collect()
            }
        } else {
            stage.case.supplies()?
        };
        supply(stage.clients, &mut client, wanted).await
    }
    .await;
    if let Err(error) = prepared {
        leave(stage.atlas, client).await;
        return Err(error);
    }
    Ok(client)
}

/// Grant what is missing; only a new admission shows granted items.
async fn supply(
    clients: &SeamClients<'_>,
    client: &mut Client,
    wanted: Vec<(u32, u32)>,
) -> TestResult {
    let carried = full_row_w19b::carried(client)?;
    let mut missing: Vec<(u32, u32)> = wanted
        .into_iter()
        .filter(|(id, count)| carried.get(id).copied().unwrap_or(0) < u64::from(*count))
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    missing.sort_unstable();
    character_prep::grant_items(client, &missing).await?;
    again(clients, client).await
}

/// Log out and come back to the same tile.
pub(super) async fn again(clients: &SeamClients<'_>, client: &mut Client) -> TestResult {
    harness_support::seed_logout(client).await?;
    wait_character_released(clients, WALKER).await?;
    *client = connect_character(clients, 0x32, WALKER).await?;
    Ok(())
}

/// Empty the stomach of the released player, so that no food meets "You are full.".
async fn hungry(clients: &SeamClients<'_>) -> TestResult {
    wait_character_released(clients, WALKER).await?;
    let (Some(character), mut database) = (
        clients.characters.get(WALKER),
        sqlx::PgConnection::connect(clients.url).await?,
    ) else {
        return Err("expected a dedicated walker, absent".into());
    };
    let changed = sqlx::query(
        "UPDATE game_character_last_positions SET
             rest = CASE WHEN rest IS NULL THEN NULL
                 ELSE ARRAY[rest[1], 0, rest[3], rest[4]] END,
             write_sequence = write_sequence + 1
         WHERE character_id = encode($1, 'hex')::uuid AND world_id = encode($2, 'hex')::uuid",
    )
    .bind(character.as_slice())
    .bind(clients.world.as_slice())
    .execute(&mut database)
    .await?
    .rows_affected();
    require(changed == 1, ("expected one emptied stomach", changed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qualification_a33_table_is_complete() -> TestResult {
        let cases = cases()?;
        let count = |family: &str| cases.iter().filter(|case| case.family == family).count();
        assert_eq!(count("rotate"), 149);
        assert!(count("switch") >= 118);
        let names: std::collections::BTreeSet<_> = cases.iter().map(|case| case.name).collect();
        assert_eq!(names.len(), cases.len());
        for case in cases.iter().filter(|case| case.family == "fall") {
            landing(
                case,
                TilePos {
                    x: 100,
                    y: 100,
                    floor: -7,
                },
            )?;
        }
        Ok(())
    }
}
