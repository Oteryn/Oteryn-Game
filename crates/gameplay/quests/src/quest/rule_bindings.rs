//! Bindings used in public constants, patterns and fixed-size arrays must be
//! available at compile time. Accept only flat JSON objects in declaration
//! order, with nonempty unescaped strings and unsigned decimal integers.
//! Consuming each field exactly once also rejects unknown and duplicate keys.

use oteryn_gameplay_domain::domain::const_json::ConstJson as Input;
type Text = &'static str;

macro_rules! value {
    ($input:ident, Text) => {
        $input.nonempty_text()
    };
    ($input:ident, $ty:ident) => {{
        let number = $input.u64();
        assert!(number <= <$ty>::MAX as u64, "binding out of range");
        number as $ty
    }};
}

macro_rules! bindings {
    ($name:ident, $data:ident, $file:literal, $first:ident: $type:ident, $($field:ident: $ty:ident),+ $(,)?) => {
        #[cfg_attr(test, derive(serde::Serialize))]
        pub(super) struct $name {
            pub $first: $type,
            $(pub $field: $ty,)+
        }
        #[cfg(test)]
        impl $name {
            fn verify(&self) -> Result<(), serde_json::Error> {
                let json: serde_json::Value = serde_json::from_str(include_str!(concat!("../../../../../content/quests/", $file)))?;
                assert_eq!(serde_json::to_value(self)?, json);
                let mut keys = std::collections::BTreeSet::new();
                for value in json.as_object().into_iter().flat_map(|fields| fields.values()).filter_map(serde_json::Value::as_str) {
                    assert!(keys.insert(value), "duplicate binding {value}");
                }
                Ok(())
            }
        }
        pub(super) const $data: $name = {
            let mut input = Input::new(include_str!(concat!("../../../../../content/quests/", $file)));
            input.token(b'{');
            input.field(stringify!($first));
            let row = $name {
                $first: value!(input, $type),
                $($field: {
                    input.token(b',');
                    input.field(stringify!($field));
                    value!(input, $ty)
                },)+
            };
            input.token(b'}');
            input.finish();
            row
        };
    };
}

bindings!(
    WorldBindings, WORLD, "world-rule-bindings.json",
    arena_quest: Text,
    arena_complete: Text,
    arena_journal_quest: Text,
    bewitched_quest: Text,
    bewitched_favour: Text,
    bewitched_firewood: Text,
    bewitched_legacy_daily: Text,
    bewitched_source: Text,
    bewitched_spider_fangs: Text,
    bewitched_dry_wood: Text,
    elvenbane_poison: Text,
    elvenbane_cross_poison: Text,
    elvenbane_dragon_floor: Text,
    island_quest: Text,
    island_visited: Text,
    island_enter: Text,
    spike_prefix: Text,
    grant_base: Text,
    grant_addon_one: Text,
    grant_addon_two: Text,
    warlord_base: Text,
    warlord_cape: Text,
    warlord_shield: Text,
    greenhorn: Text,
    scrapper: Text,
    warlord: Text,
    prerequisite: Text,
    stage_prefix: Text,
    rank: u8,
    entry_goal: i64,
    circuit_goal: i64,
    trophy_goal: i64,
    trophy_prefix: Text,
    trophy_slot: u8,
    fangs_collection: Text,
    wood_collection: Text,
    offer_prefix: Text,
    track_prefix: Text,
    mushroom: Text,
    undercover: Text,
);

