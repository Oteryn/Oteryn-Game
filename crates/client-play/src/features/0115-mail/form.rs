//! Platform-neutral property and service form: title, labelled fields, buttons and a summary.
//! The session owns the values; the desktop shell only presents and submits them.
use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
use tokio::sync::mpsc::UnboundedSender;

/// Open, pending, the field values and the summary text.
pub(in crate::play) type Snapshot = (bool, bool, Vec<String>, String);

#[derive(Clone, Copy)]
pub(in crate::play) struct Form {
    pub title: &'static str,
    pub labels: &'static [&'static str],
    pub buttons: &'static [&'static str],
    pub snapshot: fn(&Mailbox) -> Snapshot,
    pub set_open: fn(&mut Mailbox, bool),
    pub submit: fn(&mut Mailbox, &UnboundedSender<PlayCommand>, usize, Vec<String>),
}

/// A feature's per-frame upkeep while its form is open, such as paging a catalogue.
type Tick = fn(&mut Mailbox, &UnboundedSender<PlayCommand>);

/// The buttons that would do nothing now, such as Previous on the first page.
type Idle = fn(&Mailbox) -> Vec<usize>;

/// One registered form window: how it is built and its optional per-frame upkeep.
/// Each feature's own key or opener opens it; the window only presents what is open.
#[derive(Clone, Copy)]
pub struct FeatureForm {
    build: fn(&PlayLink) -> Form,
    tick: Option<Tick>,
    suspend: Option<fn(&Mailbox) -> bool>,
    idle: Option<Idle>,
    localized_captions: bool,
}

/// What a form window shows on this frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormView {
    pub title: &'static str,
    pub labels: &'static [&'static str],
    pub buttons: &'static [&'static str],
    pub open: bool,
    /// Temporarily hidden while retaining the form's position in the window stack.
    pub suspended: bool,
    pub localized_captions: bool,
    pub pending: bool,
    /// The buttons that are disabled, because a press would do nothing now.
    pub idle: Vec<usize>,
    pub fields: Vec<String>,
    pub text: String,
    #[cfg(bevy_shell)]
    pub cooldown_cursor: Option<String>,
}

/// One trimmed field value; a missing field reads as empty.
pub(in crate::play) fn field(values: &[String], index: usize) -> &str {
    values.get(index).map_or("", |value| value.trim())
}

/// Which of the buttons Previous (1) and Next (2) have no page to turn to.
pub(in crate::play) fn idle_pages(has_previous: bool, has_next: bool) -> Vec<usize> {
    [(1, has_previous), (2, has_next)]
        .into_iter()
        .filter_map(|(button, turns)| (!turns).then_some(button))
        .collect()
}

const fn entry(build: fn(&PlayLink) -> Form, tick: Option<Tick>) -> FeatureForm {
    FeatureForm {
        build,
        tick,
        suspend: None,
        idle: None,
        localized_captions: false,
    }
}

