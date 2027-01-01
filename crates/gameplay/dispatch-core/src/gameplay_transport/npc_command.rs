//! Core part of `gameplay_transport::npc_command`, moved unchanged from `oteryn-gameplay-dispatch`.

// Borrow the embedded text and split templates once. Values supplied by the
// rule are written verbatim, even if a player name contains braces.
pub mod dialogue {
    use std::fmt::{Display, Write};

    pub struct Template<const N: usize> {
        parts: [&'static str; N],
        capacity: usize,
        tail: &'static str,
    }

    impl<const N: usize> Template<N> {
        fn parse(mut text: &'static str, slots: [&str; N]) -> Option<Self> {
            let capacity = text.len() + 16;
            let mut parts = [""; N];
            for (part, slot) in parts.iter_mut().zip(slots) {
                let (before, after) = text.split_once(slot)?;
                if before.contains(['{', '}']) {
                    return None;
                }
                *part = before;
                text = after;
            }
            (!text.contains(['{', '}'])).then_some(Self {
                parts,
                capacity,
                tail: text,
            })
        }

        pub fn render(&self, values: [&dyn Display; N]) -> String {
            let mut line = String::with_capacity(self.capacity);
            self.append(&mut line, values);
            line
        }

        pub fn append(&self, line: &mut String, values: [&dyn Display; N]) {
            for (part, value) in self.parts.iter().zip(values) {
                line.push_str(part);
                let _ = write!(line, "{value}");
            }
            line.push_str(self.tail);
        }
    }

    // Highlighted NPC keywords are literal, including the braces.
    fn valid_line(mut line: &str, keywords: &[&str]) -> bool {
        if line.trim().is_empty() {
            return false;
        }
        for keyword in keywords {
            let Some((before, after)) = line.split_once(keyword) else {
                return false;
            };
            if before.contains(['{', '}']) {
                return false;
            }
            line = after;
        }
        !line.contains(['{', '}'])
    }

