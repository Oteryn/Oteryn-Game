use super::{app_with_link, open_stash, press};
use crate::{
    combat_input::{CombatCommand, CombatReport},
    play::{Stepper, play_channel, run_session},
};
use bevy::{
    camera::NormalizedRenderTarget,
    picking::{
        backend::HitData,
        events::{Pointer, PointerClick, PointerPress, PointerRelease},
        pointer::{Location, PointerButton, PointerId},
    },
    prelude::*,
};
use oteryn_client_runtime::{
    depot::Items,
    stash::{StashCommand, StashResponse, stash},
};
use oteryn_client_ui::stash::StashPanel;
use oteryn_session::{LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome};
use std::{
    collections::VecDeque,
    num::NonZeroU32,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use super::super::{Control, HostOwner, Kind};

mod capture_data {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../crates/client-ui/src/features/0062-stash/tests/e07_capture.rs"
    ));
}
use capture_data::{Error, capture, response, value};

struct Action {
    expected: stash::StashAction,
    reply: StashResponse,
    inventory: Option<Items>,
}

impl Action {
    fn new(
        expected: stash::StashAction,
        payload: &[u8],
        inventory: Option<Items>,
    ) -> Result<Self, Error> {
        let reply = response(payload)?;
        let expected_outcome = if expected == stash::StashAction::Browse {
            stash::StashOutcome::Opened
        } else {
            stash::StashOutcome::Committed
        };
        if reply.reply.outcome != expected_outcome {
            return Err(format!(
                "E07 replay expected {expected_outcome:?}, got {:?}",
                reply.reply.outcome
            )
            .into());
        }
        Ok(Self {
            expected,
            reply,
            inventory,
        })
    }
}

/// Substitute only the transport at the production session driver's boundary.
struct Replay {
    inventory: Items,
    actions: VecDeque<Action>,
    delivered: Arc<AtomicUsize>,
}

impl Stepper for Replay {
    fn stash_selected(&self) -> bool {
        true
    }

    fn depot_items(&self) -> Items {
        self.inventory.clone()
    }

    async fn stash(&mut self, command: &StashCommand) -> Result<StashResponse, SessionError> {
        let Some(action) = self.actions.pop_front() else {
            panic!("E07 sent an extra Stash command: {:?}", command.intent);
        };
        let (intent, filter) = stash::decode_stash_query(&command.payload)
            .map_err(|_| SessionError::SessionUnusable)?;
        assert_eq!(intent.page, 0);
        assert_eq!(intent.action, action.expected);
        assert_eq!(filter, Some(stash::StashFilter::default()));
        if let Some(inventory) = action.inventory {
            self.inventory = inventory;
        }
        self.delivered.fetch_add(1, Ordering::Release);
        Ok(action.reply)
    }

    async fn serve(&mut self, slice: Duration) -> Result<(), SessionError> {
        tokio::time::sleep(slice).await;
        Ok(())
    }

    fn drain(&mut self) -> Vec<SessionEvent> {
        Vec::new()
    }

    async fn step(&mut self, _: StepDirection) -> Result<StepOutcome, SessionError> {
        Err(SessionError::SessionUnusable)
    }

    async fn combat(&mut self, _: CombatCommand) -> Result<CombatReport, SessionError> {
        Err(SessionError::SessionUnusable)
    }

    async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
        Err(SessionError::SessionUnusable)
    }
}

pub(super) fn click(app: &mut App, kind: Kind) -> Result<(), Error> {
    let entity = app
        .world_mut()
        .query::<(Entity, &Control)>()
        .iter(app.world())
        .find_map(|(entity, control)| (control.kind == kind).then_some(entity))
        .ok_or("E07 rendered control missing")?;
    let pointer = Pointer::new(
        PointerId::Mouse,
        Location {
            target: NormalizedRenderTarget::None {
                width: 1000,
                height: 600,
            },
            position: Vec2::ZERO,
        },
    );
    let hit = HitData::new(Entity::PLACEHOLDER, 0., None, None);
    let button = PointerButton::Primary;
    let world = app.world_mut();
    world.trigger(PointerPress {
        entity,
        pointer: pointer.clone(),
        button,
        hit: hit.clone(),
        count: 1,
    });
    world.flush();
    world.trigger(PointerClick {
        entity,
        pointer: pointer.clone(),
        button,
        hit: hit.clone(),
        count: 1,
        duration: Duration::ZERO,
    });
    world.trigger(PointerRelease {
        entity,
        pointer,
        button,
        hit,
    });
    app.update();
    Ok(())
}