/// The forms the shared frontend presents with its generic form window, in feature order.
/// Every feature with its own Bevy presenter stays out of this list.
const FORMS: &[FeatureForm] = &[
    entry(crate::play::feature_0007_chat::view::lists::form, None),
    entry(
        crate::play::feature_0008_achievement_notices::view::form,
        None,
    ),
    entry(
        crate::play::feature_0025_appearance::view::memorial::form,
        None,
    ),
    entry(
        crate::play::feature_0039_timed_item::view::form,
        Some(crate::play::feature_0039_timed_item::input::tick),
    ),
    entry(crate::play::feature_0040_guild::view::form, None).with_localized_captions(),
    entry(crate::play::feature_0043_vip::input::account::form, None),
    entry(crate::play::feature_0051_staff::view::form, None),
    entry(crate::play::feature_0053_world_event::view::form, None),
    entry(crate::play::feature_0054_training::view::form, None),
    entry(crate::play::feature_0055_guild_bank::view::form, None),
    entry(crate::play::feature_0059_house_move_out::view::form, None),
    entry(
        crate::play::feature_0080_chat_private_channel::view::form,
        None,
    ),
    entry(crate::play::feature_0086_house_transfer::view::form, None),
    entry(crate::play::feature_0097_character_info::view::form, None),
    FeatureForm::CHARACTER_TITLES,
    entry(crate::play::feature_0099_guildhall::view::form, None),
    entry(crate::play::feature_0103_guild_war::view::form, None).with_localized_captions(),
    entry(
        crate::play::feature_0115_mail::view::form_window,
        Some(crate::play::feature_0115_mail::input::tick),
    ),
    entry(
        crate::play::feature_0117_boss_encounter::view::cooldown_form,
        Some(crate::play::feature_0117_boss_encounter::input::cooldown_tick),
    ),
    entry(crate::play::feature_0147_exiva_settings::view::form, None),
    entry(crate::play::feature_0149_raid_schedule::view::form, None).with_localized_captions(),
    entry(crate::play::feature_0150_house_podium::view::form, None),
    entry(crate::play::feature_0151_daily_boost::view::form, None),
    entry(
        crate::play::feature_0154_store::view::premium_game::premium_form,
        None,
    ),
    entry(crate::play::feature_0165_hireling::view::form, None)
        .suspend_while(|mailbox| mailbox.hireling_picking),
    entry(crate::play::feature_0168_animus_mastery::view::form, None)
        .idle_when(crate::play::feature_0168_animus_mastery::view::idle),
    entry(crate::play::feature_0170_arena::view::form, None),
    entry(crate::play::feature_0179_hotkey_equip::view::form, None),
    entry(
        crate::play::feature_0182_daily_reward::view::returner_form,
        None,
    ),
    entry(
        crate::play::feature_0197_cyclopedia_tracker::view::form,
        None,
    ),
    entry(
        crate::play::feature_0199_cyclopedia_character::view::sanctions::form,
        None,
    ),
    entry(
        crate::play::feature_0207_house_furniture_wrap::view::form,
        None,
    ),
    entry(
        crate::play::feature_0224_boss_rewards::view::form,
        Some(crate::play::feature_0224_boss_rewards::input::tick),
    ),
    entry(crate::play::feature_0225_boss_difficulty::view::form, None),
    entry(crate::play::feature_0240_chat_party_room::view::form, None),
    entry(
        crate::play::feature_0250_hireling_management::view::form,
        None,
    )
    .suspend_while(|mailbox| mailbox.hireling_picking),
    entry(
        crate::play::feature_0259_chat_public_channels::view::form,
        None,
    ),
    entry(
        crate::play::feature_0276_condition_status::protocol::form,
        Some(crate::play::feature_0276_condition_status::protocol::tick),
    ),
    entry(crate::play::feature_0277_rest_status::protocol::form, None),
    entry(
        crate::play::feature_0278_battle_instinct_status::protocol::form,
        None,
    ),
    entry(
        crate::play::feature_0280_party_effects::protocol::form,
        None,
    ),
    entry(crate::play::feature_0290_cast_control::view::form, None),
    entry(crate::play::feature_0291_cast_chat::view::form, None),
    entry(
        crate::play::feature_0381_potion_durations::protocol::form,
        None,
    ),
    entry(
        crate::play::feature_0384_mechanics_status::protocol::form,
        Some(crate::play::feature_0384_mechanics_status::protocol::tick),
    ),
    entry(
        crate::play::feature_0445_house_furniture_rotation::view::form,
        None,
    ),
    entry(
        crate::play::feature_local_account_achievements::view::form,
        Some(crate::play::feature_local_account_achievements::view::tick),
    )
    .with_localized_captions()
    .idle_when(crate::play::feature_local_account_achievements::view::idle),
];

impl FeatureForm {
    const fn with_localized_captions(mut self) -> Self {
        self.localized_captions = true;
        self
    }

    const fn suspend_while(mut self, predicate: fn(&Mailbox) -> bool) -> Self {
        self.suspend = Some(predicate);
        self
    }

    const fn idle_when(mut self, idle: Idle) -> Self {
        self.idle = Some(idle);
        self
    }

    fn is_suspended(self, mailbox: &Mailbox) -> bool {
        self.suspend.is_some_and(|predicate| predicate(mailbox))
    }

    pub const CHARACTER_TITLES: Self = entry(
        crate::play::feature_0097_character_info::view::titles_form,
        None,
    );
    pub const COOLDOWN_TRACKER_TITLE: &str = "Boss cooldown tracker";

