//! The gold of the character: the footer shows it, and it stops a reroll that it cannot pay.
use super::*;
use crate::bevy_shell::{game_ui::shared::grouped, ui::sheet};
use oteryn_client_ui::{prey::prey::Slot, tr};

/// What the window was drawn with: the gold, and the slots whose next list it cannot pay.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Purse {
    gold: Option<u64>,
    poor: [bool; 3],
}

impl Purse {
    pub(super) fn new(gold: Option<u64>, price: impl Fn(u8) -> Option<RerollPrice>) -> Self {
        let poor = [1, 2, 3].map(|slot| price(slot).is_some_and(|price| price.exceeds(gold)));
        Self { gold, poor }
    }
    pub(super) fn poor(&self, slot: u8) -> bool {
        usize::from(slot)
            .checked_sub(1)
            .and_then(|index| self.poor.get(index))
            .is_some_and(|poor| *poor)
    }
    /// The field beside the wildcards; there is none before the gold is known.
    pub(super) fn show(&self, commands: &mut Commands, skin: &Skins, footer: Entity) {
        let Some(gold) = self.gold else {
            return;
        };
        let field = commands
            .spawn((
                source::frame(skin.inset.clone(), [1.; 4]),
                parts::HoverText(tr!("Your gold in the bank and carried").into()),
                sheet::named("prey.gold"),
                ChildOf(footer),
            ))
            .id();
        label(commands, skin, field, &grouped(gold));
        let coin = LocalPicture::whole("images/icon-goldcoin.png", 9, 9);
        parts::exact(commands, skin, field, coin);
    }
}

/// Asks for the gold when the window opens and whenever its slots change.
pub(super) fn count(
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    mut asked: Local<Option<(u64, Vec<Slot>)>>,
) {
    let slots = owner.play.as_ref().and_then(|play| {
        let panel = play.link.prey_panel();
        let reply = displayed(&panel).confirmed.filter(|_| panel.open)?;
        Some((play, (owner.generation(), reply.slots)))
    });
    let Some((play, wanted)) = slots else {
        *asked = None;
        return;
    };
    let market = play.link.market_panel();
    if asked.as_ref() != Some(&wanted) && !market.funds_pending {
        play.link.market_refresh_funds();
        *asked = Some(wanted);
    }
    let gold = market
        .funds
        .map(|(carried, bank)| carried.saturating_add(bank));
    if gold.is_some() && state.gold != gold {
        state.gold = gold;
    }
}
