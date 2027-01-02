use oteryn_client_runtime::cui3::store::{
    StoreCataloguePage, StoreClaimReceipt, StoreHistoryPage, StoreInboxPage, StorePurchaseResult,
};
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum StorePage {
    #[default]
    Catalogue,
    History,
    CoinHistory,
    Inbox,
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StorePanel {
    pub product_navigation: u64,
    pub home_supported: bool,
    pub home_banners: Option<oteryn_client_runtime::cui3::store::browse::Banners>,
    pub home_banners_pending: bool,
    pub name_input_supported: bool,
    pub name_input: Option<(String, NameInputStatus)>,
    pub cosmetic_tokens: Option<u64>,
    pub token_supported: bool,
    pub token_balance_refresh: bool,
    /// Coins were spent or bought elsewhere: read the shown page and its balance again.
    pub balance_refresh: bool,
    pub gift: super::GiftPanel,
    pub browser: super::Browser,
    pub coin_history: super::CoinHistory,
    pub gift_open: bool,
    pub gift_fields: [String; 2],
    pub gift_reviewed: Option<GiftDraft>,
    pub search: String,
    pub sort: StoreSort,
    pub selected: bool,
    pub paid_awaiting_delivery_supported: bool,
    pub refusal_reason_supported: bool,
    pub hireling_modal_selected: bool,
    pub hireling_modal_input_selected: bool,
    pub hireling_modal_id: Option<u32>,
    /// Server proof for the current selector, invalidated when Select is queued.
    pub hireling_modal_unsubmitted: bool,
    pub open: bool,
    pub classic_open: bool,
    pub pending: bool,
    pub pending_action: u32,
    /// The player did not ask for the pending request.
    pub background: bool,
    pub page: StorePage,
    pub category: String,
    pub selected_offer: usize,
    pub catalogue_category: String,
    pub hireling_name: String,
    pub hireling_sex: u8,
    pub hireling_id: Option<[u8; 16]>,
    /// Frozen confirmed wire request; uncertain outcomes retry these exact bytes.
    pub confirmed_purchase: Option<Vec<u8>>,
    /// The confirmed purchase was created here and never reached the network.
    pub purchase_unsent: bool,
    pub purchase_request_id: [u8; 16],
    pub purchase_confirmed: bool,
    pub fulfilment_unit_id: String,
    pub catalogue: Option<StoreCataloguePage>,
    pub history: Option<StoreHistoryPage>,
    pub purchase: Option<StorePurchaseResult>,
    pub claim: Option<StoreClaimReceipt>,
    pub inbox: StoreInboxPage,
    pub inbox_page_cursor: Option<[u8; 16]>,
    pub inbox_query_pending: Option<Option<[u8; 16]>>,
    pub feedback: Option<String>,
    /// The message a pending background read must keep on screen.
    pub retained_feedback: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum StoreSort {
    #[default]
    Catalogue,
    Title,
    Price,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GiftDraft {
    pub recipient: String,
    pub amount: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameInputStatus {
    Checking,
    Valid,
    Invalid,
    TooLong,
    Unavailable,
}
