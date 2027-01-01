use super::{FullIntent, TaskBoardPanel, task_board::full::DeliveryTask};

/// The level that each Weekly difficulty asks for.
pub const WEEKLY_LEVELS: [u32; 4] = [8, 30, 150, 400];

/// Availability is derived from the admitted character level and current Weekly board.
pub fn weekly_start_click(
    panel: &TaskBoardPanel,
    level: Option<u32>,
    difficulty: u8,
) -> Option<FullIntent> {
    // Global Weekly Tasks difficulty chooser.
    let minimum = *WEEKLY_LEVELS.get(usize::from(difficulty))?;
    let board = panel.weekly.as_ref()?;
    (panel.open
        && panel.selected
        && !panel.pending
        && !board.weekly.started
        && level.is_some_and(|level| level >= minimum))
    .then_some(FullIntent::StartWeekly(difficulty))
}

/// The quantity and assignment shown to the player when a delivery was selected.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WeeklyDeliveryConfirmation {
    period: u64,
    slot: u8,
    item: u32,
    quantity: u32,
}

impl WeeklyDeliveryConfirmation {
    pub fn open(panel: &TaskBoardPanel, slot: u8) -> Option<Self> {
        let board = panel.weekly.as_ref()?;
        let task: &DeliveryTask = board.weekly.deliveries.get(usize::from(slot))?;
        (panel.open
            && panel.selected
            && !panel.pending
            && board.weekly.started
            && !task.delivered
            && task.required > 0
            && task.current >= task.required)
            .then_some(Self {
                period: board.period,
                slot,
                item: task.item,
                quantity: task.required,
            })
    }

    #[must_use]
    pub const fn item(self) -> u32 {
        self.item
    }

    /// `name` is the item catalogue's; an item it does not hold yet is shown by its id.
    #[must_use]
    pub fn prompt(self, name: Option<&str>) -> String {
        let quantity = self.quantity;
        name.map_or_else(
            || {
                lfmt!(
                    "Do you really want to deliver {}x item {}?",
                    quantity,
                    self.item
                )
            },
            |name| lfmt!("Do you really want to deliver {}x {}?", quantity, name),
        )
    }

    pub fn confirm(self, panel: &TaskBoardPanel) -> Option<FullIntent> {
        (Self::open(panel, self.slot) == Some(self)).then_some(FullIntent::Deliver(self.slot))
    }
}
