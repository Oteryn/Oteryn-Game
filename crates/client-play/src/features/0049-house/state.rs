#[path = "state/ownership.rs"]
pub mod ownership;
#[derive(Clone, Debug, Default)]
pub struct Panel {
    /// Distinguishes successive activity resets even when their empty panels are identical.
    pub activity_revision: u64,
    pub model: oteryn_client_ui::house::Panel,
    pub fields: [String; 8],
    /// The house whose loaded access list fills the member and guild editors.
    pub list_house: Option<String>,
    pub ownership: ownership::Ownership,
}

impl Panel {
    pub(in crate::play) fn apply(
        &mut self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
        result: &oteryn_client_runtime::raw_feature::GatedCommandResult,
    ) {
        if command.kind == oteryn_client_runtime::house::house_sale::COMMAND {
            self.ownership.apply(command, result);
            return;
        }
        let acl_read = self.model.pending_acl_read && self.model.pending.as_ref() == Some(command);
        let chosen = self.row_house(&self.fields[2]);
        self.model.apply(command, result);
        if !acl_read {
            // Row numbers belong to one page: another house at the typed row is no choice.
            if self.row_house(&self.fields[2]) != chosen {
                self.unselect();
            }
            return;
        }
        // The map can select a different entrance while the list is loading.
        self.model.index = self.model.pending_index;
        self.fields[2] = (self.model.index + 1).to_string();
        if let Some(snapshot) = &self.model.acl_snapshot {
            self.fields[4] = snapshot
                .members
                .iter()
                .enumerate()
                // A deleted character has no name, and the server takes no list with it.
                .filter(|(index, _)| {
                    snapshot
                        .member_names
                        .get(*index)
                        .is_none_or(|name| !name.is_empty())
                })
                .map(|(index, id)| {
                    if let Some(name) = snapshot.member_names.get(index) {
                        return name.clone();
                    }
                    let mut text = String::with_capacity(36);
                    for (index, byte) in id.iter().enumerate() {
                        if [4, 6, 8, 10].contains(&index) {
                            text.push('-');
                        }
                        use std::fmt::Write;
                        let _ = write!(text, "{byte:02x}");
                    }
                    text
                })
                .collect::<Vec<_>>()
                .join("\r\n");
            if let Some(selectors) = &snapshot.guild_selectors {
                self.fields[7] = selectors.join("\r\n");
            }
            self.fields[6].clear();
            self.list_house = self.row_house(&self.fields[2]);
        } else if self.model.guild_acl_snapshot_selected {
            self.drop_list();
        } else {
            self.fields[6].clear();
        }
    }
    /// The house at the typed row, or none while the row names no loaded house.
    fn row_house(&self, row: &str) -> Option<String> {
        self.model.house_at(row).map(str::to_owned)
    }
    /// Whether the editors hold the access list of a house other than the one at this row.
    pub fn list_misplaced(&self, row: &str) -> bool {
        self.list_house.as_deref().is_some_and(|loaded| {
            self.model
                .house_at(row)
                .is_some_and(|chosen| chosen != loaded)
        })
    }
    /// Drops the chosen row together with everything entered or loaded for it.
    pub(in crate::play) fn unselect(&mut self) {
        self.fields[2].clear();
        self.drop_list();
    }
    /// Drops the access list and its confirmation; empty editors must not be saved unseen.
    pub(in crate::play) fn drop_list(&mut self) {
        for field in [4, 6, 7] {
            self.fields[field].clear();
        }
        self.list_house = None;
        self.model.clear_acl_snapshot();
    }
    pub(in crate::play) fn invalidate(&mut self) {
        self.activity_revision = self.activity_revision.wrapping_add(1);
        self.ownership
            .model
            .admitted(if self.model.selected { &[49] } else { &[] });
        self.ownership.navigation = None;
        self.ownership.fields = Default::default();
        self.model.pending = None;
        self.model.bid_refresh = None;
        self.model.bid_refresh_next = None;
        self.model.pending_acl_read = false;
        self.model.pending_acl = false;
        self.drop_list();
        self.model.collecting = false;
        self.model.pending_after = None;
        self.model.page_after = None;
        self.model.page = Default::default();
        self.model.index = 0;
        self.model.pending_index = 0;
        self.model.feedback = "Activity changed; reload houses and access lists".into();
        self.fields[2].clear();
    }
    pub(in crate::play) fn initialize(&mut self, selected: bool) {
        let world = std::mem::take(&mut self.fields[0]);
        let context = self.ownership.context.clone();
        *self = Self {
            activity_revision: self.activity_revision.wrapping_add(1),
            ..Self::default()
        };
        self.model.selected = selected;
        self.ownership.context = context;
        self.ownership
            .model
            .admitted(if selected { &[49] } else { &[] });
        self.fields[0] = world;
    }
}

#[cfg(any(test, feature = "test-support"))]
#[path = "tests/e2e_n01.rs"]
mod e2e_n01;