    // Each section has a closed set of required lines and ordered format slots.
    macro_rules! catalogue {
        ($name:ident, $path:literal, [$($line:ident $(=> $keyword:literal)?),* $(,)?], {
            $($key:ident: $count:literal => $slots:expr),* $(,)?
        }) => {
            pub mod $name {
                use std::sync::LazyLock;

                #[derive(serde::Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Source<'a> {
                    $($line: &'a str,)*
                    $($key: &'a str,)*
                }

                pub struct Lines {
                    $(pub $line: &'static str,)*
                    $(pub $key: super::Template<$count>,)*
                }

                fn parse(json: &'static str) -> Option<Lines> {
                    if !json.trim_start().starts_with('{') {
                        return None;
                    }
                    let source: Source<'static> = serde_json::from_str(json).ok()?;
                    $(if !super::valid_line(source.$line, &[$($keyword)?]) {
                        return None;
                    })*
                    Some(Lines {
                        $($line: source.$line,)*
                        $($key: super::Template::parse(source.$key, $slots)?,)*
                    })
                }

                #[allow(clippy::expect_used, reason = "invalid embedded dialogue is a build defect")]
                pub static TEXT: LazyLock<Lines> = LazyLock::new(|| {
                    parse(include_str!($path)).expect(concat!("invalid dialogue in ", $path))
                });

                #[cfg(test)]
                #[test]
                fn embedded_lines_load() {
                    LazyLock::force(&TEXT);
                }
            }
        };
    }

    catalogue!(grizzly, "../../../../../content/npcs/grizzly-dialogue.json", [
        decline, started, cancelled, joined, choose_first, campaign_claimed, campaign, member,
        campaign_ready, welcome, join_offer, member_rank, huntsman, ranger, big_game_hunter,
        trophy_hunter, elite_hunter, unranked, no_tasks, promoted, promotion_denied, special,
        not_started, join_required, unavailable, no_report, promotion_required, help, premium,
        level, rank, limit, repeats, accepted, incomplete, boss_points, active, refused,
        reward_waiting,
    ], {
        cancel_menu: 1 => ["{}"],
        points: 2 => ["{}", "{rank}"],
        progress: 3 => ["{}", "{}", "{}"],
        cancel_warning: 1 => ["{}"],
        cancel_confirm: 1 => ["{}"],
        kills: 3 => ["{}", "{}", "{}"],
        hunt: 2 => ["{}", "{}"],
        defeated: 1 => ["{}"],
        bosses: 2 => ["{points}", "{bosses}"],
        completed: 1 => ["{}"],
        full: 1 => ["{}"],
        available: 1 => ["{tasks}"],
        assigned: 1 => ["{}"],
    });

    catalogue!(services, "../../../../../content/npcs/services-dialogue.json", [
        vocation_choice_level, vocation_choice_retry, endgame_soul_task, endgame_cleanse,
        endgame_regular, endgame_all_taints, endgame_expedition, endgame_mission,
        endgame_sacrifice, endgame_detour, endgame_confirm, endgame_decline,
        endgame_reward_locked, endgame_cleansed, endgame_cooldown, endgame_no_taints,
        endgame_ineligible, endgame_bakragore, endgame_offerings, endgame_mission_level,
        endgame_ask_time, endgame_quest_started, endgame_mission_started,
        endgame_mission_accepted, paid_travel_platform, paid_travel_harlow, paid_travel_sails,
        paid_travel_honeymoon, paid_travel_sinbeard, paid_travel_unavailable,
        paid_travel_premium, paid_travel_cheese, paid_travel_stench, paid_travel_blood,
        paid_travel_wait, paid_travel_arrival, paid_travel_expired, paid_travel_transfer,
        paid_travel_funds, paid_travel_decline_transfer, paid_travel_leave_world,
        paid_travel_storm, paid_travel_transfer_check, paid_travel_vengoth, npc_command_rashid,
        npc_command_torch, npc_command_locations, npc_command_reward, npc_command_deposit_gold,
    ], {
        vocation_choice_success: 1 => ["{}"],
        paid_travel_charter: 1 => ["{}"],
        paid_travel_return_fare: 1 => ["{fare}"],
        paid_travel_sail_pass: 1 => ["{}"],
        paid_travel_passage: 2 => ["{}", "{fare}"],
    });

    catalogue!(quests, "../../../../../content/npcs/quests-dialogue.json", [
        quest_dialogue_items, quest_dialogue_drift_room, quest_dialogue_drift_weight,
        quest_dialogue_tome_cooldown, quest_dialogue_gnomally_space,
        quest_dialogue_gnomally_capacity, quest_dialogue_rift_warrior, premium_purchase_expired,
        premium_purchase_stop, premium_purchase_inquisition_required,
        premium_purchase_ineligible, premium_purchase_full_set, premium_purchase_partial_set,
        premium_purchase_held, premium_purchase_premium, premium_purchase_price_changed,
        premium_purchase_funds, premium_purchase_prepared, premium_purchase_promoted,
        premium_purchase_inquisition, premium_purchase_pilgrimage, premium_purchase_blessed,
        rathleton_refused, rathleton_unavailable, rathleton_menu, rathleton_unranked,
        rathleton_no_promotion, rathleton_decline, rathleton_rank, rathleton_earn,
        rathleton_insufficient, vintage_filling, vintage_treading, vintage_sugar, vintage_water,
        vintage_pests, vintage_ready, vintage_closed, vintage_joined, vintage_claimed,
        vintage_accepted, vintage_join_denied, vintage_claim_denied, vintage_refused,
        benevola_wolves, benevola_captured, benevola_decline, benevola_mission,
        benevola_completed, benevola_thanks, benevola_empty, viola_no_mission, viola_decline,
        viola_retired, viola_return_offer, viola_mission, viola_accepted, viola_reminder,
        viola_reward, viola_completed, viola_full, marriage_marry, marriage_celebration,
        marriage_remove, marriage_divorce, marriage_expired, marriage_name, marriage_begin,
        marriage_help, hero_of_bounac_wait, hero_of_bounac_trust, hero_of_bounac_occupied,
        hero_of_bounac_defend, hero_of_bounac_escort, hero_of_bounac_falcon,
        hero_of_bounac_skirmishes, hero_of_bounac_battle,
    ], {
        premium_purchase_continue_offer: 2 => ["{}", "{price}"],
        premium_purchase_protection: 1 => ["{price}"],
        rathleton_result: 2 => ["{topic}", "{choice}"],
        rathleton_rights: 1 => ["{rights}"],
        rathleton_topics: 1 => ["{topics}"],
        rathleton_status: 2 => ["{title}", "{spent}"],
        rathleton_journal_offer: 1 => ["{status}"],
        rathleton_promotion_offer: 1 => ["{}"],
        rathleton_vote: 2 => ["{}", "{}"],
        rathleton_promoted: 1 => ["{}"],
        rathleton_choices: 1 => ["{}"],
        rathleton_amount: 2 => ["{choice}", "{}"],
        rathleton_confirm: 2 => ["{amount}", "{choice}"],
        vintage_success: 1 => ["{}"],
        vintage_progress: 3 => ["{}", "{}", "{instruction}"],
    });

    catalogue!(banking, "../../../../../content/npcs/banking-dialogue.json", [
        coin_exchange_cancel, coin_exchange_buy_platinum, coin_exchange_sell_platinum,
        coin_exchange_buy_crystal, coin_exchange_sell_crystal, coin_exchange_destination,
        bank_balance_fortune_top, bank_balance_fortune_large, bank_balance_million,
        bank_balance_tidy, bank_robbery_thais, bank_robbery_carlin, bank_robbery_venore,
        bank_robbery_ab_dendriel, bank_robbery_unavailable, bank_robbery_recognition,
        bank_robbery_reopened, bank_robbery_paid, guild_bank_amount, guild_bank_complete,
        guild_bank_funds, guild_bank_declined, bank_dialogue_deposit, bank_dialogue_withdraw,
    ], {
        coin_exchange_gold_to_platinum: 2 => ["{}", "{amount}"],
        coin_exchange_platinum_to_gold: 2 => ["{amount}", "{}"],
        coin_exchange_platinum_to_crystal: 2 => ["{}", "{amount}"],
        coin_exchange_crystal_to_platinum: 2 => ["{amount}", "{}"],
        bank_balance_balance: 2 => ["{prefix}", "{balance}"],
        bank_balance_reserved: 1 => ["{reserved}"],
        guild_bank_guild: 1 => ["{amount}"],
        guild_bank_confirm: 2 => ["{amount}", "{name}"],
        guild_bank_receipt: 1 => ["{line}"],
    });

    catalogue!(travel_and_hirelings, "../../../../../content/npcs/travel-and-hirelings-dialogue.json", [
        purchase_delivered, purchase_funds, purchase_room, purchase_capacity, purchase_backpack,
        purchase_package, purchase_slot, newhaven_travel_targuna_level, newhaven_travel_level,
        newhaven_travel_cancelled, newhaven_travel_ferry => "{Targuna}",
        newhaven_travel_one_way, newhaven_travel_targuna_departure, newhaven_travel_departure,
        newhaven_travel_refused, healing_attended, healing_path, healing_path_healthy,
        healing_wounds, healing_burning, healing_poisoned, healing_electrified, healing_hurt,
        healing_healthy, hireling_services_services, hireling_services_stash,
        hireling_services_wish, hireling_services_outfit, hireling_services_farewell,
    ], {
        newhaven_travel_passage: 1 => ["{}"],
        hireling_services_offer: 2 => ["{}", "{}"],
        hireling_services_packages: 1 => ["{}"],
    });

    catalogue!(events, "../../../../../content/npcs/events-dialogue.json", [
        cake_brutus_help, cake_brutus_machines, cake_brutus_cupcakes, cake_brutus_furniture,
        cake_brutus_item, cake_brutus_meal, cake_brutus_refused, carried_demand_return_offer,
        carried_demand_care_offer, decline, carried_demand_help, carried_demand_reward,
        carried_demand_infant, carried_demand_return_denied, carried_demand_care_denied,
        world_contributions_inactive, world_contributions_empty, world_contributions_complete,
        hive_shared_scent, hive_shared_unavailable, hive_shared_outfit, hive_shared_accepted,
        hive_shared_completed, hive_shared_incomplete, scent_treated, scent_points,
        scent_closed, scent_offer, monk_invitation, monk_reported, monk_start, monk_finish,
    ], {
        world_contributions_delivered: 4 => ["{accepted}", "{}", "{funding}", "{}"],
        world_contributions_substances: 2 => ["{accepted}", "{after}"],
        world_contributions_progress: 2 => ["{substances}", "{}"],
        world_contributions_golems: 1 => ["{golems}"],
        world_contributions_missing: 1 => ["{}"],
        world_contributions_full: 1 => ["{}"],
        monk_progress: 2 => ["{completed}", "{next}"],
    });

    catalogue!(
        encounters,
        "../../../../../content/encounters/feedback.json",
        [
            timed_spectre,
            timed_phantasm,
            timed_curse,
            timed_dream_catcher,
            timed_dread,
            timed_dreamcurse,
            grave_danger_fire,
            grave_danger_water,
            grave_danger_sphere_heals,
            grave_danger_splinter,
            grave_danger_soul_whole,
            grave_danger_galthen,
            grave_danger_scream,
            grave_danger_chestplate,
            torment_start,
            torment_unbearable,
            torment_tearing,
            torment_killing,
            torment_lethal,
            death_followups_fight,
            death_followups_escape,
            death_followups_avenge,
            death_followups_horse,
            grizzly_boss_unavailable,
            grizzly_boss_refused,
            grizzly_boss_timer,
            grizzly_boss_failed,
            skinning_failed,
            skinning_one,
            skinning_two,
        ],
        {}
    );
}

oteryn_gameplay_domain::content_profile!(include_str!("../../../../../content/npcs/conversation-actors.json"),
    a_sweaty_cyclops: Key,
    ambassador_manop: Key,
    captain_tiberius: Key,
    captain_waverider: Key,
    cledwyn: Key,
    enpa_deia_pema: Key,
    gnome_trooper: Key,
    jorge: Key,
    lucius: Key,
    orockle: Key,
    rapanaio_boat: Key,
    rapanaio_isle_of_evil: Key,
    rascalio: Key,
    viola: Key,
    default_backpack: Key,
    viola_item: Key,
);

pub const A_SWEATY_CYCLOPS: &str = PROFILE.a_sweaty_cyclops;

pub const AMBASSADOR_MANOP: &str = PROFILE.ambassador_manop;

pub const CAPTAIN_TIBERIUS: &str = PROFILE.captain_tiberius;

pub const CAPTAIN_WAVERIDER: &str = PROFILE.captain_waverider;

pub const CLEDWYN: &str = PROFILE.cledwyn;

pub const ENPA_DEIA_PEMA: &str = PROFILE.enpa_deia_pema;

pub const GNOME_TROOPER: &str = PROFILE.gnome_trooper;

pub const JORGE: &str = PROFILE.jorge;

pub const LUCIUS: &str = PROFILE.lucius;

pub const OROCKLE: &str = PROFILE.orockle;

pub const RAPANAIO_BOAT: &str = PROFILE.rapanaio_boat;

pub const RAPANAIO_ISLE_OF_EVIL: &str = PROFILE.rapanaio_isle_of_evil;

pub const RASCALIO: &str = PROFILE.rascalio;

pub const VIOLA: &str = PROFILE.viola;

pub const DEFAULT_BACKPACK: &str = PROFILE.default_backpack;

pub const VIOLA_ITEM: &str = PROFILE.viola_item;

pub mod bank_dialogue;
pub mod bank_robbery;
pub mod benevola;
pub mod carried_demand;
pub mod catalogue;
pub mod classic_quests;
pub mod coin_exchange;
pub mod dialogue_snapshot;
pub mod endgame;
#[cfg(any(test, feature = "test-support"))]
pub mod first_vocation_vitals_fixture;
pub mod grizzly;
pub mod grizzly_shop;
pub mod guild_bank;
pub mod hireling_services;
pub mod hive_shared;
pub mod host;
pub mod jimmy;
pub mod liquid_black;
pub mod marriage;
pub mod monk;
pub mod mordecai_shop;
pub mod premium_purchase;
pub mod quest_dialogue;
pub mod quest_shop;
pub mod reward_callbacks;
pub mod seasonal;
pub mod service_context;
pub mod session_transfer;
pub mod shop_hours;
pub mod threatened_dreams;
pub mod viola;
pub mod world_contributions;
pub mod yeo;

use super::AdmissionOwners;
use super::bank_npc::BankConfirmation;
use super::bank_npc::BankDialogueContext;
use super::item_ref_admission::pinned_index;
use super::npc_talk::TalkNpc;
use super::npc_talk::talk;
use crate::chat::ChatPosition;
use crate::chat::ChatText;
use crate::content::item_ref::ItemDefinitionIndex;
use crate::durability::bank::BankCoinFacts;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::npc_command::dialogue::services::TEXT as LINES;
use host::ChatRuntime;
use oteryn_gameplay_economy::npc_trade::NPC_TRADE_QUANTITY_MAX as MAX_TRADE_QUANTITY;
use oteryn_gameplay_entities::rashid_schedule::RASHID_NPC_KEY;
pub use oteryn_gameplay_npc::npc_command::NpcTalkOutcome;
pub use oteryn_gameplay_npc::npc_command::NpcTradeOffer;
pub use oteryn_gameplay_npc::npc_command::NpcTradeRefusal;
pub use oteryn_gameplay_npc::npc_command::NpcUpdate;
use oteryn_gameplay_npc::npc_command::projected;
use oteryn_gameplay_npc::npc_talk::asks_to_trade_for;
use oteryn_protocol_oteryn::npc_service::NpcConversation;
use oteryn_protocol_oteryn::npc_service::NpcConversationState;
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::npc_service::NpcTalkIntent;
use oteryn_protocol_oteryn::npc_service::NpcTradeIntent;
use oteryn_protocol_oteryn::npc_service::NpcTradeWindow;
use oteryn_protocol_oteryn::npc_service::TALK_RANGE_TILES;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::collections::HashMap;
use std::collections::VecDeque;
use std::sync::Mutex;

pub use oteryn_gameplay_npc::npc_command::NpcContinuity;

pub fn bank_coin_definitions(
    admission: &AdmissionOwners<'_, '_, '_>,
    runtime: &ChannelRuntimeV1,
) -> Option<(
    crate::durability::item_mint::TypedDefinitionRef,
    crate::durability::item_mint::TypedDefinitionRef,
    crate::durability::item_mint::TypedDefinitionRef,
)> {
    use crate::domain::currency::{COIN_DEFINITION_FAMILY, Coin};
    let index = pinned_index(runtime, admission.active_generation)?;
    let coin = |coin: Coin| {
        Some(crate::durability::item_mint::TypedDefinitionRef {
            family: COIN_DEFINITION_FAMILY.into(),
            production_key: coin.production_key().into(),
            revision_ref: index.revision(coin.production_key())?.into(),
        })
    };
    Some((
        coin(Coin::Gold)?,
        coin(Coin::Platinum)?,
        coin(Coin::Crystal)?,
    ))
}

/// The instants of the talk intents of the last second of one session.
pub type RecentIntents = VecDeque<u64>;

#[derive(Clone, Copy)]
pub enum TradeWindowSelection {
    Ordinary,
    Mordecai(&'static mordecai_shop::Category),
}

fn shop_opening_reply(npc: &str, line: &str, player_name: &str) -> Option<String> {
    const CATEGORIES: &str = "<GetFormattedShopCategoryNames()>";
    let expanded = if line.contains(CATEGORIES) {
        Some(line.replace(CATEGORIES, &mordecai_shop::formatted_category_names(npc)?))
    } else {
        None
    };
    let line = expanded.as_deref().unwrap_or(line);
    // Source records can retain Lua expressions with no native dialogue binding.
    (!line.contains("<Get"))
        .then(|| oteryn_gameplay_npc::quest_greetings::render_player_name(line, player_name))
}

/// What the server holds of one session's NPC state.
#[derive(Default)]
pub struct SessionNpc {
    pub recent: RecentIntents,
    pub healing_command: Option<u64>,
    /// The NPC and shop selection shown to the session (domain 8).
    pub window: Option<(EntityRef, TradeWindowSelection)>,
    pub window_npc_key: String,
    /// The exact bounded offer list shown in this window, including its rank filter.
    pub window_offers: Vec<crate::content::ProjectV2ServiceOffer>,
    /// Display cache only; the NPC trade writer independently checks quest points.
    pub grizzly_shop_points: Option<i64>,
    pub grizzly_shop_items: std::collections::BTreeSet<String>,
    pub quest_shop_offers: std::collections::BTreeSet<(
        String,
        String,
        crate::content::ProjectV2ServiceOfferDirection,
    )>,
    // D1103: confirmation and retained receipt intent use this existing session owner.
    pub vocation: Option<host::NpcVocationConversation>,
    pub bank: Option<PendingBank>,
    pub guild_bank: Option<guild_bank::Pending>,
    pub bank_amount: Option<bank_dialogue::AmountPrompt>,
    pub robbery: Option<crate::durability::world_event::bank_robbery::RecognizedBag>,
    #[cfg(any(test, feature = "test-support"))]
    pub interrupt_robbery_after_commit: Option<u64>,
    pub exchange: Option<coin_exchange::Pending>,
    pub benevola: Option<benevola::Pending>,
    pub yeo: Option<yeo::Pending>,
    #[cfg(any(test, feature = "test-support"))]
    pub yeo_last_request: Option<crate::durability::npc_trade::NpcTradeRequest>,
    pub grizzly: grizzly::Conversation,
    pub premium: Option<premium_purchase::PendingPurchase>,
    pub marriage: Option<marriage::Pending>,
    pub monk: Option<monk::Pending>,
    pub viola: Option<viola::Pending>,
    pub seasonal: Option<seasonal::Pending>,
    pub world_contribution: Option<world_contributions::Pending>,
    pub carried_demand: Option<carried_demand::Pending>,
    pub quest_dialogue: quest_dialogue::State,
    pub catalogue: Option<catalogue::Pending>,
    pub delayed_end: Option<catalogue::DelayedEnd>,
    pub endgame: Option<endgame::Pending>,
    pub classic: Option<classic_quests::Pending>,
    pub liquid_black: Option<liquid_black::State>,
    pub threatened_dreams: Option<threatened_dreams::Pending>,
    pub hireling: Option<hireling_services::State>,
}

pub struct PendingBank {
    pub confirmation: BankConfirmation,
    pub fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    pub node_id: [u8; 16],
    pub node_revision: u64,
    pub catalogue_revision: u64,
    pub coins: Option<BankCoinFacts>,
}

/// The NPC conversations of the admitted sessions of one Channel. The lock is never held across
/// an await and is taken after the runtime lock.
#[derive(Default)]
pub struct NpcConversations {
    pub jimmy_assassins: Mutex<Vec<ExactActorRef>>,
    pub sessions: Mutex<HashMap<GameSessionId, SessionNpc>>,
    #[cfg(any(test, feature = "test-support"))]
    pub fixture_callback_rows:
        std::sync::OnceLock<Vec<oteryn_gameplay_quests::quest::reward_callbacks::RewardCallback>>,
    #[cfg(any(test, feature = "test-support"))]
    pub fixture_offer_rows: std::sync::OnceLock<Vec<reward_callbacks::Offer>>,
    #[cfg(any(test, feature = "test-support"))]
    pub fixture_shop_hours:
        std::sync::OnceLock<crate::content::npc_catalogue::shop_hours::ShopHours>,
    #[cfg(any(test, feature = "test-support"))]
    pub test_rashid_utc_ms: std::sync::atomic::AtomicI64,
}

impl NpcConversations {
    pub fn schedule_now(&self) -> Option<i64> {
        #[cfg(any(test, feature = "test-support"))]
        {
            let fixed = self
                .test_rashid_utc_ms
                .load(std::sync::atomic::Ordering::Relaxed);
            if fixed != 0 {
                return Some(fixed);
            }
        }
        crate::world_clock::now_utc_ms().and_then(|now| i64::try_from(now).ok())
    }

    #[allow(
        dead_code,
        reason = "D1220: A2 NPC caller must retrieve the retained confirmed choice; preserve this authored port until D1173 integration."
    )]
    pub fn dawnport_choice(&self, session: GameSessionId) -> Option<host::ConfirmedNpcVocation> {
        self.sessions
            .lock()
            .ok()?
            .get(&session)?
            .vocation
            .as_ref()?
            .confirmed()
    }
    #[allow(
        dead_code,
        reason = "D1220: A2 NPC caller retains the exact durable request across unknown commits; D1173 integration is pending."
    )]
    pub fn retain_dawnport_choice(
        &self,
        session: GameSessionId,
        occurrence: crate::durability::character_build::BuildOccurrence,
        request: host::RetainedNpcVocation,
    ) -> bool {
        self.sessions
            .lock()
            .ok()
            .and_then(|mut sessions| {
                sessions
                    .get_mut(&session)?
                    .vocation
                    .as_mut()
                    .map(|topic| topic.retain(occurrence, request))
            })
            .unwrap_or(false)
    }
    #[allow(
        dead_code,
        reason = "D1220: A2 NPC caller clears only the rolled-back retained request; D1173 integration is pending."
    )]
    pub fn rollback_dawnport_request(
        &self,
        session: GameSessionId,
        occurrence: crate::durability::character_build::BuildOccurrence,
    ) {
        if let Ok(mut sessions) = self.sessions.lock()
            && let Some(topic) = sessions
                .get_mut(&session)
                .and_then(|state| state.vocation.as_mut())
        {
            topic.rollback_request(occurrence);
        }
    }
    /// Releases the confirmed choice that a refusal before retention leaves behind.
    pub fn cancel_dawnport_choice(
        &self,
        session: GameSessionId,
        occurrence: crate::durability::character_build::BuildOccurrence,
    ) {
        if let Ok(mut sessions) = self.sessions.lock()
            && let Some(topic) = sessions
                .get_mut(&session)
                .and_then(|state| state.vocation.as_mut())
        {
            topic.cancel_unretained(occurrence);
        }
    }
    /// An unavailable database refused nothing: the quoted vocation waits for the next `yes`.
    pub fn ask_dawnport_choice_again(
        &self,
        session: GameSessionId,
        occurrence: crate::durability::character_build::BuildOccurrence,
    ) {
        if let Ok(mut sessions) = self.sessions.lock()
            && let Some(topic) = sessions
                .get_mut(&session)
                .and_then(|state| state.vocation.as_mut())
        {
            topic.ask_again_unretained(occurrence);
        }
    }
    #[allow(
        dead_code,
        reason = "D1220: A2 NPC caller clears the confirmed topic after actual durable completion; D1173 integration is pending."
    )]
    pub fn complete_dawnport_choice(
        &self,
        session: GameSessionId,
        occurrence: crate::durability::character_build::BuildOccurrence,
    ) {
        if let Ok(mut sessions) = self.sessions.lock()
            && let Some(state) = sessions.get_mut(&session)
            && state
                .vocation
                .as_ref()
                .and_then(|topic| topic.confirmed())
                .is_some_and(|choice| choice.occurrence == occurrence)
        {
            state.vocation = None;
        }
    }
    pub fn quest_dialogue_pending(&self, session: GameSessionId) -> Option<bool> {
        Some(
            self.sessions
                .lock()
                .ok()?
                .get(&session)
                .is_some_and(|state| state.quest_dialogue.has_pending_value()),
        )
    }

    pub fn cancel_bank(&self, session: GameSessionId) {
        if let Ok(mut sessions) = self.sessions.lock()
            && let Some(state) = sessions.get_mut(&session)
        {
            state.bank = None;
            state.guild_bank = None;
            state.bank_amount = None;
            state.exchange = None;
        }
    }

    pub fn take_bank(&self, session: GameSessionId) -> Option<PendingBank> {
        self.sessions.lock().ok()?.get_mut(&session)?.bank.take()
    }

    pub fn prompt_bank(&self, session: GameSessionId, pending: PendingBank) -> bool {
        let Ok(mut sessions) = self.sessions.lock() else {
            return false;
        };
        sessions.entry(session).or_default().bank = Some(pending);
        true
    }

    pub fn current_bank(
        &self,
        chat: &ChatRuntime,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        intent: &NpcTalkIntent,
    ) -> Option<(u64, u64, String)> {
        let context = self.current_npc(chat, runtime, actor, session, intent)?;
        let book = chat.npc_talk()?;
        (book.get(&context.2).is_some_and(|entry| entry.bank())
            || context.2.starts_with("oteryn:npc.hireling-bank:")
            || hireling_services::bank_selected(self, session, &context))
        .then_some(context)
    }

    pub fn bank_reply(intent: &NpcTalkIntent, line: String) -> NpcTalkOutcome {
        Self::reply_with_state(intent, line, NpcConversationState::Open)
    }

    pub fn reply_with_state(
        intent: &NpcTalkIntent,
        line: String,
        state: NpcConversationState,
    ) -> NpcTalkOutcome {
        NpcTalkOutcome {
            unknown: false,
            inventory_changed: false,
            disposition: NpcIntentDisposition::Ok,
            conversation: Some(NpcConversation {
                open: Some((intent.npc_actor, state)),
                lines: vec![line],
            }),
            window: None,
        }
    }

    /// The session is retired: its rate window goes with it. The conversation itself lives in
    /// the chat state of the session, shared with the chat path.
    pub fn forget(&self, session: GameSessionId) {
        if let Ok(mut sessions) = self.sessions.lock() {
            sessions.remove(&session);
        }
    }

    /// The domain 7 payload when the conversation of `session` differs from `shown`, the NPC the
    /// connection last showed: a conversation the chat path opened, or one a move closed or whose
    /// NPC is gone or out of `NPC0-RL-07` range, which ends here with the NPC's walk-away line
    /// (NPC-0 section 4.1, NPC-BEHAVIOUR-0 section 7). The range check runs on every committed
    /// step, relocation and respawn ([`ChatRuntime::close_out_of_range`]); here it also catches an
    /// NPC that moved or left.
    pub fn follow(
        &self,
        chat: &ChatRuntime,
        runtime: &ChannelRuntimeV1,
        session: GameSessionId,
        shown: Option<EntityRef>,
    ) -> Option<NpcUpdate> {
        catalogue::follow_end(self, chat, session);
        chat.close_out_of_range(runtime, session);
        let current = chat.engaged(session).and_then(|npc_ref| {
            if let Some((viewer, named)) = self.sessions.lock().ok().and_then(|sessions| {
                sessions
                    .get(&session)?
                    .hireling
                    .as_ref()
                    .map(|state| (state.viewer, state.npc))
            }) && let Some(npc) = service_context::live_npc(runtime, viewer, session, named)
                && npc.actor == npc_ref
            {
                return Some(named);
            }
            let visible = runtime.visible_players_and_npcs();
            let npc = visible.npcs.iter().find(|npc| npc.actor == npc_ref)?;
            Some(EntityRef {
                identity: npc.actor.placement_identity(),
                generation: npc.generation,
            })
        });
        let farewells = chat.take_walked_away(session);
        let window = self.close_window(session, current.map(|npc| npc.identity));
        NpcUpdate::follow(current, shown, farewells, window)
    }

    /// The closed window to send when the session was shown one for an NPC it no longer talks to.
    pub fn close_window(
        &self,
        session: GameSessionId,
        talking_to: Option<[u8; 16]>,
    ) -> Option<NpcTradeWindow> {
        let mut sessions = self.sessions.lock().ok()?;
        let state = sessions.get_mut(&session)?;
        let (shown, _) = state.window?;
        talking_to
            .is_none_or(|identity| identity != shown.identity)
            .then(|| {
                state.window = None;
                state.window_offers.clear();
                NpcTradeWindow::default()
            })
    }

    pub fn rate_refusal(
        &self,
        chat: &ChatRuntime,
        session: GameSessionId,
        now: SemanticTimeMicros,
    ) -> Option<NpcTalkOutcome> {
        let disposition = match self.sessions.lock() {
            Ok(mut sessions) => {
                let recent = &mut sessions.entry(session).or_default().recent;
                if oteryn_gameplay_npc::npc_command::admit_talk(recent, now) {
                    return None;
                }
                NpcIntentDisposition::RateLimited
            }
            Err(_) => NpcIntentDisposition::Rejected,
        };
        Some(NpcTalkOutcome {
            window: self.close_window(
                session,
                chat.engaged(session).map(|npc| npc.placement_identity()),
            ),
            ..NpcTalkOutcome::only(disposition)
        })
    }

    /// One talk intent of the admitted `actor`, under the runtime lock the caller holds. `items`
    /// is the pinned Item index of the Channel's generation; without it no window opens.
    #[allow(
        clippy::too_many_arguments,
        reason = "the intent's whole context under one runtime lock"
    )]
    pub fn talk_in(
        &self,
        chat: &ChatRuntime,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        intent: &NpcTalkIntent,
        now: SemanticTimeMicros,
        items: Option<&ItemDefinitionIndex>,
    ) -> NpcTalkOutcome {
        if let Some(refusal) = self.rate_refusal(chat, session, now) {
            return refusal;
        }
        self.talk_admitted(chat, runtime, actor, session, intent, items, || false)
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "the shop entitlement is checked while qualifying the focused NPC request"
    )]
    pub fn talk_admitted(
        &self,
        chat: &ChatRuntime,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        intent: &NpcTalkIntent,
        items: Option<&ItemDefinitionIndex>,
        rashid_trade_allowed: impl FnOnce() -> bool,
    ) -> NpcTalkOutcome {
        let prior_focus = chat.engaged(session);
        let mut outcome = self.converse(chat, runtime, actor, session, intent);
        let talking_to = chat.engaged(session);
        if prior_focus.is_some()
            && prior_focus != talking_to
            && let Ok(mut sessions) = self.sessions.lock()
            && let Some(state) = sessions.get_mut(&session)
        {
            state.quest_dialogue.restart_topic();
            state.carried_demand = None;
        }
        let opened = (outcome.disposition == NpcIntentDisposition::Ok
            && talking_to.is_some_and(|npc| npc.placement_identity() == intent.npc_actor.identity))
        .then(|| {
            let npc = service_context::live_npc(runtime, actor, session, intent.npc_actor)?;
            let focused = prior_focus == Some(npc.actor);
            let category = focused
                .then(|| mordecai_shop::Category::for_message(&npc.key, &intent.text))
                .flatten();
            let text = ChatText::parse(&intent.text).ok()?;
            let silver_trade =
                focused && reward_callbacks::cledwyn_silver_trade(&npc.key, text.as_str());
            if category.is_none() && !silver_trade && !asks_to_trade_for(&npc.key, text.as_str()) {
                return None;
            }
            let entry = chat.npc_talk().and_then(|book| book.get(&npc.key));
            if focused
                && !silver_trade
                && entry.is_some_and(|entry| {
                    entry.dialogue_keyword_preempts_trade(&npc.key, text.as_str())
                })
            {
                return None;
            }
            if npc.key == RASHID_NPC_KEY && !rashid_trade_allowed() {
                outcome = Self::bank_reply(intent, LINES.npc_command_rashid.into());
                return self.close_window(session, None);
            }
            if let Err(line) = self.shop_open(&npc.key) {
                if let Some(line) = line {
                    outcome = Self::bank_reply(intent, line.to_owned());
                }
                return self.close_window(session, None);
            }
            let selection = if let Some(category) = category {
                outcome.conversation = Some(NpcConversation {
                    open: Some((intent.npc_actor, NpcConversationState::Open)),
                    lines: vec![category.reply()],
                });
                TradeWindowSelection::Mordecai(category)
            } else {
                TradeWindowSelection::Ordinary
            };
            let window =
                self.open_window(chat, runtime, session, intent.npc_actor, items, selection)?;
            // A donor category callback sends its own reply and opens the window directly.
            if window.open.is_some()
                && matches!(selection, TradeWindowSelection::Ordinary)
                && let Some(entry) = entry
                && !entry.send_trade().is_empty()
                && let Some(name) = chat.speaker_name(session)
            {
                let used_lines = outcome
                    .conversation
                    .as_ref()
                    .map_or(0, |reply| reply.lines.len());
                let remaining =
                    oteryn_protocol_oteryn::npc_service::MAX_REPLY_LINES.saturating_sub(used_lines);
                let mut lines = entry
                    .send_trade()
                    .iter()
                    .filter_map(|line| shop_opening_reply(&npc.key, line, &name))
                    .take(remaining);
                if let Some(first) = lines.next() {
                    let conversation =
                        outcome.conversation.get_or_insert_with(|| NpcConversation {
                            open: Some((intent.npc_actor, NpcConversationState::Open)),
                            lines: Vec::new(),
                        });
                    conversation.lines.push(first);
                    conversation.lines.extend(lines);
                }
            }
            Some(window)
        })
        .flatten();
        outcome.window = match opened {
            Some(window) => Some(window),
            None => self.close_window(session, talking_to.map(|npc| npc.placement_identity())),
        };
        outcome
    }

    /// One trade intent of the admitted `actor`, under the runtime lock the caller holds (NPC-0
    /// §5.1). The named NPC must be the visible one of this generation (else `STALE`), the one the
    /// session's conversation is held with (else `NO_CONVERSATION`) and within the talk range
    /// (else `NOT_IN_RANGE`). The window must be open on it and the quantity within 1..=100 (else
    /// `REJECTED`). The catalogue revision, the offer index, the side and the unit price must be
    /// the server's at that revision: any mismatch is `STALE` and re-projects the window. Charged,
    /// fluid and non-gold offers are outside the trade commit and `REJECTED`.
    pub fn trade_in(
        &self,
        chat: &ChatRuntime,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        intent: &NpcTradeIntent,
        items: Option<&ItemDefinitionIndex>,
    ) -> Result<NpcTradeOffer, Box<NpcTradeRefusal>> {
        self.trade_in_with_maximum(
            chat,
            runtime,
            actor,
            session,
            intent,
            items,
            MAX_TRADE_QUANTITY,
        )
    }

    /// Match metadata to this session's active native hireling window.
    pub fn hireling_quote(&self, session: GameSessionId, npc: EntityRef) -> bool {
        self.sessions.lock().ok().is_some_and(|sessions| {
            sessions
                .get(&session)
                .and_then(|state| state.hireling.as_ref())
                .is_some_and(|hireling| hireling.npc == npc)
        })
    }

    pub fn sale_quote_subtypes(
        &self,
        session: GameSessionId,
        window: &NpcTradeWindow,
        items: &ItemDefinitionIndex,
    ) -> Option<Vec<Option<i16>>> {
        let sessions = self.sessions.lock().ok()?;
        let state = sessions.get(&session)?;
        let (npc, _) = state.window?;
        if window.open?.0 != npc {
            return None;
        }
        let mut offers = projected(&state.window_offers, items);
        Some(
            window
                .offers
                .iter()
                .map(|shown| {
                    let (offer, source) = offers.next()?;
                    if offer != *shown || offer.side != oteryn_protocol_oteryn::npc_service::NpcTradeSide::Sell {
                        return None;
                    }
                    if oteryn_gameplay_content::content::npc_catalogue::subtype_trades::fluid_container(&source.item.key) {
                        i16::try_from(source.sub_type.unwrap_or(0)).ok().filter(|v| (0..=20).contains(v))
                    } else {
                        Some(0)
                    }
                })
                .collect(),
        )
    }

    /// Which shown offers a packed purchase caps at one unit: an annual single
    /// purchase, or the blank scroll of Albinius. Each shown offer that matches the projected offer at its
    /// position maps to `Some(capped)`; any other shown offer maps to `None`, so one
    /// mismatch leaves the other offers' packed quotes intact. The outer `None` means the
    /// shown window is not the session's window.
    pub fn packed_quote_limits(
        &self,
        session: GameSessionId,
        window: &NpcTradeWindow,
        items: &ItemDefinitionIndex,
    ) -> Option<Vec<Option<bool>>> {
        let sessions = self.sessions.lock().ok()?;
        let state = sessions.get(&session)?;
        let (npc, _) = state.window?;
        if window.open?.0 != npc {
            return None;
        }
        let mut offers = projected(&state.window_offers, items);
        Some(
            window
                .offers
                .iter()
                .map(|shown| {
                    let (offer, source) = offers.next()?;
                    (offer == *shown).then(|| {
                        oteryn_gameplay_economy::npc_trade::annual_single_purchase(
                            &state.window_npc_key,
                            &source.item.key,
                        ) || (state.window_npc_key == oteryn_gameplay_content::content::npc_catalogue::quest_shops::ALBINIUS
                            && source.item.key == oteryn_gameplay_content::content::npc_catalogue::quest_shops::BLANK_IMBUEMENT_SCROLL)
                    })
                })
                .collect(),
        )
    }

    /// The negotiated shop extension uses the same range, catalogue and session owner.
    pub fn trade_in_extended(
        &self,
        chat: &ChatRuntime,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        intent: &NpcTradeIntent,
        items: Option<&ItemDefinitionIndex>,
    ) -> Result<NpcTradeOffer, Box<NpcTradeRefusal>> {
        self.trade_in_with_maximum(
            chat,
            runtime,
            actor,
            session,
            intent,
            items,
            oteryn_gameplay_economy::npc_trade::NPC_TRADE_BULK_QUANTITY_MAX,
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "the exact current NPC context and negotiated quantity ceiling"
    )]
    fn trade_in_with_maximum(
        &self,
        chat: &ChatRuntime,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        intent: &NpcTradeIntent,
        items: Option<&ItemDefinitionIndex>,
        maximum: u32,
    ) -> Result<NpcTradeOffer, Box<NpcTradeRefusal>> {
        use NpcIntentDisposition as Disposition;
        let Some(speaker) = service_context::speaker_position(runtime, actor, session) else {
            return Err(Box::new(NpcTradeRefusal::only(Disposition::Rejected)));
        };
        let Some(npc) = service_context::live_npc(runtime, actor, session, intent.npc_actor) else {
            return Err(Box::new(NpcTradeRefusal::only(Disposition::Stale)));
        };
        if chat.engaged(session) != Some(npc.actor) {
            return Err(Box::new(NpcTradeRefusal::only(Disposition::NoConversation)));
        }
        if speaker.floor != npc.position.floor
            || speaker.x.abs_diff(npc.position.x) > TALK_RANGE_TILES
            || speaker.y.abs_diff(npc.position.y) > TALK_RANGE_TILES
        {
            return Err(Box::new(NpcTradeRefusal::only(Disposition::NotInRange)));
        }
        let (shown, shown_offers) = self
            .sessions
            .lock()
            .ok()
            .and_then(|sessions| {
                sessions
                    .get(&session)
                    .map(|state| (state.window, state.window_offers.clone()))
            })
            .unwrap_or_default();
        let Some((_, selection)) = shown.filter(|(npc, _)| *npc == intent.npc_actor) else {
            // No window is open on this NPC: there is nothing to re-project.
            return Err(Box::new(NpcTradeRefusal::only(Disposition::Rejected)));
        };
        if let Err(line) = self.shop_open(&npc.key) {
            return Err(Box::new(self.refuse_closed_shop(
                session,
                intent.npc_actor,
                line,
            )));
        }
        // NPC-0 §5.1: the client's revision, offer and price are only stale checks; a mismatch
        // is STALE and re-projects the window.
        let stale = || {
            let window = self
                .open_window(chat, runtime, session, intent.npc_actor, items, selection)
                .unwrap_or_default();
            if window.open.is_none()
                && let Ok(mut sessions) = self.sessions.lock()
                && let Some(state) = sessions.get_mut(&session)
            {
                state.window = None;
                state.window_offers.clear();
            }
            NpcTradeRefusal {
                disposition: Disposition::Stale,
                update: NpcUpdate {
                    conversation: None,
                    window: Some(window),
                },
            }
        };
        let rejected = || NpcTradeRefusal::only(Disposition::Rejected);
        let (Some(book), Some(items), Some(npc_key)) =
            (chat.npc_talk(), items, Some(npc.key.as_str()))
        else {
            return Err(Box::new(rejected()));
        };
        if crate::durability::house_hireling::npc_identity(npc_key).is_some() {
            return hireling_services::resolve_trade(
                self, session, npc_key, intent, items, maximum,
            );
        }
        let Some(entry) = book.get(npc_key) else {
            return Err(Box::new(rejected()));
        };
        if !(1..=maximum).contains(&intent.quantity) {
            return Err(Box::new(rejected()));
        }
        if intent.catalogue_revision != book.catalogue_revision() {
            return Err(Box::new(stale()));
        }
        let Some(source) = usize::try_from(intent.offer_index)
            .ok()
            .and_then(|index| shown_offers.get(index))
        else {
            return Err(Box::new(stale()));
        };
        if source.currency.is_some() || !entry.offers().contains(source) {
            return Err(Box::new(rejected()));
        }
        if self.quest_price_moved(session, npc_key, source) {
            return Err(Box::new(stale()));
        }
        let Some((offer, _)) = projected(std::slice::from_ref(source), items).next() else {
            return Err(Box::new(stale()));
        };
        if offer.side != intent.side || offer.unit_price != intent.expected_unit_price {
            return Err(Box::new(stale()));
        }
        Ok(NpcTradeOffer {
            sub_type: source.sub_type,
            npc_key: npc_key.to_owned(),
            catalogue_revision: intent.catalogue_revision,
            offer_index: intent.offer_index,
            side: offer.side,
            quantity: intent.quantity,
            count: offer.count,
            unit_price: offer.unit_price,
            item_key: source.item.key.clone(),
            item_revision: source.item.revision.clone(),
        })
    }

    /// A talk intent with no pinned Item index, so no window.
    #[cfg(any(test, feature = "test-support"))]
    pub fn talk(
        &self,
        chat: &ChatRuntime,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        intent: &NpcTalkIntent,
        now: SemanticTimeMicros,
    ) -> NpcTalkOutcome {
        self.talk_in(chat, runtime, actor, session, intent, now, None)
    }

    pub fn converse(
        &self,
        chat: &ChatRuntime,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        intent: &NpcTalkIntent,
    ) -> NpcTalkOutcome {
        use NpcIntentDisposition as Disposition;

        let (Some(book), Ok(text)) = (chat.npc_talk(), ChatText::parse(&intent.text)) else {
            return NpcTalkOutcome::only(Disposition::Rejected);
        };
        let Some(speaker) = service_context::speaker_position(runtime, actor, session) else {
            return NpcTalkOutcome::only(Disposition::Rejected);
        };
        let Some(npc) = service_context::live_npc(runtime, actor, session, intent.npc_actor) else {
            return NpcTalkOutcome {
                unknown: false,
                inventory_changed: false,
                disposition: Disposition::Stale,
                conversation: end(chat, session, intent),
                window: None,
            };
        };
        let (Ok(speaker_floor), Ok(npc_floor)) = (
            u8::try_from(speaker.floor),
            u8::try_from(npc.position.floor),
        ) else {
            return NpcTalkOutcome::only(Disposition::Rejected);
        };
        let at = ChatPosition {
            x: speaker.x,
            y: speaker.y,
            floor: speaker_floor,
        };
        let there = ChatPosition {
            x: npc.position.x,
            y: npc.position.y,
            floor: npc_floor,
        };
        if Some(npc.key.as_str()) == Some(host::DAWNPORT_CHOICE_NPC) {
            if runtime.owner_fence().is_err()
                || !runtime
                    .player_control_facts(actor, session)
                    .is_ok_and(|facts| facts.control_loss.is_none())
            {
                return NpcTalkOutcome::only(Disposition::Rejected);
            }
            if at
                .distance(there)
                .is_none_or(|distance| distance > TALK_RANGE_TILES)
            {
                return NpcTalkOutcome {
                    unknown: false,
                    inventory_changed: false,
                    disposition: Disposition::NotInRange,
                    conversation: end(chat, session, intent),
                    window: None,
                };
            }
            // Dialogue-backed Oressa does not need a generated-reply book entry.
            // Rate, exact generation, present actor and range were checked by this owner.
            let Ok(mut sessions) = self.sessions.lock() else {
                return NpcTalkOutcome::only(Disposition::Rejected);
            };
            return host::dawnport_choice_dialogue(
                &mut sessions.entry(session).or_default().vocation,
                chat,
                actor,
                session,
                intent.npc_actor,
                npc.actor,
                text.as_str(),
            );
        }
        let hireling_bank = super::npc_talk::hireling_bank_entry();
        let Some(entry) = Some(npc.key.as_str()).and_then(|key| {
            book.get(key).or_else(|| {
                (key.starts_with("oteryn:npc.hireling-bank:")
                    || crate::durability::house_hireling::npc_identity(key).is_some())
                .then_some(&hireling_bank)
            })
        }) else {
            // A placed NPC without an admitted talk entry is silent.
            return NpcTalkOutcome::only(Disposition::NoConversation);
        };
        if at
            .distance(there)
            .is_none_or(|distance| distance > TALK_RANGE_TILES)
        {
            return NpcTalkOutcome {
                unknown: false,
                inventory_changed: false,
                disposition: Disposition::NotInRange,
                window: None,
                // The walk-away closes the conversation here, so its line is sent now: the
                // follow tick sees nothing left to close (NPC-0 section 4.1).
                conversation: end(chat, session, intent).map(|mut closed| {
                    let line = oteryn_gameplay_npc::quest_greetings::walkaway(&npc.key)
                        .unwrap_or(entry.walkaway());
                    if !line.is_empty()
                        && let Some(name) = chat.speaker_name(session)
                    {
                        closed.lines.push(
                            oteryn_gameplay_npc::quest_greetings::render_player_name(line, &name),
                        );
                    }
                    closed
                }),
            };
        }
        let npcs = [TalkNpc {
            id: npc.actor,
            position: there,
            entry,
        }];
        let female = chat.female_npc_speaker(session);
        let Some((reply, had, engaged)) = chat.converse(session, |engaged| {
            let prior = *engaged;
            let had = prior.is_some();
            let reply = talk(at, &text, &npcs, engaged, female);
            if reply.is_none() {
                // Only the NPC this command names was offered to the rule, so a command it does not
                // answer must not end a conversation held with another NPC.
                *engaged = prior;
            }
            (reply, had, engaged.is_some())
        }) else {
            // An unknown session, or an NPC already serving `NPC0-RL-05` customers.
            return NpcTalkOutcome::only(Disposition::Rejected);
        };
        let Some(reply) = reply else {
            // Nothing recognised: without a conversation there is nobody to answer.
            return NpcTalkOutcome::only(if had {
                Disposition::Ok
            } else {
                Disposition::NoConversation
            });
        };
        let open = engaged.then_some((intent.npc_actor, NpcConversationState::Open));
        NpcTalkOutcome {
            unknown: false,
            inventory_changed: false,
            disposition: Disposition::Ok,
            conversation: Some(NpcConversation {
                open,
                lines: reply.into_lines().collect(),
            }),
            window: None,
        }
    }
}

