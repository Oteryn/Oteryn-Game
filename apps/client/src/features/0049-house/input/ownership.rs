use super::exchange::{Reservation, enqueue};
use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    activity_scope::PanelRead,
    mailbox::{Mailbox, lock},
};
use oteryn_client_ui::house::{parse_ownership_date, sale::Confirmation};
use tokio::sync::mpsc::UnboundedSender;
/// The House sale actions that carry terms.
const SCHEDULE_MOVE_OUT: u8 = 1;
const OFFER_TRANSFER: u8 = 3;
pub(in crate::play) fn page(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    direction: i8,
) {
    let mut prepared = mailbox.properties.house.ownership.clone();
    match prepared.page(direction) {
        Ok(command) => {
            enqueue(
                mailbox,
                commands,
                command,
                Reservation::Ownership(Box::new(prepared)),
                false,
            );
        }
        Err(error) => mailbox.properties.house.ownership.model.feedback = error.into(),
    }
}
pub(in crate::play) fn edit_fields(
    mailbox: &mut Mailbox,
    fields: [String; 3],
) -> Result<(), &'static str> {
    let state = &mut mailbox.properties.house.ownership;
    if state.model.pending() {
        return Err("Waiting for the server");
    }
    if fields[0].len() > 29
        || fields[1].len() > 40
        || fields[2].len() > 15
        || fields.iter().any(|f| f.contains('\0'))
    {
        return Err("Check the house transfer fields");
    }
    state.model.cancel_review();
    state.fields = fields;
    Ok(())
}
pub(in crate::play) fn review(
    mailbox: &mut Mailbox,
    action: u8,
    fields: [String; 3],
) -> Result<Confirmation, String> {
    // The editors are shared with access lists, doors and bids: read only this action's terms.
    let [recipient, date, price] = fields;
    let terms = match action {
        SCHEDULE_MOVE_OUT => [String::new(), date, String::new()],
        OFFER_TRANSFER => [recipient, date, price],
        _ => Default::default(),
    };
    edit_fields(mailbox, terms)?;
    let state = &mut mailbox.properties.house.ownership;
    let date = if matches!(action, SCHEDULE_MOVE_OUT | OFFER_TRANSFER) {
        parse_ownership_date(&state.fields[1])?
    } else {
        0
    };
    let price = if action == OFFER_TRANSFER {
        state.fields[2]
            .trim()
            .parse::<u64>()
            .map_err(|_| "Enter a gold price, including 0 for a gift")?
    } else {
        0
    };
    state
        .model
        .terms(state.fields[0].trim().to_owned(), date, price);
    state.model.prepare(action).map_err(str::to_owned)
}
pub(in crate::play) fn confirm(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    review: Confirmation,
    accepted: bool,
) {
    let mut prepared = mailbox.properties.house.ownership.clone();
    match prepared.model.confirm(review, accepted) {
        Ok(Some(command)) => {
            enqueue(
                mailbox,
                commands,
                command,
                Reservation::Ownership(Box::new(prepared)),
                true,
            );
        }
        Ok(None) => mailbox.properties.house.ownership = prepared,
        Err(error) => mailbox.properties.house.ownership.model.feedback = error.into(),
    }
}
pub(in crate::play) fn open(mailbox: &mut Mailbox, commands: &UnboundedSender<PlayCommand>) {
    if mailbox.properties.house.ownership.model.available() {
        mailbox.properties.house.ownership.open = true;
        mailbox.request_panel_read(PanelRead::HouseOwnership, commands, |mailbox, commands| {
            page(mailbox, commands, 0);
        });
    }
}

impl PlayLink {
    pub fn house_ownership_panel(&self) -> super::super::state::ownership::Ownership {
        lock(&self.mailbox).properties.house.ownership.clone()
    }
    pub fn house_ownership_open(&self) {
        open(&mut lock(&self.mailbox), &self.commands);
    }
    #[cfg(bevy_shell)]
    pub(crate) fn cancel_house_ownership_open_read(&self) {
        lock(&self.mailbox).cancel_panel_read(PanelRead::HouseOwnership);
    }

    pub fn house_ownership_page(&self, direction: i8) {
        page(&mut lock(&self.mailbox), &self.commands, direction);
    }
    #[cfg(bevy_shell)]
    pub(crate) fn house_ownership_page_bound(
        &self,
        revision: u64,
        displayed: &super::super::state::ownership::Ownership,
        direction: i8,
    ) -> bool {
        let mut mailbox = lock(&self.mailbox);
        let house = &mailbox.properties.house;
        let live = &house.ownership;
        let cursor = displayed.page_cursor(direction);
        if !mailbox.world_input_blocked()
            && !mailbox.scope_initialize
            && !mailbox.activity_reset_commands
            && house.activity_revision == revision
            && live.open
            && live.model.available()
            && !live.model.pending()
            && live.current_cursor() == displayed.current_cursor()
            && cursor.is_some()
            && live.page_cursor(direction) == cursor
        {
            page(&mut mailbox, &self.commands, direction);
            return mailbox.properties.house.ownership.model.pending();
        }
        false
    }

    pub fn house_ownership_select(&self, index: usize) -> Result<(), &'static str> {
        lock(&self.mailbox).properties.house.ownership.select(index)
    }
    pub fn house_ownership_review(
        &self,
        action: u8,
        fields: [String; 3],
    ) -> Result<Confirmation, String> {
        review(&mut lock(&self.mailbox), action, fields)
    }
    pub fn house_ownership_confirm(&self, review: Confirmation, accepted: bool) {
        confirm(&mut lock(&self.mailbox), &self.commands, review, accepted);
    }
}