    /// Every form the generic window presents.
    #[must_use]
    pub fn all() -> &'static [FeatureForm] {
        FORMS
    }
    /// The form a toolbar entry opens, by the entry's id.
    #[cfg(bevy_shell)]
    pub fn of_button(id: &str) -> Option<Self> {
        use crate::play as p;
        let build: fn(&PlayLink) -> Form = match id {
            "achievements" => p::feature_local_account_achievements::view::form,
            "animus" => p::feature_0168_animus_mastery::view::form,
            "arenas" => p::feature_0170_arena::view::form,
            "battle_instinct" => p::feature_0278_battle_instinct_status::protocol::form,
            "boss_cooldowns" => p::feature_0117_boss_encounter::view::cooldown_form,
            "boss_rewards" => p::feature_0224_boss_rewards::view::form,
            "cast_chat" => p::feature_0291_cast_chat::view::form,
            "cast_control" => p::feature_0290_cast_control::view::form,
            "character_effects" => p::feature_0384_mechanics_status::protocol::form,
            "character_info" => p::feature_0097_character_info::view::form,
            "conditions" => p::feature_0276_condition_status::protocol::form,
            "daily_boost" => p::feature_0151_daily_boost::view::form,
            "exiva" => p::feature_0147_exiva_settings::view::form,
            "guild" => p::feature_0040_guild::view::form,
            "guild_bank" => p::feature_0055_guild_bank::view::form,
            "guild_wars" => p::feature_0103_guild_war::view::form,
            "guildhall" => p::feature_0099_guildhall::view::form,
            "hireling" => p::feature_0165_hireling::view::form,
            "house_move_out" => p::feature_0059_house_move_out::view::form,
            "house_podium" => p::feature_0150_house_podium::view::form,
            "house_transfer" => p::feature_0086_house_transfer::view::form,
            "item_hotkeys" => p::feature_0179_hotkey_equip::view::form,
            "memorial" => p::feature_0025_appearance::view::memorial::form,
            "party_effects" => p::feature_0280_party_effects::protocol::form,
            "potions" => p::feature_0381_potion_durations::protocol::form,
            "premium" => p::feature_0154_store::view::premium_game::premium_form,
            "private" => p::feature_0080_chat_private_channel::view::form,
            "raids" => p::feature_0149_raid_schedule::view::form,
            "rest" => p::feature_0277_rest_status::protocol::form,
            "returner" => p::feature_0182_daily_reward::view::returner_form,
            "sanctions" => p::feature_0199_cyclopedia_character::view::sanctions::form,
            "tibia.friends" => p::feature_0043_vip::input::account::form,
            "world_events" => p::feature_0053_world_event::view::form,
            _ => return None,
        };
        Some(entry(build, None))
    }
    /// The window title the form was registered with.
    #[must_use]
    pub fn title(&self, link: &PlayLink) -> &'static str {
        (self.build)(link).title
    }
}

impl PlayLink {
    /// The form's current presentation, read under the mailbox lock and released at once.
    #[must_use]
    pub fn feature_form_view(&self, form: FeatureForm) -> FormView {
        let built = (form.build)(self);
        let mailbox = lock(&self.mailbox);
        let (open, pending, fields, text) = (built.snapshot)(&mailbox);
        let suspended = open && form.is_suspended(&mailbox);
        let idle = form
            .idle
            .filter(|_| open)
            .map_or_else(Vec::new, |idle| idle(&mailbox));
        #[cfg(bevy_shell)]
        let cooldown_cursor = if open && built.title == FeatureForm::COOLDOWN_TRACKER_TITLE {
            crate::play::feature_0117_boss_encounter::input::cooldown_cursor(
                &mailbox.boss_encounter,
            )
            .map(str::to_owned)
        } else {
            None
        };
        FormView {
            title: built.title,
            labels: built.labels,
            buttons: built.buttons,
            open: open && !suspended,
            suspended,
            localized_captions: form.localized_captions
                && (built.title != crate::play::feature_0149_raid_schedule::view::TITLE
                    || mailbox.properties.raid_schedule.announcements.is_some()),
            pending,
            idle,
            fields,
            text,
            #[cfg(bevy_shell)]
            cooldown_cursor,
        }
    }