/// Ends the conversation of `session` when the intent named the NPC it was held with; returns the
/// closing payload then.
pub fn end(
    chat: &ChatRuntime,
    session: GameSessionId,
    intent: &NpcTalkIntent,
) -> Option<NpcConversation> {
    let engaged = chat
        .engaged(session)
        .filter(|engaged| engaged.placement_identity() == intent.npc_actor.identity)?;
    chat.end_engagement(session, engaged)
        .then(NpcConversation::default)
}

// A method that calls one of the same name calls the inherent one.

pub fn travel_failure_kind(
    error: &crate::durability::npc_travel::TravelStoreError,
) -> &'static str {
    use crate::durability::npc_travel::TravelStoreError;
    match error {
        TravelStoreError::Storage(error) => super::logout::durability_failure_kind(error),
        TravelStoreError::Fence(error) => progression_read_error(error)
            .map(super::logout::durability_failure_kind)
            .unwrap_or("authority"),
        TravelStoreError::AuthorityRejected => "authority",
        _ => "invalid_state",
    }
}

pub fn npc_read_attempt<T, E>(
    result: Result<T, E>,
    durability: impl FnOnce(&E) -> Option<&crate::durability::DurabilityError>,
) -> Result<Result<T, E>, crate::durability::DurabilityError> {
    use crate::durability::DurabilityError;
    match result.as_ref().err().and_then(durability) {
        Some(DurabilityError::HolderBusy(busy)) => Err(DurabilityError::HolderBusy(*busy)),
        Some(DurabilityError::RootNotReady) => Err(DurabilityError::RootNotReady),
        Some(DurabilityError::RootPassDeadlineExceeded) => {
            Err(DurabilityError::RootPassDeadlineExceeded)
        }
        _ => Ok(result),
    }
}

pub fn progression_read_error(
    error: &crate::durability::character_progression::CharacterProgressionError,
) -> Option<&crate::durability::DurabilityError> {
    match error {
        crate::durability::character_progression::CharacterProgressionError::Unavailable(error) => {
            Some(error)
        }
        _ => None,
    }
}
