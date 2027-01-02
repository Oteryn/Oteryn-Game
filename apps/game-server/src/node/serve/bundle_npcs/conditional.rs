//! Source-bound conditional contacts; availability comes from the reset owner's frozen calendar.
use super::{NpcBoot, NpcPlacementError};
use crate::durability::world_event::WINTERLIGHT_WINDOW;
use crate::foundation::{ChannelRuntimeV1, MovementFacing, NpcPlacement};
use crate::map::{boot::BundleWorld, overlay::TilePos};
use oteryn_gameplay_entities::ConditionalNpcActor;
use oteryn_gameplay_world_change::owner::SeasonalWindow;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Contact {
    npc: &'static str,
    position: super::SpawnCell,
    window: Window,
    merchant: bool,
}

use crate::durability::quest_world_callback::frosty_npc;
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ConditionalContent {
    #[serde(rename = "source")]
    _source: &'static str,
    contacts: [Contact; CONTACT_COUNT],
}
// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static CALENDAR: std::sync::LazyLock<ConditionalContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/npcs/conditional-contacts.json"
    ))
    .expect("invalid conditional content")
});
const CONTACT_COUNT: usize = 4;
#[derive(serde::Deserialize, Clone, Copy)]
enum Window {
    Winterlight,
    Calendar((u8, u8), (u8, u8)),
}
impl Window {
    fn dates(self) -> SeasonalWindow {
        match self {
            Self::Winterlight => WINTERLIGHT_WINDOW,
            Self::Calendar(start, end) => SeasonalWindow { start, end },
        }
    }
}
#[test]
fn conditional_content_invariants() {
    assert_eq!(CALENDAR.contacts.len(), 4);
    assert!(CALENDAR.contacts.iter().enumerate().all(|(i, row)| {
        !CALENDAR.contacts[..i]
            .iter()
            .any(|prior| prior.npc == row.npc)
    }));
    assert!(
        CALENDAR
            .contacts
            .iter()
            .all(|c| c.position.resolve(c.npc).2 >= 0)
    );
}

pub(super) fn seasonal_merchant(npc: &str) -> bool {
    CALENDAR.contacts.iter().any(|c| c.npc == npc && c.merchant)
}

#[derive(Debug, Default)]
pub(super) struct ConditionalNpcSpawns {
    actors: [Option<ConditionalNpcActor>; CONTACT_COUNT],
    calendar: Option<(u8, u8)>,
}

impl ConditionalNpcSpawns {
    pub(super) fn admit(
        boot: Option<&NpcBoot>,
        enterable: impl Fn(TilePos) -> bool,
        bundle: Option<&BundleWorld>,
    ) -> Self {
        let actors = std::array::from_fn(|index| {
            let contact = &CALENDAR.contacts[index];
            let (x, y, z) = contact.position.resolve(contact.npc);
            let floor = -z;
            let boot = boot.filter(|boot| boot.admits(contact.npc))?;
            let position = TilePos { x, y, floor };
            let placement = if contact.npc == frosty_npc() {
                // The compiled NPC frame retains the approved cell and direction.
                let placement = boot.placement_at(frosty_npc(), position)?;
                if !enterable(position)
                    && !bundle.is_some_and(|world| frosty_solid_contact(world, position))
                {
                    return None;
                }
                placement
            } else {
                if !enterable(position) {
                    return None;
                }
                NpcPlacement {
                    x,
                    y,
                    floor,
                    direction: if seasonal_merchant(contact.npc) {
                        MovementFacing::North
                    } else {
                        MovementFacing::South
                    },
                }
            };
            ConditionalNpcActor::new(contact.npc.into(), placement).ok()
        });
        Self {
            actors,
            calendar: None,
        }
    }

    pub(super) fn set_calendar(&mut self, calendar: Option<(u8, u8)>) {
        self.calendar = calendar;
    }

    pub(super) fn is_empty(&self) -> bool {
        self.actors.iter().all(Option::is_none)
    }

    pub(super) fn tick(&mut self, runtime: &mut ChannelRuntimeV1) -> Result<(), NpcPlacementError> {
        for (contact, actor) in CALENDAR.contacts.iter().zip(&mut self.actors) {
            if let Some(actor) = actor {
                let present = self
                    .calendar
                    .is_some_and(|(month, day)| contact.window.dates().contains(month, day));
                actor.reconcile_or_defer(runtime, present)?;
            }
        }
        Ok(())
    }
}