bindings!(
    NpcBindings, NPC_RULES, "npc-rule-bindings.json",
    start: Text,
    kilmaresh: Text,
    beregar: Text,
    tereban: Text,
    father: Text,
    travel: Text,
    investigation: Text,
    recovering: Text,
    moe: Text,
    moe_timer: Text,
    albinius_program: Text,
    albinius_quest: Text,
    albinius: Text,
    gerimor_program: Text,
    gerimor_quest: Text,
    gerimor: Text,
    gnomus_program: Text,
    gnomus_quest: Text,
    gnomus_source: Text,
    gnomus: Text,
    klom: Text,
    subterranean: Text,
    henricus_program: Text,
    henricus_quest: Text,
    henricus: Text,
    oldrak_program: Text,
    oldrak_quest: Text,
    oldrak: Text,
    hidden_program: Text,
    hidden_quest: Text,
    hidden_rescue_mission: Text,
    annual_autumn_vintage: Text,
    emilie: Text,
    winterberry_bunch: Text,
    emilie_needs_berries: Text,
    pemaret: Text,
    marlin: Text,
    bigfoot: Text,
    gnomeral: Text,
    matchmaker_accept: Text,
    commander: Text,
    eshaya: Text,
    noodles: Text,
    olrik_roll: Text,
    olrik: Text,
    gnomally: Text,
    token: Text,
    matchmaker: Text,
    wager: u64,
    crystals: u8,
    first_crystal: u16,
    notes: u8,
    tones: i64,
    melody: Text,
    renown_prefix: Text,
    completion_prefix: Text,
    authored: Text,
    quest_prefix: Text,
    rank: Text,
    line: Text,
    quoted: i32,
    max_payable: i32,
    relations: i32,
    ask: i32,
    per_token: i64,
    initial_rank: i64,
);

bindings!(
    KillBindings, KILLS, "kill-rule-bindings.json",
    organisms: Text,
    prefix: Text,
    selected: Text,
    first_dragon: Text,
    explore: Text,
    kill: Text,
    completion: Text,
    explorations: i64,
    kills: i64,
    completed: i64,
    fugue_from: i64,
    fugue_to: i64,
    spawn_reset: i64,
    hunt_gate_max: i64,
    mission: Text,
    spawned: Text,
    dream_courts: Text,
    goal_prefix: Text,
    grave_nictros: Text,
    ferumbras: Text,
    grave_prefix: Text,
    smith: Text,
    treasure: Text,
    grave: Text,
    forgotten: Text,
    lloyd: Text,
    entry: Text,
    boss: Text,
    lloyd_radius: u16,
    ferumbras_required: u16,
);

bindings!(
    RewardBindings, REWARDS, "reward-rule-bindings.json",
    quest: Text,
    key: Text,
    red: Text,
    blue: Text,
    opening: Text,
    letter: Text,
    trout: Text,
    perch: Text,
    first: u16,
    contribution: Text,
    npc: Text,
    historical: Text,
    template: Text,
    trout_name: Text,
    perch_name: Text,
    feeding_reply: Text,
    final_reply: Text,
    final_prefix: Text,
    stack_prefix: Text,
    stack_max: u16,
    inventory_max: u32,
    tides: Text,
    chart: Text,
    min_x: i32,
    max_x: i32,
    min_y: i32,
    max_y: i32,
    near: u16,
    very_far_squared: u32,
    far_squared: u32,
);

bindings!(
    GrizzlyBindings, GRIZZLY, "grizzly-rule-bindings.json",
    quest: Text,
    npc: Text,
    transition_prefix: Text,
    quest_storage_base: u32,
    points_storage: u32,
    kills_storage_base: u32,
    repeat_storage_base: u32,
    kill_counter_base: u32,
    join_storage: u32,
    boss_points_storage: u32,
    quest_log_storage: u32,
    promotion_storage: u32,
    active_task_limit: usize,
    boss_room_seconds: u64,
    storage_prefix: Text,
    task_count: u8,
    boss_count: usize,
    regional_prefix: Text,
    max_phase: i64,
    max_count: i64,
    boss_reported: i64,
    rank_2: i64,
    rank_3: i64,
    rank_4: i64,
    rank_5: i64,
    rank_6: i64,
    phase: Text,
    count: Text,
    reported: Text,
);

#[test]
fn embedded_bindings_agree_with_serde_and_have_unique_keys() -> Result<(), serde_json::Error> {
    WORLD.verify()?;
    GRIZZLY.verify()?;
    REWARDS.verify()?;
    KILLS.verify()?;
    NPC_RULES.verify()?;
    Ok(())
}
