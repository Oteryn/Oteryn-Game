//! Catalogue/controller state; W17 owns final mailbox and native-window mounting.
use oteryn_client_runtime::{
    house::{self, Page},
    raw_feature::{CommandStatus, FeatureCommand, GatedCommandResult},
};
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Panel {
    pub selected: bool,
    pub guild_acl_selected: bool,
    pub guild_acl_snapshot_selected: bool,
    pub auction_order_selected: bool,
    /// The ordering of the currently displayed page and its continuation cursor.
    pub auction_order: bool,
    pub open: bool,
    pub pending: Option<FeatureCommand>,
    pub pending_acl: bool,
    pub pending_acl_read: bool,
    pub acl_snapshot: Option<house::HouseAclSnapshot>,
    /// The read that supplied the current ACL snapshot, including its exact list and house.
    pub acl_snapshot_request: Option<FeatureCommand>,
    pub pending_index: usize,
    /// An accepted mutation to reconcile through the existing catalogue.
    pub committed_intent: Option<FeatureCommand>,
    pub bid_refresh: Option<(String, FeatureCommand)>,
    pub bid_refresh_next: Option<(String, String)>,
    /// The house whose row the reload after the last bid replaced.
    pub bid_refreshed: Option<String>,
    pub world: [u8; 16],
    pub town: String,
    pub page: Page,
    /// First keyset cursor of the displayed rows, or None for the first page.
    pub page_after: Option<String>,
    pub pending_after: Option<String>,
    pub collecting: bool,
    pub index: usize,
    pub feedback: String,
}
impl Panel {
    /// The house a one-based catalogue row names on the loaded page.
    pub fn house_at(&self, row: &str) -> Option<&str> {
        let index = row.trim().parse::<usize>().ok()?.checked_sub(1)?;
        Some(self.page.rows.get(index)?.house.as_str())
    }
    pub fn apply(&mut self, command: &FeatureCommand, reply: &GatedCommandResult) {
        if self.pending.as_ref() != Some(command) {
            return;
        }
        self.pending = None;
        let bid_refresh = self
            .bid_refresh
            .take()
            .filter(|(_, pending)| pending == command);
        if bid_refresh.is_none() {
            self.bid_refreshed = None;
        }
        let after = self.pending_after.take();
        let acl_write = std::mem::take(&mut self.pending_acl);
        let acl_read = std::mem::take(&mut self.pending_acl_read);
        if !matches!(
            reply.status,
            CommandStatus::Accepted | CommandStatus::DuplicateReplay
        ) || (acl_read
            && reply.status == CommandStatus::DuplicateReplay
            && reply.payload.is_empty())
        {
            self.collecting = false;
            // The bid itself was accepted; its background reload must not deny it.
            if bid_refresh.is_none() {
                self.feedback = tr!("The server refused the request").into();
            }
            return;
        }
        let mut success_feedback = tr!("House updated");
        let result = if acl_read {
            house::decode_house_acl_reply(&reply.payload, self.guild_acl_snapshot_selected)
                .map_err(|_| match house::result_with_refusal(&reply.payload) {
                    Ok((_, _, Some(reason))) => crate::localization::tr(reason.reference_message()),
                    Ok((disposition, _, None)) if disposition != 1 => {
                        tr!("The server refused the action")
                    }
                    _ => "Invalid house ACL reply",
                })
                .and_then(|snapshot| {
                    let Some(snapshot) = snapshot else {
                        return Err(match house::result_with_refusal(&reply.payload) {
                            Ok((_, _, Some(reason))) => {
                                crate::localization::tr(reason.reference_message())
                            }
                            _ => tr!("The server refused the request"),
                        });
                    };
                    if let Some(row) = self.page.rows.get_mut(self.pending_index) {
                        row.acl_revision = snapshot.revision;
                    }
                    self.acl_snapshot = Some(snapshot);
                    self.acl_snapshot_request = Some(command.clone());
                    Ok(())
                })
        } else if matches!(
            command.kind,
            house::COMMAND_TYPE_HOUSE_QUERY | house::COMMAND_TYPE_HOUSE_AUCTION_LIST
        ) {
            let auction_order = command.kind == house::COMMAND_TYPE_HOUSE_AUCTION_LIST;
            let decoded = if auction_order {
                house::auction_page(&reply.payload)
            } else {
                house::page(&reply.payload)
            };
            decoded.and_then(|mut page| {
                if let Some((target, _)) = &bid_refresh {
                    if let Some(updated) = page.rows.into_iter().find(|row| row.house == *target) {
                        if let Some(row) =
                            self.page.rows.iter_mut().find(|row| row.house == *target)
                        {
                            *row = updated;
                            self.bid_refreshed = Some(target.clone());
                        }
                    } else if let Some(cursor) = page.cursor
                        && &cursor < target
                        && after.as_ref().is_none_or(|after| after < &cursor)
                    {
                        self.bid_refresh_next = Some((target.clone(), cursor));
                    }
                    return Ok(());
                }
                if self.collecting
                    && let Some(cursor) = after.as_ref()
                {
                    let invalid_next = if auction_order {
                        page.cursor.as_ref() == Some(cursor)
                    } else {
                        page.rows
                            .first()
                            .is_some_and(|first| first.house <= *cursor)
                    };
                    if self.auction_order != auction_order
                        || self.page.cursor.as_ref() != Some(cursor)
                        || invalid_next
                    {
                        return Err("Invalid house catalogue continuation");
                    }
                    if self.page.rows.len().saturating_add(page.rows.len()) > 16_384 {
                        return Err("House catalogue exceeds the browse limit");
                    }
                    if auction_order {
                        // Auctions may close mid-browse and move behind the cursor.
                        page.rows
                            .retain(|row| !self.page.rows.iter().any(|old| old.house == row.house));
                    }
                    self.page.rows.append(&mut page.rows);
                    self.page.cursor = page.cursor;
                } else {
                    self.auction_order = auction_order;
                    self.page_after = after;
                    self.page = page;
                    self.index = 0;
                }
                self.collecting &= self.page.cursor.is_some();
                Ok(())
            })
        } else {
            house::result_with_refusal(&reply.payload).and_then(|(d, revision, reason)| {
                if let Some(reason) = reason {
                    return Err(crate::localization::tr(reason.reference_message()));
                }
                if d == 11 {
                    success_feedback = "No changes were made to your guildhall bid";
                } else if d != 1 {
                    return Err(match d {
                        3 => tr!("The server refused the action: catalogue changed; refresh before retrying"),
                        4 => "The bid was refused: only the guild leader can bid",
                        5 => "The bid was refused: your guild is inactive",
                        6 => "The bid was refused: your guild already owns a guildhall",
                        7 => "The bid was refused: your guild is already bidding on a guildhall",
                        8 => tr!("The server refused the action: insufficient funds"),
                        9 => tr!("The server refused the action: balance limit reached"),
                        10 => "The bid was refused: guild leadership changed; refresh before retrying",
                        _ => tr!("The server refused the action"),
                    });
                }
                if d == 1 && command.kind == 56 && !acl_write {
                    self.committed_intent = Some(command.clone());
                }
                if let Some(row) = self.page.rows.get_mut(self.pending_index)
                    && acl_write
                    && revision != 0
                {
                    // The loaded list stays current when nobody else changed it in between.
                    if let Some(snapshot) = &mut self.acl_snapshot
                        && snapshot.revision == row.acl_revision
                    {
                        snapshot.revision = revision;
                    }
                    row.acl_revision = revision;
                }
                Ok(())
            })
        };
        if result.is_err() {
            self.collecting = false;
        }
        if bid_refresh.is_some() {
            return;
        }
        self.feedback = result.map_or_else(str::to_owned, |()| {
            if acl_read {
                "Access list loaded; edit members and confirm the matching action".into()
            } else {
                success_feedback.into()
            }
        });
    }
    pub fn admitted(&mut self, world: [u8; 16], capabilities: &[u32]) {
        self.ended();
        self.world = world;
        self.selected = capabilities.contains(&49);
        self.guild_acl_selected =
            self.selected && capabilities.contains(&house::CAPABILITY_HOUSE_GUILD_ACL_V1);
        self.guild_acl_snapshot_selected = self.guild_acl_selected
            && capabilities.contains(&house::CAPABILITY_HOUSE_GUILD_ACL_SNAPSHOT_V1);
        self.auction_order_selected =
            self.selected && capabilities.contains(&house::CAPABILITY_HOUSE_AUCTION_ORDER_V1);
    }
    pub fn clear_acl_snapshot(&mut self) {
        self.acl_snapshot = None;
        self.acl_snapshot_request = None;
    }

    pub fn ended(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
#[path = "state/catalogue_tests.rs"]
mod catalogue_tests;
