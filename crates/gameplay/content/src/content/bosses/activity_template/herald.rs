//! The pinned Crystal 201189f8 heraldoffirefields spell in Herald's source room.
use super::QualifiedActivityRoomTemplate;
use crate::content::{LogicalCell, QualifiedNativeEntryRoom, native_gameplay::NativeGameplayState};

#[derive(Clone, Copy, Debug)]
pub struct HeraldFireFieldAttack(());

impl HeraldFireFieldAttack {
    pub const INTERVAL_US: u64 = source::INTERVAL_US;
    pub const DELAY_US: u64 = source::DELAY_US;
    pub const EFFECT: u16 = source::EFFECT;
    pub const CREATURE: &str = super::HERALD_CREATURE;
    pub const ITEM: &str = source::ITEM;
    pub const FIRE_ITEMS: [&str; 3] = source::FIRE_ITEMS;
    // data-global/scripts/spells/monster/herald_of_fire_firefields.lua
    pub const BODY: [u8; 32] = [
        0x8a, 0xec, 0xe1, 0x16, 0xed, 0x66, 0xf0, 0x1c, 0xf0, 0x40, 0x74, 0x3d, 0x75, 0x79, 0xcd,
        0xc1, 0xf3, 0x2e, 0x57, 0x2a, 0x01, 0x8b, 0xd4, 0xbe, 0xb5, 0x5c, 0x1b, 0xe0, 0x66, 0xda,
        0x9f, 0xab,
    ];
    pub(super) fn qualify(
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
    ) -> Option<Self> {
        let attack = Self(());
        (attack.cells().all(|cell| {
            room.movement_cells()
                .index()
                .lookup(room.movement_cells().scope(), cell)
                .is_ok()
        }) && Self::FIRE_ITEMS
            .into_iter()
            .all(|key| native.item_policy(key, "definition-r1").is_some()))
        .then_some(attack)
    }

    pub fn cells(self) -> impl Iterator<Item = LogicalCell> {
        (source::FIELD_X[0]..=source::FIELD_X[1])
            .step_by(2)
            .flat_map(|x| {
                (source::FIELD_Y[0]..=source::FIELD_Y[1])
                    .step_by(2)
                    .map(move |y| LogicalCell {
                        x,
                        y,
                        z: source::FLOOR,
                    })
            })
    }
}

impl QualifiedActivityRoomTemplate {
    pub fn herald_fire_field_attack(&self) -> Option<HeraldFireFieldAttack> {
        self.has_herald_callbacks()
            .then_some(HeraldFireFieldAttack(()))
    }
}

/// Crystal 201189f8 movements_herald_red_floors.lua.
#[derive(Clone, Copy, Debug)]
pub struct HeraldRedFloors(());

impl HeraldRedFloors {
    pub const PLATES: [(u16, u16); 3] = source::PLATES;
    pub const UNSTEPPED: u16 = source::UNSTEPPED;
    pub const STEPPED: u16 = source::STEPPED;
    pub const BODY: [u8; 32] = [
        0xe0, 0x96, 0xce, 0x49, 0xef, 0xf3, 0x10, 0xb5, 0xdc, 0x37, 0x7f, 0x22, 0xf1, 0x98, 0xc6,
        0x58, 0x39, 0x1b, 0xcc, 0xbc, 0xa5, 0x74, 0xc3, 0xc3, 0x0f, 0xd7, 0x1f, 0x59, 0xf4, 0x8f,
        0xfb, 0xfd,
    ];

    pub fn contains_plate(position: LogicalCell) -> bool {
        position.z == source::FLOOR
            && Self::PLATES
                .into_iter()
                .any(|(x, y)| (i32::from(x), i32::from(y)) == (position.x, position.y))
    }

    pub(super) fn qualify(room: &QualifiedNativeEntryRoom) -> Option<Self> {
        Self::PLATES
            .into_iter()
            .all(|(x, y)| {
                let cells = room.movement_cells();
                let plate = LogicalCell {
                    x: i32::from(x),
                    y: i32::from(y),
                    z: source::FLOOR,
                };
                cells
                    .spell_tiles()
                    .lookup(cells.scope(), plate)
                    .is_ok_and(|tile| tile.ground_source_id() == Some(u32::from(Self::UNSTEPPED)))
            })
            .then_some(Self(()))
    }
}

impl QualifiedActivityRoomTemplate {
    pub fn herald_red_floors(&self) -> Option<HeraldRedFloors> {
        self.has_herald_callbacks().then_some(HeraldRedFloors(()))
    }
}

pub(super) mod source {
    oteryn_gameplay_domain::content_profile!(
        include_str!("../../../../../../../content/encounters/bosses/herald.json"),
        interval_us: u64,
        delay_us: u64,
        effect: u16,
        item: Key,
        unstepped: u16,
        stepped: u16,
        herald_creature: Key,
        herald_portal: u16,
        plates: [(u16, u16); 3],
        fire_items: [Key; 3],
        field_x: [i32; 2],
        field_y: [i32; 2],
        floor: i32,
        source_exit: [i32; 3],
        forced_entry: [i32; 3],
    );
    pub const INTERVAL_US: u64 = PROFILE.interval_us;
    pub const DELAY_US: u64 = PROFILE.delay_us;
    pub const EFFECT: u16 = PROFILE.effect;
    pub const ITEM: &str = PROFILE.item;
    pub const UNSTEPPED: u16 = PROFILE.unstepped;
    pub const STEPPED: u16 = PROFILE.stepped;
    pub const HERALD_CREATURE: &str = PROFILE.herald_creature;
    pub const HERALD_PORTAL: u16 = PROFILE.herald_portal;
    pub const PLATES: [(u16, u16); 3] = PROFILE.plates;
    pub const FIRE_ITEMS: [&str; 3] = PROFILE.fire_items;
    pub const FIELD_X: [i32; 2] = PROFILE.field_x;
    pub const FIELD_Y: [i32; 2] = PROFILE.field_y;
    pub const FLOOR: i32 = PROFILE.floor;
    pub const SOURCE_EXIT: [i32; 3] = PROFILE.source_exit;
    pub const FORCED_ENTRY: [i32; 3] = PROFILE.forced_entry;
}
#[test]
fn herald_layout_loads() {
    assert_eq!(source::FIRE_ITEMS.first(), Some(&source::ITEM));
    assert_eq!(source::SOURCE_EXIT[2], source::FLOOR);
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeraldAreaContent {
    pub z: i8,
    pub x: [u16; 2],
    pub y: [u16; 2],
    pub fires: Vec<u16>,
    pub center_x: i32,
    pub center_y: i32,
    pub radius: u32,
    pub speech: &'static str,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static HERALD_AREA: std::sync::LazyLock<HeraldAreaContent> = std::sync::LazyLock::new(|| {
    let content: HeraldAreaContent = serde_json::from_str(include_str!(
        "../../../../../../../content/encounters/herald-floor-reset.json"
    ))
    .expect("invalid encounters/herald-floor-reset content");
    assert!(content.z > 0 && content.x[0] <= content.x[1] && content.y[0] <= content.y[1]);
    content
});
#[test]
fn embedded_herald_area_loads() {
    std::sync::LazyLock::force(&HERALD_AREA);
}