fn frosty_solid_contact(world: &BundleWorld, position: TilePos) -> bool {
    let TilePos { x, y, floor } = position;
    // The bundle frame omits the collision exception. Require the exact pinned
    // declaration as well as the compiled placement before bypassing solidity.
    static PLACEMENTS: std::sync::LazyLock<Option<serde_json::Value>> =
        std::sync::LazyLock::new(|| {
            serde_json::from_str(include_str!(
                "../../../../../../content/world/npc-placements/placements-00000-00055.json"
            ))
            .ok()
        });
    let authored = PLACEMENTS
        .as_ref()
        .and_then(|shard| shard["records"].as_array())
        .is_some_and(|records| {
            records.iter().any(|record| {
                let declaration = &record["declaration"];
                let cell = &declaration["cell"];
                declaration["npc"] == frosty_npc()
                    && declaration["block_solid_contact"] == true
                    && cell["x"] == x
                    && cell["y"] == y
                    && cell["floor"] == -i16::from(floor)
            })
        });
    authored
        && world.base().tile(x, y, floor).is_some()
        && !world.floors().contains(position)
        && world.floors().teleport(position).is_none()
        && !world.facts().doors().blocks(position)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foundation::{ChannelId, NodeId, WorldId};
    use crate::map::boot::BootPins;
    use std::path::Path;

    const FROSTY_KEY: &str = "oteryn:npc.frosty";

    fn frosty_boot()
    -> Result<(NpcBoot, NpcPlacement, BundleWorld, ChannelRuntimeV1), Box<dyn std::error::Error>>
    {
        use crate::content::native_gameplay::{
            NativeGameplayInput, test_support::try_activate_input,
        };
        use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
        use oteryn_world_bundle::bundle::{BuildClass, Identity};
        use oteryn_world_bundle_compiler::{compile, project, source};
        use std::ffi::OsStr;

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (x, y, _) = CALENDAR.contacts[0].position.resolve(frosty_npc());
        let project = source::project_regions(&root, &[(x / 256, y / 256)])?;
        let authored = project
            .families
            .npc_placements
            .iter()
            .find(|entry| entry.npc == FROSTY_KEY)
            .ok_or("authored Frosty placement")?;
        assert!(
            project
                .families
                .npc_block_solid_contacts
                .contains(&authored.key)
        );
        let (registry, palette) = source::registry(&root, &project)?;
        let identity: Identity = serde_json::from_slice(&source::read(
            &root.join("content/world/pins/oteryn.identity.json"),
        )?)?;
        let compiled = compile::compile(
            &compile::Input {
                regions: &project.regions,
                palette: &palette,
                identity: identity.clone(),
                world: source::world_extent(&root)?,
                build_class: BuildClass::NonProduction,
                draft_areas: project::draft_areas(&project.index)?,
                families: &project.families,
            },
            &registry,
        )?;
        let content = root.join("content");
        let catalogue = NpcDataCatalogue::load(
            &content,
            OsStr::new("world"),
            npc_catalogue_preproduction_limits(),
        )?;
        let frame = super::super::read(&compiled.bytes).map_err(|error| error.to_string())?;
        let Some(mut npc_boot) = super::super::prepare(
            Some(frame),
            Some((&catalogue, &content.join("world"))),
            true,
        )
        .map_err(|error| error.to_string())?
        else {
            return Err("pinned NPC bundle did not bind".into());
        };
        let NpcBoot::Place {
            table, admitted, ..
        } = &mut npc_boot
        else {
            return Err("pinned NPC bundle did not place".into());
        };
        table.npcs.retain(|entry| entry.key == FROSTY_KEY);
        admitted.retain(|key| key == FROSTY_KEY);
        let placement = *table
            .npcs
            .first()
            .and_then(|entry| entry.placements.first())
            .ok_or("compiled Frosty placement")?;
        assert_eq!(placement.direction, MovementFacing::North);

        let world = WorldId::decode(&[1, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1])
            .map_err(|error| format!("{error:?}"))?;
        let channel = ChannelId::decode(&[1, 0, 0, 0, 0, 2, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 2])
            .map_err(|error| format!("{error:?}"))?;
        let node = NodeId::decode(&[1, 0, 0, 0, 0, 3, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 3])
            .map_err(|error| format!("{error:?}"))?;
        let input = NativeGameplayInput::from_manifest(&content.join("spells.manifest.json"))?;
        let (controller, pin) =
            try_activate_input(world, &input).map_err(|error| format!("{error:?}"))?;
        let native = controller
            .active()
            .and_then(|generation| generation.native_gameplay())
            .ok_or("pinned native gameplay")?;
        let lookup = |key: &str| crate::map::boot::native_item_definition(Some(native), key);
        // The pinned Crystal collision table marks the anchor Item as not solid.
        assert_eq!(
            lookup("oteryn:item.tibia.i6943")
                .ok_or("pinned item 6943")?
                .solid,
            Some(false)
        );
        let bundle = crate::map::boot::boot(
            &compiled.bytes,
            &BootPins {
                map_revision: format!(
                    "sha256:{}",
                    compiled
                        .digest
                        .iter()
                        .map(|byte| format!("{byte:02x}"))
                        .collect::<String>()
                ),
                bundle: crate::map::BundlePins {
                    digest: compiled.digest,
                    project_format_version: identity.project_format_version,
                    world_schema_version: identity.world_schema_version,
                    content_revision: identity.content_revision,
                    production: false,
                },
                start: TilePos {
                    x: x + 1,
                    y: y + 1,
                    floor: placement.floor,
                },
            },
            world,
            channel,
            lookup,
        )
        .map_err(|error| format!("{error:?}"))?;
        let (channel_pin, _, _, _) = pin.into_channel_parts();
        let channel_pin = super::super::super::bundle_channel_pin(&channel_pin, &bundle)
            .map_err(|error| error.to_string())?;
        let runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            channel,
            node,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            8,
            channel_pin,
        )
        .map_err(|error| format!("{error:?}"))?;
        Ok((npc_boot, placement, bundle, runtime))
    }

    #[test]
    fn train6_frosty_skips_static_bundle_placement() -> Result<(), Box<dyn std::error::Error>> {
        let (boot, _, _, mut runtime) = frosty_boot()?;
        let placed = super::super::place(&mut runtime, Some(&boot), None)
            .map_err(|error| error.to_string())?;
        assert_eq!(placed, 0, "Frosty is owned by the reset calendar");
        assert!(runtime.visible_entities().npcs.is_empty());
        Ok(())
    }

    #[test]
    fn train6_frosty_follows_committed_winterlight_window() -> Result<(), Box<dyn std::error::Error>>
    {
        let (boot, placement, world, mut runtime) = frosty_boot()?;
        let anchor = TilePos {
            x: placement.x,
            y: placement.y,
            floor: placement.floor,
        };
        let tile = world
            .base()
            .tile(anchor.x, anchor.y, anchor.floor)
            .ok_or("Frosty's shipped tile")?;
        assert_eq!(tile.appearance(1), Some(6943));
        // Crystal lets players walk on the anchor Item; only Frosty, when present, blocks it.
        assert!(
            world.enterable(anchor),
            "the shipped Frosty tile follows Crystal collision"
        );
        let mut spawns = super::super::super::channel_boot::timed_npc_spawns(
            Some(&boot),
            &[],
            Some(&world),
            None,
        );
        for (calendar, count) in [
            (None, 0),
            (Some((12, 21)), 0),
            (Some((12, 22)), 1),
            (Some((12, 22)), 1),
            (Some((1, 9)), 1),
            (Some((1, 10)), 0),
        ] {
            spawns = spawns.with_calendar(calendar);
            spawns
                .tick(
                    &mut runtime,
                    crate::world_clock::DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS,
                )
                .ok_or("world clock")?
                .map_err(|error| format!("{error:?}"))?;
            let visible = runtime.visible_entities();
            assert_eq!(visible.npcs.len(), count, "reset calendar {calendar:?}");
            if let Some(npc) = visible.npcs.first() {
                assert_eq!(runtime.npc_key(npc.actor), Some(FROSTY_KEY));
                assert_eq!(
                    (npc.position.x, npc.position.y, npc.position.floor),
                    (
                        i32::from(anchor.x),
                        i32::from(anchor.y),
                        -i16::from(anchor.floor)
                    )
                );
                let position = runtime
                    .read_movement_actor_position(npc.actor)
                    .map_err(|error| format!("{error:?}"))?;
                assert_eq!(position.facing(), Some(placement.direction));
            }
        }
        Ok(())
    }
    #[test]
    fn train6_frosty_uses_berlin_server_save_day() -> Result<(), Box<dyn std::error::Error>> {
        use crate::bestiary_postgres_harness::{Harness, TestResult, configured_admin, runtime};

        let Some(admin) = configured_admin() else {
            return Ok(());
        };
        std::thread::Builder::new().stack_size(64 << 20).spawn(move || {
            let exercise = || -> TestResult {
                runtime()?.block_on(async {
                    let h = Harness::create(admin, "train6_frosty_calendar", false).await?;
                    let result: TestResult = async {
                        let channel = super::super::tests::channel_runtime_with(8);
                        let world = channel.binding().runtime_scope().world_id();
                        let bootstrap_world = WorldId::decode(&crate::bestiary_postgres_harness::id(91))
                            .map_err(|error| format!("{error:?}"))?;
                        eprintln!("POSTGRES_STARTED T6-02 Frosty committed calendar");
                        let absent = super::super::super::channel_boot::conditional_npc_calendar(
                            &h.root, world, 0,
                        ).await.map_err(|error| error.to_string())?;
                        assert_eq!(absent, None, "an uninitialized World has no committed date");
                        for (epoch, activated, month, expected) in [
                            (1, "2026-12-22 05:59:59 Europe/Berlin", "2026-12", (12, 21)),
                            (2, "2026-12-22 10:00:00 Europe/Berlin", "2026-12", (12, 22)),
                            (3, "2027-01-10 05:59:59 Europe/Berlin", "2027-01", (1, 9)),
                            (4, "2027-01-10 10:00:00 Europe/Berlin", "2027-01", (1, 10)),
                            (5, "2027-07-01 05:59:59 Europe/Berlin", "2027-06", (6, 30)),
                            (0, "2026-12-22 10:00:00 Europe/Berlin", "2026-12", (12, 22)),
                        ] {
                            let world = if epoch == 0 { bootstrap_world } else { world };
                            let digest = [7u8; 32];
                            let mut tx = h.pool.begin().await?;
                            sqlx::query(
                                "INSERT INTO game_world_reset_epochs(
                                    world_id,reset_epoch,target_digest,map_revision,server_digest,
                                    client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month)
                                 VALUES(encode($1,'hex')::uuid,$2::text::numeric,$3,'frosty',$3,$3,$3,
                                    'TIBIA_SERVER_SAVE_BERLIN_06',1,$4::text::timestamptz,$5)",
                            )
                            .bind(world.as_bytes().as_slice()).bind(epoch.to_string())
                            .bind(digest.as_slice()).bind(activated).bind(month)
                            .execute(&mut *tx).await?;
                            if epoch != 0 {
                                sqlx::query(
                                    "INSERT INTO game_world_event_epochs(world_id,reset_epoch,active,announcement)
                                     VALUES(encode($1,'hex')::uuid,$2::text::numeric,false,'')",
                                )
                                .bind(world.as_bytes().as_slice()).bind(epoch.to_string())
                                .execute(&mut *tx).await?;
                            }
                            sqlx::query(
                                "INSERT INTO game_world_reset_active(world_id,reset_epoch)
                                 VALUES(encode($1,'hex')::uuid,$2::text::numeric)
                                 ON CONFLICT(world_id) DO UPDATE SET reset_epoch=EXCLUDED.reset_epoch",
                            )
                            .bind(world.as_bytes().as_slice()).bind(epoch.to_string())
                            .execute(&mut *tx).await?;
                            tx.commit().await?;
                            let actual = super::super::super::channel_boot::conditional_npc_calendar(
                                &h.root, world, epoch,
                            ).await.map_err(|error| error.to_string())?;
                            assert_eq!(actual, Some(expected), "activation at {activated}, epoch {epoch}");
                            if epoch != 0 {
                                assert_eq!(h.root.world_change_calendar(world, epoch).await?, expected);
                                let captured: (i16, i16) = sqlx::query_as(
                                    "SELECT month,day FROM game_world_change_calendar
                                     WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=$2::text::numeric",
                                )
                                .bind(world.as_bytes().as_slice()).bind(epoch.to_string())
                                .fetch_one(&h.pool).await?;
                                assert_eq!(captured, (i16::from(expected.0), i16::from(expected.1)));
                            }
                            if epoch == 5 {
                                let daily = h.root.world_changes(world, epoch).await?
                                    .ok_or("committed daily world changes")?;
                                assert!(daily.flower_month, "June ends at the July 1 Berlin server save");
                            }
                        }
                        Ok(())
                    }.await;
                    h.cleanup().await?;
                    result
                })
            };
            exercise().map_err(|error| error.to_string())
        })?.join().map_err(|_| "Frosty calendar regression failed on the PostgreSQL thread")?
            .map_err(Into::into)
    }
}
