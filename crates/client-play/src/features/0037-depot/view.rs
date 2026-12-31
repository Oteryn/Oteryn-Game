use crate::play::{PlayLink, mailbox::lock};
use oteryn_client_ui::depot::{DepotPanel, Intent};
impl PlayLink {
    pub fn depot_panel(&self) -> DepotPanel {
        lock(&self.mailbox).depot.clone()
    }
    pub fn open_depot(&self) {
        let mut mailbox = lock(&self.mailbox);
        mailbox.open_panel_read(crate::play::activity_scope::PanelRead::Depot, &self.commands, |mailbox, commands| {
            super::input::enqueue(mailbox, commands, Intent::Browse { box_number: 1, page: 0 });
        });
    }
}

/// Shared frontend actions are bound to the exact displayed inventory and depot page.
#[cfg(bevy_shell)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DepotUiAction {
    Close,
    Request(Intent),
    OpenTown,
    OpenInbox,
}
#[cfg(bevy_shell)]
impl PlayLink {
    pub fn depot_action_bound(
        &self,
        expected: &DepotPanel,
        action: DepotUiAction,
        town: Option<u16>,
    ) {
        let mut mailbox = lock(&self.mailbox);
        if !mailbox.depot.open || &mailbox.depot != expected {
            return;
        }
        match action {
            DepotUiAction::Close => {
                mailbox.depot.open = false;
                // A deposit that waits for its slot ends with the window.
                mailbox.depot.held = None;
            }
            DepotUiAction::OpenInbox => super::input::enqueue_inbox(&mut mailbox, &self.commands),
            DepotUiAction::OpenTown => {
                super::input::enqueue(&mut mailbox, &self.commands, Intent::BrowseTown(town))
            }
            DepotUiAction::Request(intent) => {
                super::input::enqueue(&mut mailbox, &self.commands, intent)
            }
        }
    }
}

#[cfg(bevy_shell)]
#[derive(serde::Deserialize)]
pub struct DepotTown {
    pub town_id: u16,
    pub name: String,
}

#[cfg(bevy_shell)]
pub fn depot_towns() -> &'static [DepotTown] {
    #[derive(serde::Deserialize)]
    struct TownCatalogue {
        towns: Vec<DepotTown>,
    }

    const SHIPPED_DEPOT_TOWNS: &[u16] = &include!(concat!(env!("OUT_DIR"), "/depot_town_ids.rs"));
    static TOWNS: std::sync::OnceLock<Vec<DepotTown>> = std::sync::OnceLock::new();
    TOWNS.get_or_init(|| {
        let source = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tools/content-schema/area-authoring/samples/crystal-world-towns-00ce02a5.json"
        ));
        let Ok(TownCatalogue { mut towns }) = serde_json::from_str(source) else {
            return Vec::new();
        };
        towns.retain(|town| SHIPPED_DEPOT_TOWNS.binary_search(&town.town_id).is_ok());
        towns.sort_by(|left, right| left.name.cmp(&right.name));
        towns
    })
}
