//! The real session worker above a peer whose logout fence closes at every command.
use super::*;
use oteryn_client_runtime as runtime;
use oteryn_session::GatedCommandResult;
use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::task::{Context, Waker};
use tokio::sync::mpsc::error::TryRecvError;

/// Where the request is when the server refuses the logout.
#[derive(Clone, Copy, Debug)]
pub(in crate::play) enum Window {
    Queued,
    EnqueuedWhilePending,
    /// The fence closed before the first write.
    NotWritten,
    /// An earlier write of the same command was answered; the fence stopped the next one.
    PartlyAnswered,
    /// The Market change was answered; the fence stopped the read that refreshes the list.
    ChangeAnswered,
}

pub(in crate::play) const WINDOWS: [Window; 4] = [
    Window::Queued,
    Window::EnqueuedWhilePending,
    Window::NotWritten,
    Window::PartlyAnswered,
];

#[derive(Default)]
struct Progress {
    next_id: AtomicU64,
    partly_answered: AtomicBool,
    answer_change: AtomicBool,
    logout_reached: AtomicBool,
    /// The command the fence stopped, for the requests that must keep their identity.
    stopped: Mutex<Option<PlayCommand>>,
}

struct Peer {
    link: Arc<PlayLink>,
    progress: Arc<Progress>,
}

type Reply<T> = Result<T, SessionError>;

impl Peer {
    fn fence<T>(&self) -> Reply<T> {
        self.link.request_logout();
        if self.progress.partly_answered.load(Ordering::SeqCst) {
            self.progress.next_id.fetch_add(1, Ordering::SeqCst);
        }
        Err(SessionError::LogoutInterrupted { sent: false })
    }
}

impl Stepper for Peer {
    fn next_command_id(&self) -> u64 {
        self.progress.next_id.load(Ordering::SeqCst)
    }
    fn drain(&mut self) -> Vec<SessionEvent> {
        Vec::new()
    }
    async fn serve(&mut self, _: Duration) -> Reply<()> {
        tokio::task::yield_now().await;
        Ok(())
    }
    /// The test applies the refusal itself, so the worker never takes a surviving command.
    async fn logout(&mut self) -> Reply<Option<LogoutResult>> {
        self.progress.logout_reached.store(true, Ordering::SeqCst);
        std::future::pending().await
    }
    async fn step(&mut self, _: StepDirection) -> Reply<StepOutcome> {
        self.fence()
    }
    async fn combat(&mut self, _: CombatCommand) -> Reply<CombatReport> {
        self.fence()
    }
    async fn target_walk(&mut self, _: ActorPosition) -> Reply<runtime::target_move::WalkResponse> {
        self.fence()
    }
    async fn animus(&mut self, _: &[u8]) -> Reply<GatedCommandResult> {
        self.fence()
    }
    async fn wheel(
        &mut self,
        _: &runtime::wheel_allocation::WheelCommand,
    ) -> Reply<runtime::wheel_allocation::WheelResponse> {
        self.fence()
    }
    async fn exiva(&mut self, _: &[u8]) -> Reply<GatedCommandResult> {
        self.fence()
    }
    async fn loyalty_skills(&mut self, _: &[u8]) -> Reply<GatedCommandResult> {
        self.fence()
    }
    async fn quest_log(&mut self, _: &[u8]) -> Reply<GatedCommandResult> {
        self.fence()
    }
    async fn task_board(
        &mut self,
        _: &runtime::task_board::TaskBoardCommand,
    ) -> Reply<runtime::task_board::TaskBoardResponse> {
        self.fence()
    }
    async fn boss_rewards(
        &mut self,
        _: &runtime::boss_rewards::BossRewardsCommand,
    ) -> Reply<runtime::boss_rewards::BossRewardsResponse> {
        self.fence()
    }
    async fn prey(
        &mut self,
        _: &runtime::prey::prey::Request,
    ) -> Reply<runtime::prey::PreyResponse> {
        self.fence()
    }
    async fn daily_reward(
        &mut self,
        _: &runtime::daily_reward::DailyRewardCommand,
    ) -> Reply<runtime::daily_reward::DailyRewardResponse> {
        self.fence()
    }
    async fn player_trade(
        &mut self,
        _: &runtime::player_trade::PlayerTradeCommand,
    ) -> Reply<runtime::player_trade::PlayerTradeResponse> {
        self.fence()
    }
    async fn vip(&mut self, _: &runtime::vip::VipCommand) -> Reply<runtime::vip::VipResponse> {
        self.fence()
    }
    async fn guild(
        &mut self,
        _: &runtime::guild::GuildCommand,
    ) -> Reply<runtime::guild::GuildReply> {
        self.fence()
    }
    async fn hireling(
        &mut self,
        _: &runtime::hireling::HirelingCommand,
    ) -> Reply<runtime::hireling::HirelingResponse> {
        self.fence()
    }
    async fn feature(
        &mut self,
        _: &runtime::raw_feature::FeatureCommand,
    ) -> Reply<GatedCommandResult> {
        self.fence()
    }
    async fn server_mechanic(
        &mut self,
        command: &runtime::server_mechanic::ServerMechanicCommand,
    ) -> Reply<runtime::server_mechanic::ServerMechanicResponse> {
        *self
            .progress
            .stopped
            .lock()
            .unwrap_or_else(PoisonError::into_inner) =
            Some(PlayCommand::ServerMechanic(command.clone()));
        self.fence()
    }
    async fn market(
        &mut self,
        command: &runtime::market::MarketCommand,
    ) -> Reply<runtime::market::MarketResponse> {
        if self.progress.answer_change.swap(false, Ordering::SeqCst) {
            self.progress.next_id.fetch_add(1, Ordering::SeqCst);
            return Ok(runtime::market::MarketResponse {
                status: CommandStatus::Accepted,
                reply: Some(runtime::market::market::MarketReply {
                    action: command.0.action,
                    code: 1,
                    offer: command.0.offer,
                    rows: Vec::new(),
                }),
            });
        }
        self.fence()
    }
    async fn chat_public(
        &mut self,
        _: &oteryn_session::ChatIntent,
    ) -> Reply<oteryn_session::ChatOutcome> {
        self.fence()
    }
    async fn player_typing(
        &mut self,
        _: &runtime::player_typing::PlayerTypingCommand,
    ) -> Reply<runtime::player_typing::PlayerTypingResponse> {
        self.fence()
    }
    async fn npc_talk(
        &mut self,
        _: &oteryn_session::npc_service::NpcTalkIntent,
    ) -> Reply<oteryn_session::NpcIntentDisposition> {
        self.fence()
    }
    async fn world_context(
        &mut self,
        _: &runtime::world_interaction::Command,
        _: bool,
    ) -> Reply<String> {
        self.fence()
    }
    async fn container_view(
        &mut self,
        _: runtime::container_tree::ContainerViewIntent,
    ) -> Reply<Option<runtime::container_tree::ContainerViewOutcome>> {
        self.fence()
    }
    async fn depot(
        &mut self,
        _: oteryn_session::DepotIntent,
        _: Option<u32>,
    ) -> Reply<Option<oteryn_session::DepotReply>> {
        self.fence()
    }
}

