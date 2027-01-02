//! The words and pictures of the forge.
use super::*;

/// The Tibia pictures of the forge's resources, as OTClient's `game_forge.html` names them.
pub(super) const DUST: u16 = 37160;
pub(super) const SLIVER: u16 = 37109;
pub(super) const CORE: u16 = 37110;
pub(super) const GOLD: u16 = 3031;

/// An item in a place of the window.
#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub picture: Picture,
    pub name: String,
    pub tier: u8,
    /// The item whose value colours the frame; 0 for none.
    pub worth: u32,
}
impl Slot {
    pub fn of(item: &wire::Item, tier: u8) -> Self {
        Self {
            picture: picture_of(item),
            name: item.name.clone(),
            tier,
            worth: item.definition_ref,
        }
    }
    pub fn resource(appearance: u16) -> Self {
        Self {
            picture: Picture::Item {
                appearance,
                count: 1,
            },
            name: String::new(),
            tier: 0,
            worth: 0,
        }
    }
    pub fn unknown(tier: u8) -> Self {
        Self {
            picture: Picture::Unknown,
            name: String::new(),
            tier,
            worth: 0,
        }
    }
    /// The same item as a dark outline.
    pub fn shadow(self) -> Self {
        let picture = match self.picture {
            Picture::Item { appearance, .. } => Picture::Shadow {
                object: true,
                look: appearance.into(),
            },
            other => other,
        };
        Self { picture, ..self }
    }
}
pub(super) fn picture_of(item: &wire::Item) -> Picture {
    match u16::try_from(item.appearance) {
        Ok(appearance) if appearance != 0 => Picture::Item {
            appearance,
            count: 1,
        },
        _ => Picture::Unknown,
    }
}

/// 12345678 as "12,345,678".
pub(super) fn grouped(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

pub(super) fn action(operation: Operation) -> &'static str {
    match operation {
        Operation::Fusion => tr!("Fusion"),
        Operation::ConvergenceFusion => tr!("Convergence Fusion"),
        Operation::Transfer => tr!("Transfer"),
        Operation::ConvergenceTransfer => tr!("Convergence Transfer"),
        Operation::DustToSlivers | Operation::SliversToCores | Operation::DustLimit => {
            tr!("Conversion")
        }
        Operation::QueryHistory => tr!("History"),
    }
}

/// OTClient's sentence for the bonus of an attempt.
pub fn bonus(bonus: u8, cost: Option<wire::Cost>) -> String {
    let used = |amount: Option<String>, what: &str| {
        amount.map_or_else(
            || lfmt!("used {what}", what = what),
            |amount| lfmt!("used {amount} {what}", amount = amount, what = what),
        )
    };
    match bonus {
        1 => lfmt!(
            "Near! The {} was not consumed.",
            used(cost.map(|cost| cost.dust.to_string()), tr!("dust"))
        ),
        2 => lfmt!(
            "Fantastic! The {} were not consumed.",
            used(
                cost.map(|cost| cost.cores.to_string()),
                tr!("exalted cores")
            )
        ),
        3 => lfmt!(
            "Awesome! The {} was not consumed.",
            used(cost.map(|cost| grouped(cost.gold)), tr!("gold"))
        ),
        4 => tr!("What luck! Your item only lost one tier instead of being consumed.").into(),
        5 => tr!("What luck! The second item was not consumed and keeps its tier.").into(),
        6 => {
            tr!("What luck! The second item was not consumed and got the new tier as well.").into()
        }
        7 => tr!("What luck! Your item gained an additional tier.").into(),
        8 => tr!("The protection saved the tier of your item.").into(),
        _ => String::new(),
    }
}

/// What a row of the history says.
pub(super) fn details(receipt: &Receipt) -> String {
    let reason = receipt
        .reason
        .as_deref()
        .map(oteryn_client_ui::item_forge::reply::reason_text);
    if !receipt.applied {
        return reason
            .unwrap_or(tr!("The server refused the Forge action."))
            .into();
    }
    let spent = receipt.resources.as_ref();
    let mut text = match receipt.operation {
        Operation::DustToSlivers => spent.map_or_else(
            || tr!("Dust converted to slivers.").into(),
            |r| lfmt!("Dust converted to {} slivers.", r.slivers_created),
        ),
        Operation::SliversToCores => spent.map_or_else(
            || tr!("Slivers converted to an exalted core.").into(),
            |r| {
                lfmt!(
                    "{} slivers converted to {} exalted core.",
                    r.slivers_spent,
                    r.cores_created
                )
            },
        ),
        Operation::DustLimit => spent.map_or_else(
            || tr!("Dust limit raised.").into(),
            |r| lfmt!("Dust limit raised to {}.", r.dust_limit),
        ),
        _ => {
            let tier = spent.and_then(|r| r.first_tier).map_or_else(
                || tr!("The item was forged.").into(),
                |tier| lfmt!("The item is now tier {tier}.", tier = tier),
            );
            let mut text = if receipt.succeeded {
                tier
            } else {
                tr!("The attempt failed.").into()
            };
            if let Some(r) = spent {
                text.push_str(&lfmt!(" {} gold", grouped(r.gold_spent)));
                if r.cores_spent > 0 {
                    text.push_str(&lfmt!(" and {} exalted cores", r.cores_spent));
                }
                text.push_str(tr!(" spent."));
            }
            text
        }
    };
    if receipt.bonus > 0 {
        text.push(' ');
        text.push_str(&bonus(receipt.bonus, None));
    }
    text
}

/// The tiers of an item that give something.
pub(super) fn effects(effects: &wire::Effects) -> String {
    let given: Vec<_> = effects
        .tiers
        .iter()
        .filter(|tier| tier.contains(|sign: char| !sign.is_ascii_digit()))
        .map(|tier| lfmt!("Tier {tier}", tier = tier))
        .collect();
    if given.is_empty() {
        lfmt!("{}: no tier of this item has an effect.", effects.item.name)
    } else {
        format!("{}\n{}", effects.item.name, given.join("\n"))
    }
}

/// The word the player needs: what the server said last, or what stands in the way.
pub fn status(panel: &Panel) -> String {
    if !panel.selected {
        return tr!("This server has not enabled the Exaltation Forge.").into();
    }
    if let Some(feedback) = &panel.feedback {
        return feedback.clone();
    }
    match &panel.resource_dialog.content {
        Some(Content::Message(text)) => return text.clone(),
        Some(Content::Exaltation { receipt, .. } | Content::Result(Reply::Result(receipt)))
            if !receipt.applied =>
        {
            return details(receipt);
        }
        _ => {}
    }
    if let Some(feedback) = &panel.preview.feedback {
        return feedback.clone();
    }
    if panel.pending {
        return tr!("Waiting for the server…").into();
    }
    if panel.retry.is_some() {
        return tr!("The result of your last attempt is not known yet.").into();
    }
    if !panel.preview.selected {
        return tr!("This server does not list the items for the forge.").into();
    }
    String::new()
}
