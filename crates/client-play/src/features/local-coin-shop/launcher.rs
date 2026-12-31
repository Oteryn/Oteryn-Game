//! Session-bound launcher for the Store's Get coins entry; no bearer is retained here.
#![cfg_attr(not(any(test, feature = "test-support")), allow(dead_code))]
use crate::NativeLoginConfig;
use oteryn_foundation::CancellationToken;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

pub(crate) type BrowserGate = Arc<dyn Fn(&CancellationToken) -> bool + Send + Sync>;

pub(crate) struct Launcher {
    config: NativeLoginConfig,
    character_id: String,
    after: Arc<dyn Fn(&CancellationToken) + Send + Sync>,
    browser_gate: Option<BrowserGate>,
    ended: AtomicBool,
    cancellation: Mutex<CheckoutCancellation>,
}
#[derive(Default)]
struct CheckoutCancellation {
    active: Option<Arc<CancellationToken>>,
    // URL helpers can remain alive after the checkout worker finishes.
    browsers: Arc<crate::native_entry::BrowserEpoch>,
}
impl std::fmt::Debug for Launcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct(tr!("CoinShopLauncher"))
            .field(
                "active",
                &self
                    .cancellation
                    .lock()
                    .is_ok_and(|scope| scope.active.is_some()),
            )
            .finish_non_exhaustive()
    }
}
impl Launcher {
    pub fn new(
        config: NativeLoginConfig,
        character_id: String,
        after: Arc<dyn Fn(&CancellationToken) + Send + Sync>,
        browser_gate: Option<BrowserGate>,
    ) -> Arc<Self> {
        Arc::new(Self {
            config,
            character_id,
            after,
            browser_gate,
            ended: AtomicBool::new(false),
            cancellation: Mutex::default(),
        })
    }
    pub(crate) fn can_start(&self) -> bool {
        !self.ended.load(Ordering::Acquire)
            && self
                .cancellation
                .lock()
                .is_ok_and(|scope| scope.active.is_none())
    }
    /// Opens a Platform web page (coin history, coin transfer) in the system browser.
    pub(crate) fn open_web(&self, link: crate::web_links::WebLink) -> bool {
        let browser = {
            let Ok(scope) = self.cancellation.lock() else {
                return false;
            };
            if self.ended.load(Ordering::Acquire) {
                return false;
            }
            scope.browsers.opener(&self.config)
        };
        crate::web_links::open_with(
            &self.config.platform_url,
            &*browser,
            link,
            oteryn_client_ui::localization::current(),
        )
    }
    pub fn end(&self) {
        self.ended.store(true, Ordering::Release);
        self.cancel_active();
    }
    pub(crate) fn cancel_active(&self) {
        if let Ok(mut scope) = self.cancellation.lock() {
            if let Some(cancel) = scope.active.take() {
                cancel.cancel();
            }
            std::mem::take(&mut scope.browsers).close();
        }
    }
    pub fn start(self: &Arc<Self>) -> bool {
        let cancel = Arc::new(CancellationToken::new());
        let browsers = {
            let Ok(mut scope) = self.cancellation.lock() else {
                return false;
            };
            if self.ended.load(Ordering::Acquire) || scope.active.is_some() {
                return false;
            }
            scope.active = Some(cancel.clone());
            scope.browsers.clone()
        };
        let launcher = self.clone();
        let worker_cancel = cancel.clone();
        if std::thread::Builder::new()
            .name("coin-shop".into())
            .stack_size(64 << 20)
            .spawn(move || {
                let _active = Active(launcher.clone(), worker_cancel.clone());
                let cancel = (*worker_cancel).clone();
                let mut config = launcher.config.clone();
                let browser = browsers.opener(&config);
                config.open_browser = if let Some(gate) = launcher.browser_gate.clone() {
                    let browser_cancel = cancel.clone();
                    Arc::new(move |url| gate(&browser_cancel) && browser(url))
                } else {
                    browser
                };
                let result = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime.block_on(crate::native_entry::open_coin_shop(
                        &config,
                        &launcher.character_id,
                        cancel.clone(),
                    )),
                    Err(_) => Err(crate::GameplayEntryError::Rejected(
                        oteryn_platform_client::native_login::PublicClass::TemporarilyUnavailable,
                    )),
                };
                if let Err(error) = result
                    && !cancel.is_cancelled()
                {
                    let view = super::View {
                        unavailable: true,
                        feedback: lfmt!(
                            "Coin shop sign-in was not completed. {}",
                            crate::native_login::error_text(error)
                        ),
                        ..super::View::default()
                    };
                    let _ = (launcher.config.coin_shop)(&view, cancel.clone());
                }
                if !cancel.is_cancelled() {
                    (launcher.after)(&cancel);
                }
            })
            .is_err()
        {
            self.finish_active(&cancel);
            return false;
        }
        true
    }

    fn finish_active(&self, cancel: &Arc<CancellationToken>) {
        if let Ok(mut scope) = self.cancellation.lock()
            && scope
                .active
                .as_ref()
                .is_some_and(|token| Arc::ptr_eq(token, cancel))
        {
            scope.active = None;
        }
    }
}
struct Active(Arc<Launcher>, Arc<CancellationToken>);
impl Drop for Active {
    fn drop(&mut self) {
        self.0.finish_active(&self.1);
    }
}
