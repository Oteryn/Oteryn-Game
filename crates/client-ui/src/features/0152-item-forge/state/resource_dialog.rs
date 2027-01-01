//! The decoded server result the player has not closed; no paid request is retried here.
use super::{ItemForgePanel, reply};
use oteryn_client_runtime::{cui3::item_forge::Operation, forge_preview as wire};
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Content {
    Effects(wire::Effects),
    Exaltation {
        receipt: reply::Receipt,
        target: Option<wire::Effects>,
        donor: Option<wire::Effects>,
    },
    Result(reply::Reply),
    Message(String),
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResourceDialog {
    pub serial: u64,
    pub content: Option<Content>,
    pub native_open: bool,
}
impl ResourceDialog {
    pub fn reset(&mut self) {
        self.serial = self.serial.saturating_add(1);
        self.content = None;
        self.native_open = false;
    }
    pub fn result(&mut self, reply: reply::Reply) {
        self.reset();
        self.content = Some(Content::Result(reply));
    }
    pub fn message(&mut self, message: &str) {
        self.reset();
        self.content = Some(Content::Message(message.into()));
    }
    pub fn dismiss(&mut self, serial: u64) {
        if self.serial == serial {
            self.reset();
        }
    }
}
pub fn operation_name(operation: Operation) -> &'static str {
    match operation {
        Operation::DustToSlivers => "Convert dust to slivers",
        Operation::SliversToCores => "Convert slivers to a core",
        Operation::DustLimit => "Raise the dust limit",
        Operation::QueryHistory => "Forge history",
        Operation::Fusion => "Fuse item pair",
        Operation::ConvergenceFusion => "Convergence fusion",
        Operation::Transfer => "Transfer item tier",
        Operation::ConvergenceTransfer => "Convergence transfer",
    }
}
fn receipt_text(receipt: &reply::Receipt) -> String {
    if !wire::resource_operation(receipt.operation) {
        return reply::render(receipt);
    }
    let mut text = format!(
        "{}: {}",
        operation_name(receipt.operation),
        if receipt.applied && receipt.succeeded {
            "Completed"
        } else if receipt.applied {
            "Attempt applied"
        } else {
            "Not applied"
        }
    );
    if let Some(reason) = &receipt.reason {
        text.push('\n');
        text.push_str(reply::reason_text(reason));
    }
    if let Some(r) = &receipt.resources {
        text.push_str(&format!(
            "\nDust after operation: {} / {}",
            r.dust, r.dust_limit
        ));
        if r.slivers_created > 0 {
            text.push_str(&format!("\nCreated: {} slivers", r.slivers_created));
        }
        if r.slivers_spent > 0 {
            text.push_str(&format!("\nSpent: {} slivers", r.slivers_spent));
        }
        if r.cores_created > 0 {
            text.push_str(&format!("\nCreated: {} cores", r.cores_created));
        }
        if r.gold_spent > 0 {
            text.push_str(&format!("\nSpent: {} gold", r.gold_spent));
        }
    }
    text
}
pub fn dialog_text(content: &Content, row: usize) -> String {
    match content {
        Content::Effects(e) => super::exaltation::effects_text(e),
        Content::Exaltation {
            receipt,
            target,
            donor,
        } => super::exaltation::result_text(receipt, target.as_ref(), donor.as_ref()),
        Content::Message(message) => message.clone(),
        Content::Result(reply::Reply::CurrentDust { dust, limit }) => {
            format!("Current dust: {dust} / {limit}")
        }
        Content::Result(reply::Reply::Result(receipt)) => receipt_text(receipt),
        Content::Result(reply::Reply::History(rows)) => rows.get(row).map_or_else(
            || "No Forge operations recorded".into(),
            |(ordinal, receipt, date)| {
                let title = reply::history_title(*ordinal, date.as_deref());
                format!("{title}\n{}", receipt_text(receipt))
            },
        ),
    }
}
impl ItemForgePanel {
    /// Whether a forge attempt was carried out and its result not yet closed.
    pub fn forged(&self) -> bool {
        matches!(&self.resource_dialog.content, Some(Content::Exaltation { receipt, .. }) if receipt.applied)
    }
}
#[cfg(test)]
#[path = "resource_dialog_tests.rs"]
mod tests;