    /// Runs the feature's per-frame upkeep while its form is open.
    pub fn feature_form_tick(&self, form: FeatureForm) {
        let Some(tick) = form.tick else {
            return;
        };
        let built = (form.build)(self);
        let mut mailbox = lock(&self.mailbox);
        if !form.is_suspended(&mailbox) && (built.snapshot)(&mailbox).0 {
            tick(&mut mailbox, &self.commands);
        }
    }

    /// Submits one button with the field values; refused while the form waits for the server.
    pub fn feature_form_submit(&self, form: FeatureForm, action: usize, values: Vec<String>) {
        self.submit_form(form, action, values, false);
    }

    #[cfg(bevy_shell)]
    pub fn embedded_titles_submit(&self, action: usize, values: Vec<String>) {
        self.submit_form(FeatureForm::CHARACTER_TITLES, action, values, true);
    }

    fn submit_form(&self, form: FeatureForm, action: usize, values: Vec<String>, embedded: bool) {
        let built = (form.build)(self);
        if action >= built.buttons.len() {
            return;
        }
        let mut mailbox = lock(&self.mailbox);
        let (open, pending, _, _) = (built.snapshot)(&mailbox);
        if pending || form.is_suspended(&mailbox) || (!open && !embedded) {
            return;
        }
        (built.submit)(&mut mailbox, &self.commands, action, values);
    }