fn panel(app: &App) -> Result<StashPanel, Error> {
    Ok(app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("E07 native host lost its active play session")?
        .link
        .stash_panel())
}

async fn ready(app: &App) -> Result<(), Error> {
    tokio::time::timeout(Duration::from_secs(5), async {
        while !panel(app)?.selected {
            tokio::task::yield_now().await;
        }
        Ok::<(), Error>(())
    })
    .await
    .map_err(|_| "E07 session driver did not publish Stash capability")?
}

async fn rendered(
    app: &mut App,
    delivered: &AtomicUsize,
    name: &str,
    step: usize,
    row: Option<&str>,
    definition: NonZeroU32,
    carried: u32,
) -> Result<(), Error> {
    let prefix = format!("Stow item {definition} × ");
    let expected = format!("{prefix}{carried}");
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            app.update();
            let panel = panel(app)?;
            let mut query = app.world_mut().query::<&Text>();
            let labels: Vec<&str> = query
                .iter(app.world())
                .map(|text| text.0.as_str())
                .collect();
            let carried_labels: Vec<_> = labels
                .iter()
                .copied()
                .filter(|label| label.starts_with(&prefix))
                .collect();
            let inventory_matches = if carried == 0 {
                carried_labels.is_empty()
            } else {
                carried_labels == [expected.as_str()]
            };
            if delivered.load(Ordering::Acquire) == step
                && panel.open
                && !panel.pending
                && panel.page == 0
                && !panel.has_more
                && panel.rows.len() == usize::from(row.is_some())
                && row.is_none_or(|label| labels.iter().filter(|text| **text == label).count() == 1)
                && inventory_matches
            {
                return Ok::<(), Error>(());
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .map_err(|_| {
        let panel = panel(app).ok();
        let observed = delivered.load(Ordering::Acquire);
        let mut query = app.world_mut().query::<&Text>();
        let labels: Vec<_> = query.iter(app.world()).map(|text| &text.0).collect();
        format!(
            "E07 {name} projection mismatch: expected deliveries={step} row={row:?} carried={expected:?}, observed deliveries={observed} panel={panel:?} labels={labels:?}"
        )
    })?
}

async fn run() -> Result<(), Error> {
    use stash::{StashAction, StashOutcome};
    let data = capture()?;
    let key = value(&data.expected, "key")?;
    let revision = value(&data.expected, "revision")?;
    let definition: NonZeroU32 = value(&data.expected, "definition_ref")?.parse()?;
    let handle = value(&data.expected, "handle")?.parse()?;
    let stowed = response(&data.stow)?;
    let withdrawn = response(&data.withdraw)?;
    assert_eq!(stowed.reply.outcome, StashOutcome::Committed);
    assert_eq!(stowed.reply.stowed_quantity, 2);
    assert_eq!(withdrawn.reply.outcome, StashOutcome::Committed);
    assert_eq!(withdrawn.reply.stowed_quantity, 0);
    let stow_receipt = stowed.reply.transaction.ok_or("E07 stow receipt missing")?;
    let withdrawal_receipt = withdrawn
        .reply
        .transaction
        .ok_or("E07 withdrawal receipt missing")?;
    assert_ne!(stow_receipt, [0; 16]);
    assert_ne!(withdrawal_receipt, [0; 16]);
    assert_ne!(stow_receipt, withdrawal_receipt);
    let [stash_row] = stowed.reply.rows.as_slice() else {
        return Err("E07 stow must publish one row".into());
    };
    let [withdrawn_row] = withdrawn.reply.rows.as_slice() else {
        return Err("E07 withdrawal must publish one row".into());
    };
    assert_ne!(stash_row.handle, withdrawn_row.handle);

    let (link, commands, outbox) = play_channel();
    let mut app = app_with_link(link)?;
    let delivered = Arc::new(AtomicUsize::new(0));
    let task = tokio::spawn(run_session(
        Replay {
            inventory: data.items,
            delivered: Arc::clone(&delivered),
            actions: [
                Action::new(StashAction::Browse, &data.open, None)?,
                Action::new(StashAction::Stow(handle), &data.stow, Some(data.after_stow))?,
                Action::new(StashAction::Browse, &data.browse, None)?,
                Action::new(
                    StashAction::Withdraw {
                        row: stash_row.handle,
                        amount: 1,
                    },
                    &data.withdraw,
                    Some(data.after_withdraw),
                )?,
                Action::new(StashAction::Browse, &data.after, None)?,
            ]
            .into(),
        },
        commands,
        outbox,
    ));

    ready(&app).await?;
    let label_stowed = format!("{key} ({revision}) × 2");
    let label_withdrawn = format!("{key} ({revision}) × 1");
    open_stash(&mut app)?;
    rendered(&mut app, &delivered, "open", 1, None, definition, 2).await?;
    let carried = panel(&app)?.carried;
    let slot = carried
        .iter()
        .position(|item| item.handle == handle)
        .ok_or("E07 rendered carried stack missing its recorded handle")?;
    assert_eq!(
        carried
            .iter()
            .filter(|item| item.item_definition_ref == definition)
            .count(),
        1
    );
    click(&mut app, Kind::Stow(slot))?;
    rendered(
        &mut app,
        &delivered,
        "stow",
        2,
        Some(&label_stowed),
        definition,
        0,
    )
    .await?;
    assert!(
        panel(&app)?
            .carried
            .iter()
            .all(|item| item.item_definition_ref != definition)
    );
    click(&mut app, Kind::Refresh)?;
    rendered(
        &mut app,
        &delivered,
        "refresh after stow",
        3,
        Some(&label_stowed),
        definition,
        0,
    )
    .await?;
    click(&mut app, Kind::Row(0))?;
    press(&mut app, KeyCode::Enter);
    rendered(
        &mut app,
        &delivered,
        "withdraw",
        4,
        Some(&label_withdrawn),
        definition,
        1,
    )
    .await?;
    click(&mut app, Kind::Refresh)?;
    rendered(
        &mut app,
        &delivered,
        "refresh after withdrawal",
        5,
        Some(&label_withdrawn),
        definition,
        1,
    )
    .await?;
    assert_eq!(panel(&app)?.rows[0].handle, withdrawn_row.handle);
    drop(app);
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .map_err(|_| "E07 session driver did not stop after native host disposal")??;

    let (link, commands, outbox) = play_channel();
    let mut app = app_with_link(link)?;
    let delivered = Arc::new(AtomicUsize::new(0));
    let task = tokio::spawn(run_session(
        Replay {
            inventory: data.relog_items,
            delivered: Arc::clone(&delivered),
            actions: [Action::new(StashAction::Browse, &data.relog, None)?].into(),
        },
        commands,
        outbox,
    ));
    ready(&app).await?;
    open_stash(&mut app)?;
    rendered(
        &mut app,
        &delivered,
        "relog",
        1,
        Some(&label_withdrawn),
        definition,
        1,
    )
    .await?;
    drop(app);
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .map_err(|_| "E07 session driver did not stop after native host disposal")??;
    Ok(())
}

#[test]
#[ignore = "requires a fresh live E07 capture"]
fn e07_real_server_payloads_replay_into_stash_panel() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), String> {
            let runtime = oteryn_client_runtime::ClientRuntime::new().map_err(|e| e.to_string())?;
            runtime
                .block_on(run())
                .map_err(|error| error.to_string())?
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "E07 native replay panicked")?
        .map_err(Into::into)
}
