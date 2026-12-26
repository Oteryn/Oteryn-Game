//! Native controls for Store.
#[path = "state/coin_history.rs"]
mod coin_history;
mod input;
mod protocol;
mod state;
mod view;
pub use coin_history::{CoinHistory, coin_history, coin_history_filter, coin_history_text};
pub use input::{categories, open_key, select_category};
pub use protocol::{
    apply_result, apply_result_with_modal_input, background, catalogue, choose_payment, claim,
    command, confirmation_quote, history, purchase, request,
};
pub use state::{GiftDraft, NameInputStatus, StorePage, StorePanel, StoreSort};
pub use view::{
    offer_preview, panel_text, purchase_notice, token_purchase_disabled_reason, visible_offers,
};

#[path = "state/browser.rs"]
mod browser;
pub use browser::{
    Browser, browse_products, browse_recent, browse_shortcut, open_blessings, open_name_change,
    reload_page, select_product,
};
pub use protocol::browse_request as browse;

#[path = "state/gift.rs"]
mod gift;
pub use gift::{GiftPanel, gift_control, gift_result};
#[cfg(test)]
#[path = "tests/e2e_e10.rs"]
mod e2e_e10;

#[path = "protocol/extensions.rs"]
mod extensions;
pub use extensions::{home, is_name_change, name_input};

#[path = "protocol/service_requests.rs"]
mod service_requests;
