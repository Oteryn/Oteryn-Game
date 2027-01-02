//! Example data for a window that the HUD preview opens: `OTERYN_PREVIEW_WINDOW=calendar|wheel`.
use super::super::game_ui::reward_calendar::sample;
use super::super::knight_slices::knight_slices;
use crate::play::Outbox;
use oteryn_client_runtime::wheel_presentation as wire;
use oteryn_client_ui::{
    gem_atelier::VesselBoard,
    wheel_allocation::{SLOT_CAPACITIES, WheelPanel, atelier, wheel},
};

pub(super) fn open(window: &str, outbox: &Outbox) {
    match window {
        "calendar" => outbox.bevy_reward_wall(sample::panel(std::time::Instant::now())),
        "wheel" => outbox.bevy_wheel_state(wheel_panel()),
        _ => {}
    }
}

/// A knight with the inner slices full and a page and a half of gems.
pub(super) fn wheel_panel() -> WheelPanel {
    let capacities = SLOT_CAPACITIES;
    let points = capacities.map(|capacity| if capacity == 50 { 50 } else { 0 });
    let request = wire::Request {
        nonce: 1,
        wheel_revision: 2,
        atelier_revision: 3,
        points,
        vessels: [None; 4],
    };
    let revelation = |domain: u8| wire::Revelation {
        domain,
        name: [
            "Gift of Life",
            "Executioner's Throw",
            "Combat Mastery",
            "Avatar of Steel",
        ][usize::from(domain)]
        .into(),
        stages: [250, 500, 1000]
            .map(|minimum_points| wire::Stage {
                minimum_points,
                effects: vec![],
            })
            .to_vec(),
    };
    let gem = |id: u8| atelier::GemView {
        id: [id; 16],
        quality: id % 3,
        domain: id % 4,
        locked: id % 5 == 1,
        vessel: id == 3,
        modifiers: vec![u16::from(id % 9), u16::from(id % 7 + 9)],
    };
    let mut panel = WheelPanel {
        open: true,
        selected: true,
        synchronized: true,
        atelier_v2: true,
        points,
        confirmed_wheel: Some(wheel::WheelAllocationReply {
            refused: false,
            revision: 2,
            points,
            vessels: Some([None; 4]),
        }),
        confirmed_atelier: Some(atelier::AtelierReply {
            refused: false,
            revision: 3,
            gems: (0..18).map(gem).collect(),
            grades: vec![],
            quality_quotes: vec![],
            grade_quotes: vec![],
        }),
        confirmed_resources: Some(atelier::resources::ResourceBalances {
            bank_gold: 1_250_000,
            carried_gold: 12_345,
            lesser_gems: 3,
            regular_gems: 2,
            greater_gems: 1,
            basic_fragments: 120,
            supreme_fragments: 8,
        }),
        vessel_board: Some(VesselBoard {
            slots: [0, 0, 1, 2]
                .into_iter()
                .enumerate()
                .map(|(slot, quality)| atelier::v2::VesselSlotView {
                    quality,
                    open: slot < 2,
                    gem: (slot == 0).then_some([3; 16]),
                })
                .collect(),
            node_bonus: 1,
            ..Default::default()
        }),
        ..Default::default()
    };
    panel.diagram.selected = true;
    panel.diagram.last = Some(request.clone());
    panel.diagram.reply = Some(wire::Reply {
        request,
        catalogue: "preview".into(),
        vocation: "knight".into(),
        available: 600,
        unlock_points: 600,
        removal_permitted: true,
        eligible: true,
        draft_valid: true,
        reason: String::new(),
        nodes: knight_slices(),
        revelations: (0..4).map(revelation).collect(),
        current: vec![],
        draft: vec![],
    });
    panel
}