    /// Closes the form window; the feature's session state stays.
    pub fn feature_form_close(&self, form: FeatureForm) {
        let built = (form.build)(self);
        (built.set_open)(&mut lock(&self.mailbox), false);
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl PlayLink {
    /// Opens the form as its own key or opener does, without a request to the server.
    pub fn bevy_feature_form_open(&self, form: FeatureForm) {
        let built = (form.build)(self);
        let mut mailbox = lock(&self.mailbox);
        // The Exiva buttons wait for the session's capability.
        mailbox.exiva.selected = true;
        (built.set_open)(&mut mailbox, true);
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl crate::play::Outbox {
    /// Admits the capabilities the generic form window tests drive; no server reply is made up.
    pub fn bevy_feature_forms_selected(&self) {
        let mut mailbox = lock(&self.0);
        mailbox.boss_rewards.selected = true;
        mailbox.chat_party_room.selected = true;
        mailbox.party_effects.selected = true;
    }

    /// Selects the capabilities of the forms the intent-mapping tests drive.
    pub fn bevy_feature_form_capabilities(&self) {
        self.achievements_initialize();
        self.arena_initialize(true);
        self.boss_difficulty_initialize(true, false);
        self.chat_public_initialize(true, None);
        self.exiva_initialize(true);
        self.guild_initialize(true);
        self.hireling_initialize(true);
        self.hireling_management_initialize(true);
        self.hotkey_equip_initialize(true);
        self.hotkey_equip_items(vec![3031, 3035]);
        let mut mailbox = lock(&self.0);
        mailbox.properties.house_podium.selected = true;
        mailbox.chat_private.selected = true;
        mailbox.chat.selected = true;
    }

    /// The player holds an open invitation of this guild.
    pub fn bevy_guild_invitation(&self, guild: [u8; 16], name: &str) {
        let invitation = oteryn_client_ui::guild::guild::GuildInvitation {
            guild,
            name: name.into(),
            expires_at_unix_ms: 1,
        };
        lock(&self.0).guild.invitations.push(invitation);
    }

    /// Admits capability 87 with the server's confirmed modes and combat state.
    pub fn bevy_pvp_expert_confirmed(
        &self,
        modes: oteryn_client_runtime::pvp_expert::ExpertFightModes,
    ) {
        let mut mailbox = lock(&self.0);
        mailbox.properties.pvp_expert.selected = true;
        mailbox.properties.pvp_expert.confirmed = Some(modes);
        mailbox.battle.combat = Some(oteryn_session::ActorCombatState {
            target: None,
            modes: modes.modes,
            in_fight: false,
        });
    }

    /// Admits capability 54, the training window.
    pub fn bevy_training_selected(&self) {
        lock(&self.0).properties.training.selected = true;
    }

    /// Answers the public-channel, boss-difficulty and store requests in flight.
    pub fn bevy_feature_forms_answered(&self) {
        let mut mailbox = lock(&self.0);
        mailbox.chat_public.pending = false;
        mailbox.boss_difficulty.pending = false;
        mailbox.store.pending = false;
        mailbox.store.confirmed_purchase = None;
    }

    pub fn bevy_boss_difficulty_result(&self, result: &oteryn_session::GatedCommandResult) {
        self.boss_difficulty_result(result);
    }

    /// The private-channel list the server reports: own channel `own`, an invitation to `invited`.
    pub fn bevy_private_channels_listed(&self, own: u16, invited: u16) {
        let mut mailbox = lock(&self.0);
        let panel = &mut mailbox.chat_private;
        panel.list = Some(oteryn_session::ChatChannelList {
            own_channel: Some(own),
            invited: vec![oteryn_session::InvitedChannel {
                channel_id: invited,
                owner_name: "Friend".into(),
            }],
            ..Default::default()
        });
        panel.pending = false;
        panel.pending_intent = None;
    }

    /// The private-channel request in flight is answered.
    pub fn bevy_private_channels_answered(&self) {
        let mut mailbox = lock(&self.0);
        mailbox.chat_private.pending = false;
        mailbox.chat_private.pending_intent = None;
    }

    /// The guild the server reports: own guild `[1; 16]`, members A and B, an invitation to C.
    pub fn bevy_guild_listed(&self) {
        use oteryn_client_ui::guild::guild;
        let mut mailbox = lock(&self.0);
        let panel = &mut mailbox.guild;
        panel.pending = false;
        panel.by_name = true;
        panel.own = Some(guild::GuildSummary {
            guild: [1; 16],
            name: "Own".into(),
            state: 1,
            revision: 3,
            own_rank: 1,
            title: String::new(),
            message: String::new(),
            ranks: vec!["Leader".into(), "Member".into()],
        });
        for (character, name) in [([2; 16], "A"), ([3; 16], "B")] {
            panel.roster.push(guild::GuildMember {
                character,
                name: name.into(),
                level: 2,
                title: String::new(),
                channel: None,
            });
        }
        panel.invitations.push(guild::GuildInvitation {
            guild: [4; 16],
            name: "C".into(),
            expires_at_unix_ms: 10,
        });
    }

    /// Answers the guild request in flight.
    pub fn bevy_guild_answered(&self) {
        lock(&self.0).guild.pending = false;
    }

    /// Answers the arena request in flight.
    pub fn bevy_arena_answered(&self) {
        lock(&self.0).arena.pending = None;
    }

    /// Delivers an Exiva reply through the session's result route.
    pub fn bevy_exiva_result(&self, result: &oteryn_session::GatedCommandResult) {
        self.exiva_result(result);
    }

    /// Delivers an account-achievements page through the session's result route.
    pub fn bevy_achievements_result(
        &self,
        commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
        response: &oteryn_client_runtime::account_achievements::Response,
    ) {
        self.achievements_result(commands, response);
    }

    /// The owned hireling's identity the configuration tests seed: a UUIDv7 of ones.
    pub const BEVY_HIRELING: [u8; 16] = [1, 1, 1, 1, 1, 1, 0x70, 1, 0x80, 1, 1, 1, 1, 1, 1, 1];

    /// One owned hireling named Alice and the six configuration offers priced.
    pub fn bevy_hireling_configuration_priced(&self) {
        use oteryn_client_runtime::cui3::store;
        let mut mailbox = lock(&self.0);
        mailbox.hireling_management.pending = None;
        mailbox.hireling_management.entries.push(
            oteryn_client_ui::hireling_management::wire::Entry {
                hireling: Self::BEVY_HIRELING,
                name: "Alice".into(),
                sex: 2,
                look_type: 1107,
                colors: [1, 2, 3, 4],
                skills: 0,
                outfits: 0,
                position: None,
            },
        );
        mailbox.store.selected = true;
        mailbox.store.catalogue_category = "houses.hirelings".into();
        let offers = ["25438", "25437", "1001", "1002", "1003", "1004"]
            .map(|key| store::StoreOffer {
                offer_key: format!("store:hireling:{key}"),
                title: key.into(),
                price: 5,
                currency: "coins".into(),
            })
            .to_vec();
        mailbox.store.catalogue = Some(store::StoreCataloguePage {
            catalog_revision: "r1".into(),
            total_coins: 100,
            transferable_coins: 100,
            next_page_cursor: String::new(),
            offers,
        });
    }
}