type Driver = Pin<Box<dyn Future<Output = ()>>>;

pub(in crate::play) struct Fixture {
    pub(in crate::play) link: Arc<PlayLink>,
    pub(in crate::play) outbox: Outbox,
    progress: Arc<Progress>,
    driver: RefCell<Driver>,
}

impl Fixture {
    /// The worker has finished its admission and waits in its liveness slice.
    pub(in crate::play) fn new() -> Self {
        let (link, commands, outbox) = play_channel();
        let link = Arc::new(link);
        let progress = Arc::new(Progress::default());
        let peer = Peer {
            link: Arc::clone(&link),
            progress: Arc::clone(&progress),
        };
        let driver: Driver = Box::pin(run_session(peer, commands, outbox.clone()));
        let fixture = Self {
            link,
            outbox,
            progress,
            driver: RefCell::new(driver),
        };
        let _ = fixture.poll();
        fixture
    }

    /// True when the worker has ended.
    fn poll(&self) -> bool {
        let mut context = Context::from_waker(Waker::noop());
        self.driver
            .borrow_mut()
            .as_mut()
            .poll(&mut context)
            .is_ready()
    }

    /// The next command the worker would take.
    pub(in crate::play) fn next(&self) -> Result<PlayCommand, TryRecvError> {
        let receiver = lock(&self.link.mailbox)
            .command_receiver
            .upgrade()
            .ok_or(TryRecvError::Disconnected)?;
        self.outbox.scope_command(&receiver)
    }

    /// The worker reaches the logout and its peer refuses it.
    fn refuse(&self) -> Result<(), String> {
        for _ in 0..8 {
            if self.poll() {
                return Err("the session ended".into());
            }
            if self.progress.logout_reached.load(Ordering::SeqCst) {
                self.outbox.logout_refused(Some(LogoutResult::InFight {
                    retry_after_ms: 3000,
                }));
                return Ok(());
            }
        }
        Err("the worker did not reach the logout".into())
    }

    /// Returns the server-mechanic command the fence stopped, if any.
    pub(in crate::play) fn refuse_around(
        &self,
        window: Window,
        issue: impl FnOnce(&Self),
    ) -> Result<Option<PlayCommand>, String> {
        match window {
            Window::Queued => {
                issue(self);
                self.link.request_logout();
            }
            Window::EnqueuedWhilePending => {
                self.link.request_logout();
                issue(self);
            }
            Window::NotWritten => issue(self),
            Window::PartlyAnswered => {
                self.progress.partly_answered.store(true, Ordering::SeqCst);
                issue(self);
            }
            Window::ChangeAnswered => {
                self.progress.answer_change.store(true, Ordering::SeqCst);
                issue(self);
            }
        }
        self.refuse()?;
        Ok(self
            .progress
            .stopped
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take())
    }
}

/// The worker's future needs a large stack and its timers a runtime.
pub(in crate::play) fn with_driver(test: fn() -> Result<(), String>) -> Result<(), String> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()
                .map_err(|error| error.to_string())?;
            let _entered = runtime.enter();
            test()
        })
        .map_err(|error| error.to_string())?
        .join()
        .map_err(|_| "the test panicked".to_owned())?
}
