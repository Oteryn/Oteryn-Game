use super::*;

#[path = "../../../build_npc_programs.rs"]
mod build_npc_programs;

#[test]
fn every_registered_source_program_passes_the_closed_schema() -> Result<(), NpcRuleError> {
    NpcRuleCatalog::load_embedded().map(|_| ())
}

#[test]
fn crystal_msg_contains_rejects_any_word_prefixed_occurrence() -> Result<(), NpcRuleError> {
    assert!(keyword::matches(
        "yes please",
        "yes",
        NpcKeywordMode::MsgContains
    )?);
    assert!(!keyword::matches(
        "eyes yes",
        "yes",
        NpcKeywordMode::MsgContains
    )?);
    assert!(keyword::matches(
        "password",
        "password*",
        NpcKeywordMode::MsgContains
    )?);
    assert!(keyword::matches(
        "passwor",
        "password*",
        NpcKeywordMode::MsgContains
    )?);
    assert!(!keyword::matches(
        "xpassword password",
        "password*",
        NpcKeywordMode::MsgContains
    )?);
    assert!(keyword::matches(
        "_yes",
        "yes",
        NpcKeywordMode::MsgContains
    )?);
    assert!(!keyword::matches("yes!", "yes", NpcKeywordMode::Exact)?);
    assert!(keyword::matches("YES", "yes", NpcKeywordMode::Exact)?);
    Ok(())
}

#[test]
fn hero_greeting_plans_the_source_access_write() -> Result<(), NpcRuleError> {
    let catalogue =
        NpcRuleCatalog::from_json_documents(&[include_str!("test-fixtures/hero_greeting.json")])?;
    let inventory = NpcInventorySnapshot::default();
    let tracks = BTreeMap::new();
    let outfits = BTreeMap::new();
    let input = NpcRuleInput {
        npc: "oteryn:npc.strange_pipe",
        trigger: NpcRuleTrigger::Greet,
        message: "hi",
        player_name: None,
        topic: 0,
        tracks: &tracks,
        inventory: &inventory,
        now_epoch_seconds: 1_700_000_000,
        calendar_month: 11,
        premium_current: false,
        level: 100,
        vocation: "oteryn:vocation.knight",
        sex: 0,
        outfits: &outfits,
    };
    let plan = catalogue
        .plan(&input)?
        .ok_or_else(|| NpcRuleError::Invalid("missing greeting plan".into()))?;
    assert_eq!(plan.track_changes.len(), 1);
    assert_eq!(plan.track_changes[0].before, -1);
    assert_eq!(plan.track_changes[0].after, 1);
    assert!(plan.reply.is_empty());
    assert!(tracks.is_empty());
    Ok(())
}

#[test]
fn lai_gives_read_only_hints_for_each_fragment_and_the_finished_statue() -> Result<(), NpcRuleError>
{
    let catalogue = NpcRuleCatalog::runtime()?;
    let mut facts = Facts::empty();
    let track = "oteryn:quest-progress/chosen/mystery-of-the-valley/stage";
    for (stage, hint) in [
        (1, "ice and snow"),
        (2, "Bamboo"),
        (3, "large river"),
        (4, "Kha'zeel"),
        (5, "Kha'zeel"),
        (6, "reconstructed"),
    ] {
        facts.tracks.insert(track.into(), stage);
        let mut input = facts.input("oteryn:npc.lai", "fragment of a statue", 0);
        input.premium_current = true;
        let plan = catalogue
            .plan_storage(&input)?
            .ok_or_else(|| NpcRuleError::Invalid(format!("missing Lai hint at stage {stage}")))?;
        assert!(
            plan.reply.iter().any(|line| line.contains(hint)),
            "{stage}: {:?}",
            plan.reply
        );
        assert!(plan.track_changes.is_empty());
        assert!(plan.effects.is_empty());
    }
    Ok(())
}

struct Facts {
    tracks: BTreeMap<String, i64>,
    inventory: NpcInventorySnapshot,
    outfits: BTreeMap<u16, u8>,
}

#[test]
fn inventory_planner_refuses_value_only_rules_and_unowned_character_guards()
-> Result<(), NpcRuleError> {
    let fixture = include_str!("test-fixtures/hero_greeting.json");
    for value_only in [true, false] {
        let mut document: serde_json::Value =
            serde_json::from_str(fixture).map_err(|error| NpcRuleError::Json(error.to_string()))?;
        if value_only {
            document["rules"][0]["effects"] = serde_json::json!([
                {"kind": "give_item", "item": "oteryn:item.tibia.i3031", "count": 1}
            ]);
        } else {
            document["rules"][0]["guards"] = serde_json::json!([
                {"kind": "level", "op": "ge", "value": 0}
            ]);
        }
        let encoded = serde_json::to_string(&document)
            .map_err(|error| NpcRuleError::Json(error.to_string()))?;
        let catalogue = NpcRuleCatalog::from_json_documents(&[&encoded])?;
        let facts = Facts::empty();
        let mut input = facts.input("oteryn:npc.strange_pipe", "hi", 0);
        input.trigger = NpcRuleTrigger::Greet;
        assert!(matches!(
            catalogue.plan_inventory(&input),
            Err(NpcRuleError::MissingNativeResolution(_))
        ));
    }
    Ok(())
}
impl Facts {
    fn empty() -> Self {
        Self {
            tracks: BTreeMap::new(),
            inventory: NpcInventorySnapshot::default(),
            outfits: BTreeMap::new(),
        }
    }
    fn input<'a>(&'a self, npc: &'a str, message: &'a str, topic: i32) -> NpcRuleInput<'a> {
        NpcRuleInput {
            npc,
            trigger: NpcRuleTrigger::Say,
            message,
            player_name: None,
            topic,
            tracks: &self.tracks,
            inventory: &self.inventory,
            now_epoch_seconds: 1_700_000_000,
            calendar_month: 11,
            premium_current: false,
            level: 100,
            vocation: "oteryn:vocation.knight",
            sex: 0,
            outfits: &self.outfits,
        }
    }
}

fn fixture_rule(key: &str, effects: serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "key": format!("oteryn:quest-npc/test/{key}"),
        "quest":"oteryn:quest.test_npc", "npc":"oteryn:npc.test", "trigger":"say",
        "keywords":["mission"], "guards":[], "reply":["Source reply."], "effects":effects,
        "sources":[format!("{SOURCE_PIN}data/npclib/npc.lua:13")]
    })
}

#[test]
fn kilmaresh_investigation_handoff_requires_the_looted_ring() -> Result<(), NpcRuleError> {
    const RING: &str = "oteryn:item.tibia.i31263";
    const INVESTIGATING: &str =
        "oteryn:quest-progress/crystalserver/kilmaresh/second/investigating";
    const RECOVERING: &str = "oteryn:quest-progress/crystalserver/kilmaresh/third/recovering";
    let native = super::super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| NpcRuleError::Invalid(format!("{error:?}")))?;
    let runtime = NpcRuleCatalog::runtime()?;
    let admitted = |npc| {
        runtime
            .admitted_for_npc(npc, native.catalogue())?
            .ok_or_else(|| NpcRuleError::Invalid(format!("Kilmaresh NPC admission {npc}")))
    };
    let eshaya = admitted("oteryn:npc.eshaya")?;
    let npc = "oteryn:npc.ambassador_of_rathleton";
    let ambassador = admitted(npc)?;
    let mut facts = Facts::empty();
    facts.tracks.insert(INVESTIGATING.into(), 5);
    let directions = eshaya
        .plan_storage(&facts.input("oteryn:npc.eshaya", "mission", 0))?
        .ok_or_else(|| NpcRuleError::Invalid("Kilmaresh boss directions".into()))?;
    assert!(
        directions
            .track_changes
            .iter()
            .any(|change| change.key == RECOVERING && change.after == 1)
    );
    facts.tracks.insert(RECOVERING.into(), 2);
    assert!(
        ambassador
            .plan_item_exchange(&facts.input(npc, "present", 0))?
            .is_none()
    );
    facts.inventory.items.insert(
        NpcItemKey {
            item: RING.into(),
            subtype: None,
        },
        1,
    );
    facts.tracks.insert(RECOVERING.into(), 1);
    let shown = eshaya
        .plan_item_exchange(&facts.input("oteryn:npc.eshaya", "ring", 0))?
        .ok_or_else(|| NpcRuleError::Invalid("Kilmaresh ring inspection".into()))?;
    assert!(
        shown
            .track_changes
            .iter()
            .any(|change| change.key == RECOVERING && change.after == 2)
    );
    assert_eq!(shown.inventory_before, shown.inventory_after);
    facts.tracks.insert(RECOVERING.into(), 2);
    let gift = ambassador
        .plan_item_exchange(&facts.input(npc, "present", 0))?
        .ok_or_else(|| NpcRuleError::Invalid("Kilmaresh ring hand-in".into()))?;
    assert!(
        gift.track_changes
            .iter()
            .any(|change| change.key == RECOVERING && change.after == 3)
    );
    assert!(gift.effects.iter().any(|effect| matches!(effect,
        NpcRuleEffect::TakeItem { item, count: 1, .. } if item == RING)));
    facts.tracks.insert(RECOVERING.into(), 3);
    assert!(
        ambassador
            .plan_item_exchange(&facts.input(npc, "present", 0))?
            .is_none()
    );
    Ok(())
}

fn fixture_document(rules: Vec<serde_json::Value>) -> serde_json::Value {
    serde_json::json!({
        "schema":1, "quest":"oteryn:quest.test_npc",
        "tracks":[{"key":"oteryn:quest-progress/test/value", "quest":"oteryn:quest.test_npc",
          "initial":-1, "min":-1, "max":2147483647,
          "sources":[format!("{SOURCE_PIN}data/npclib/npc.lua:13")]}],
        "rules":rules
    })
}

fn fixture_catalog(document: &serde_json::Value) -> Result<NpcRuleCatalog, NpcRuleError> {
    let text =
        serde_json::to_string(document).map_err(|error| NpcRuleError::Json(error.to_string()))?;
    NpcRuleCatalog::from_json_documents(&[&text])
}

/// A talk reads custody or outfits only for a word that a rule using them can answer.
#[test]
fn a_word_reads_only_what_its_own_rules_use() -> Result<(), NpcRuleError> {
    const NPC: &str = "oteryn:npc.test";
    let topic = serde_json::json!([{"kind":"set_topic","value":2}]);
    let mut plain = fixture_rule("plain", topic.clone());
    plain["keywords"] = serde_json::json!(["story"]);
    plain["guards"] = serde_json::json!([
        {"kind":"storage","track":"oteryn:quest-progress/test/value","op":"eq","value":3}
    ]);
    let mut custody = fixture_rule("custody", topic.clone());
    custody["exclude_keywords"] = serde_json::json!(["later"]);
    custody["guards"] = serde_json::json!([
        {"kind":"item","item":"oteryn:item.tibia.i140","count":1}
    ]);
    let mut outfit = fixture_rule("outfit", topic);
    outfit["keywords"] = serde_json::json!(["addon"]);
    outfit["guards"] = serde_json::json!([{"kind":"outfit","look_type":128,"addon":0}]);
    let catalog = fixture_catalog(&fixture_document(vec![plain, custody, outfit]))?;

    for (word, reads_custody, reads_appearance) in [
        ("story", false, false),
        ("nonsense", false, false),
        ("mission", true, false),
        ("mission later", false, false),
        ("addon", true, true),
    ] {
        assert_eq!(catalog.needs_custody(NPC, word), reads_custody, "{word}");
        assert_eq!(
            catalog.needs_appearance(NPC, word),
            reads_appearance,
            "{word}"
        );
        assert!(!catalog.needs_cyclopedia(NPC, word), "{word}");
    }
    assert!(!catalog.needs_custody("oteryn:npc.other", "mission"));

    // A rule without words answers any word, so it always counts.
    let mut any = fixture_rule("any", serde_json::json!([{"kind":"set_topic","value":2}]));
    any["keywords"] = serde_json::json!([]);
    any["any_message"] = serde_json::json!(true);
    any["guards"] = serde_json::json!([{"kind":"item","item":"oteryn:item.tibia.i140","count":1}]);
    let catalog = fixture_catalog(&fixture_document(vec![any]))?;
    assert!(catalog.needs_custody(NPC, "nonsense"));
    Ok(())
}

#[test]
fn m04_explicit_terminal_npc_rule_is_admitted() -> Result<(), NpcRuleError> {
    let mut terminal = fixture_rule(
        "terminal",
        serde_json::json!([
            {"kind":"set","track":"oteryn:quest-progress/test/value","value":1}
        ]),
    );
    terminal["completes"] = serde_json::json!(true);
    let catalog = fixture_catalog(&fixture_document(vec![terminal]))?;
    let facts = Facts::empty();
    let plan = catalog
        .plan_storage(&facts.input("oteryn:npc.test", "mission", 0))?
        .ok_or_else(|| NpcRuleError::Invalid("terminal plan".into()))?;
    assert!(plan.completes);
    let plain = fixture_catalog(&fixture_document(vec![fixture_rule(
        "plain",
        serde_json::json!([
            {"kind":"set","track":"oteryn:quest-progress/test/value","value":1}
        ]),
    )]))?;
    assert!(
        !plain
            .plan_storage(&facts.input("oteryn:npc.test", "mission", 0))?
            .ok_or_else(|| NpcRuleError::Invalid("plain plan".into()))?
            .completes
    );
    Ok(())
}

#[test]
fn continuation_reads_staged_tracks_topics_and_items() -> Result<(), NpcRuleError> {
    let mut first = fixture_rule(
        "first",
        serde_json::json!([
            {"kind":"set","track":"oteryn:quest-progress/test/value","value":3},
            {"kind":"set_topic","value":2},
            {"kind":"give_item","item":"oteryn:item.tibia.i140","count":1}
        ]),
    );
    first["continue_matching"] = true.into();
    let mut second = fixture_rule(
        "second",
        serde_json::json!([
            {"kind":"add","track":"oteryn:quest-progress/test/value","value":1},
            {"kind":"take_item","item":"oteryn:item.tibia.i140","count":1}
        ]),
    );
    second["topics"] = serde_json::json!([2]);
    second["guards"] = serde_json::json!([
        {"kind":"storage","track":"oteryn:quest-progress/test/value","op":"eq","value":3},
        {"kind":"item","item":"oteryn:item.tibia.i140","count":1}
    ]);
    let catalog = fixture_catalog(&fixture_document(vec![first, second]))?;
    let facts = Facts::empty();
    let plan = catalog
        .plan(&facts.input("oteryn:npc.test", "mission", 0))?
        .ok_or_else(|| NpcRuleError::Invalid("missing continued plan".into()))?;
    assert_eq!(plan.selected_rule_keys.len(), 2);
    assert_eq!(
        plan.track_changes,
        vec![NpcTrackChange {
            key: "oteryn:quest-progress/test/value".into(),
            before: -1,
            after: 4,
        }]
    );
    assert_eq!(plan.next_topic, 2);
    assert!(plan.inventory_after.items.values().all(|count| *count == 0));
    assert_eq!(
        plan.observed_tracks.get("oteryn:quest-progress/test/value"),
        Some(&-1)
    );
    assert!(facts.tracks.is_empty());
    assert!(facts.inventory.items.is_empty());
    Ok(())
}

#[test]
fn a_missing_item_answers_with_the_refusal_line_and_changes_nothing() -> Result<(), NpcRuleError> {
    let mut rule = fixture_rule(
        "refusal",
        serde_json::json!([
            {"kind":"set","track":"oteryn:quest-progress/test/value","value":1},
            {"kind":"take_item","item":"oteryn:item.tibia.i140","count":2},
            {"kind":"set_topic","value":4}
        ]),
    );
    rule["inventory_failure_reply"] = serde_json::json!(["Come back with it."]);
    let catalog = fixture_catalog(&fixture_document(vec![rule]))?;
    let facts = Facts::empty();
    let plan = catalog
        .plan(&facts.input("oteryn:npc.test", "mission", 3))?
        .ok_or_else(|| NpcRuleError::Invalid("no refusal".into()))?;
    assert_eq!(plan.reply, ["Come back with it."]);
    assert_eq!(plan.next_topic, 0);
    assert!(plan.effects.is_empty() && plan.track_changes.is_empty() && !plan.completes);
    assert_eq!(plan.inventory_before, plan.inventory_after);
    Ok(())
}

#[test]
fn failed_later_consumption_produces_no_partial_plan() -> Result<(), NpcRuleError> {
    let rule = fixture_rule(
        "failure",
        serde_json::json!([
            {"kind":"set","track":"oteryn:quest-progress/test/value","value":1},
            {"kind":"take_item","item":"oteryn:item.tibia.i140","count":2}
        ]),
    );
    let catalog = fixture_catalog(&fixture_document(vec![rule]))?;
    let facts = Facts::empty();
    assert!(matches!(
        catalog.plan(&facts.input("oteryn:npc.test", "mission", 0)),
        Err(NpcRuleError::MissingItems(_))
    ));
    assert!(facts.tracks.is_empty());
    assert!(facts.inventory.items.is_empty());
    Ok(())
}

#[test]
fn ignored_remove_item_result_preserves_the_source_reward() -> Result<(), NpcRuleError> {
    let rule = fixture_rule(
        "optional",
        serde_json::json!([
            {"kind":"take_item","item":"oteryn:item.tibia.i140","count":1,"optional":true},
            {"kind":"give_item","item":"oteryn:item.tibia.i141","count":1},
            {"kind":"set","track":"oteryn:quest-progress/test/value","value":1}
        ]),
    );
    let catalog = fixture_catalog(&fixture_document(vec![rule]))?;
    let facts = Facts::empty();
    let plan = catalog
        .plan(&facts.input("oteryn:npc.test", "mission", 0))?
        .ok_or_else(|| NpcRuleError::Invalid("missing optional-removal plan".into()))?;
    assert_eq!(plan.effects.len(), 2);
    assert_eq!(
        plan.inventory_after.items.get(&NpcItemKey {
            item: "oteryn:item.tibia.i141".into(),
            subtype: None
        }),
        Some(&1)
    );
    Ok(())
}

#[test]
fn fluid_consumption_requires_the_exact_subtype() -> Result<(), NpcRuleError> {
    let mut rule = fixture_rule(
        "fluid",
        serde_json::json!([
            {"kind":"take_item","item":"oteryn:item.tibia.i2874","count":1,"subtype":13}
        ]),
    );
    rule["guards"] = serde_json::json!([{"kind":"item","item":"oteryn:item.tibia.i2874","count":1,"subtype":13}]);
    let catalog = fixture_catalog(&fixture_document(vec![rule]))?;
    let mut facts = Facts::empty();
    facts.inventory.items.insert(
        NpcItemKey {
            item: "oteryn:item.tibia.i2874".into(),
            subtype: Some(1),
        },
        5,
    );
    assert!(
        catalog
            .plan(&facts.input("oteryn:npc.test", "mission", 0))?
            .is_none()
    );
    facts.inventory.items.insert(
        NpcItemKey {
            item: "oteryn:item.tibia.i2874".into(),
            subtype: Some(13),
        },
        1,
    );
    let plan = catalog
        .plan(&facts.input("oteryn:npc.test", "mission", 0))?
        .ok_or_else(|| NpcRuleError::Invalid("missing fluid plan".into()))?;
    assert_eq!(
        plan.inventory_after.items.get(&NpcItemKey {
            item: "oteryn:item.tibia.i2874".into(),
            subtype: Some(1)
        }),
        Some(&5)
    );
    assert_eq!(
        plan.inventory_after.items.get(&NpcItemKey {
            item: "oteryn:item.tibia.i2874".into(),
            subtype: Some(13)
        }),
        Some(&0)
    );
    Ok(())
}

#[test]
fn money_bank_consumption_matches_crystal_inventory_first() -> Result<(), NpcRuleError> {
    let rule = fixture_rule(
        "money",
        serde_json::json!([
            {"kind":"take_money","amount":200,"include_bank":true}
        ]),
    );
    let catalog = fixture_catalog(&fixture_document(vec![rule]))?;
    let mut facts = Facts::empty();
    facts.inventory.money = 75;
    facts.inventory.bank = 150;
    let plan = catalog
        .plan(&facts.input("oteryn:npc.test", "mission", 0))?
        .ok_or_else(|| NpcRuleError::Invalid("missing money plan".into()))?;
    assert_eq!(plan.inventory_after.money, 0);
    assert_eq!(plan.inventory_after.bank, 25);
    assert_eq!(facts.inventory.money, 75);
    assert_eq!(facts.inventory.bank, 150);
    Ok(())
}

#[test]
fn absent_foreign_track_prevents_fallback_reward() -> Result<(), NpcRuleError> {
    let mut first = fixture_rule("foreign", serde_json::json!([]));
    first["guards"] = serde_json::json!([{"kind":"storage","track":"oteryn:quest-progress/other/value","op":"ge","value":1}]);
    let second = fixture_rule(
        "fallback",
        serde_json::json!([{"kind":"give_money","amount":500}]),
    );
    let catalog = fixture_catalog(&fixture_document(vec![first, second]))?;
    let facts = Facts::empty();
    assert!(matches!(
        catalog.plan(&facts.input("oteryn:npc.test", "mission", 0)),
        Err(NpcRuleError::MissingTrack(_))
    ));
    Ok(())
}

#[test]
fn outer_keyword_barrier_blocks_later_yes() -> Result<(), NpcRuleError> {
    let mut rule = fixture_rule("yes", serde_json::json!([]));
    rule["keywords"] = serde_json::json!(["yes"]);
    rule["exclude_keywords"] = serde_json::json!(["mission"]);
    let catalog = fixture_catalog(&fixture_document(vec![rule]))?;
    let facts = Facts::empty();
    assert!(
        catalog
            .plan(&facts.input("oteryn:npc.test", "mission yes", 0))?
            .is_none()
    );
    assert!(
        catalog
            .plan(&facts.input("oteryn:npc.test", "yes", 0))?
            .is_some()
    );
    Ok(())
}

#[test]
fn empty_terminal_rule_preserves_source_first_branch_priority() -> Result<(), NpcRuleError> {
    let mut barrier = fixture_rule("barrier", serde_json::json!([]));
    barrier["reply"] = serde_json::json!([]);
    let award = fixture_rule(
        "award",
        serde_json::json!([{"kind":"give_money","amount":500}]),
    );
    let catalog = fixture_catalog(&fixture_document(vec![barrier, award]))?;
    let facts = Facts::empty();
    let plan = catalog
        .plan(&facts.input("oteryn:npc.test", "mission", 0))?
        .ok_or_else(|| NpcRuleError::Invalid("missing terminal rule".into()))?;
    assert!(plan.effects.is_empty());
    assert!(plan.reply.is_empty());
    assert_eq!(plan.selected_rule_keys.len(), 1);
    Ok(())
}

#[test]
fn source_time_guard_and_cooldown_use_supplied_epoch_seconds() -> Result<(), NpcRuleError> {
    let mut rule = fixture_rule(
        "clock",
        serde_json::json!([
            {"kind":"set_now_plus","track":"oteryn:quest-progress/test/value","value":1800}
        ]),
    );
    rule["guards"] = serde_json::json!([{"kind":"storage_time","track":"oteryn:quest-progress/test/value","op":"le"}]);
    let catalog = fixture_catalog(&fixture_document(vec![rule]))?;
    let mut facts = Facts::empty();
    facts
        .tracks
        .insert("oteryn:quest-progress/test/value".into(), 1_700_000_000);
    let plan = catalog
        .plan(&facts.input("oteryn:npc.test", "mission", 0))?
        .ok_or_else(|| NpcRuleError::Invalid("missing clock plan".into()))?;
    assert_eq!(plan.track_changes[0].after, 1_700_001_800);
    facts
        .tracks
        .insert("oteryn:quest-progress/test/value".into(), 1_700_000_001);
    assert!(
        catalog
            .plan(&facts.input("oteryn:npc.test", "mission", 0))?
            .is_none()
    );
    Ok(())
}

#[test]
fn father_acceptance_plans_all_eleven_atomic_writes_without_splitting() -> Result<(), NpcRuleError>
{
    let catalog = NpcRuleCatalog::from_json_documents(&[include_str!(
        "test-fixtures/father_acceptance.json"
    )])?;
    let facts = Facts::empty();
    let plan = catalog
        .plan(&facts.input("oteryn:npc.tereban", "yes", 1))?
        .ok_or_else(|| NpcRuleError::Invalid("missing acceptance".into()))?;
    assert_eq!(plan.track_changes.len(), 11);
    assert!(facts.tracks.is_empty());
    assert_eq!(facts.inventory, NpcInventorySnapshot::default());
    Ok(())
}

#[test]
fn generic_track_capacity_is_sixteen_and_refuses_seventeen() -> Result<(), NpcRuleError> {
    for count in [9, 16, 17] {
        let mut document = fixture_document(vec![]);
        let template = document["tracks"][0].clone();
        let tracks: Vec<_> = (0..count)
            .map(|i| {
                let mut track = template.clone();
                track["key"] = format!("oteryn:quest-progress/test/value-{i}").into();
                track
            })
            .collect();
        let effects: Vec<_> = tracks
            .iter()
            .map(|track| {
                serde_json::json!({
                    "kind":"set", "track":track["key"], "value":1
                })
            })
            .collect();
        document["tracks"] = tracks.into();
        document["rules"] = vec![fixture_rule("capacity", effects.into())].into();
        let catalog = fixture_catalog(&document)?;
        let facts = Facts::empty();
        let result = catalog.plan_storage(&facts.input("oteryn:npc.test", "mission", 0));
        if count == 17 {
            assert!(matches!(result, Err(NpcRuleError::LimitExceeded)));
        } else {
            assert_eq!(
                result?
                    .ok_or_else(|| NpcRuleError::Invalid("missing plan".into()))?
                    .track_changes
                    .len(),
                count
            );
        }
        assert!(facts.tracks.is_empty());
    }
    Ok(())
}

#[test]
fn catalogue_rejects_unknown_schema_fields_and_foreign_writes() -> Result<(), NpcRuleError> {
    let rule = fixture_rule("known", serde_json::json!([]));
    let mut document = fixture_document(vec![rule]);
    document["schema"] = 2.into();
    assert!(fixture_catalog(&document).is_err());
    document["schema"] = 1.into();
    document["unknown_executable"] = true.into();
    assert!(fixture_catalog(&document).is_err());
    let foreign = fixture_rule(
        "foreign-write",
        serde_json::json!([
            {"kind":"set","track":"oteryn:quest-progress/other/value","value":1}
        ]),
    );
    assert!(fixture_catalog(&fixture_document(vec![foreign])).is_err());
    Ok(())
}

#[test]
fn program_digest_changes_with_the_actual_reply_and_not_whitespace() -> Result<(), NpcRuleError> {
    let mut document = fixture_document(vec![fixture_rule("digest", serde_json::json!([]))]);
    let first = fixture_catalog(&document)?;
    let pretty = serde_json::to_string_pretty(&document)
        .map_err(|error| NpcRuleError::Json(error.to_string()))?;
    let second = NpcRuleCatalog::from_json_documents(&[&pretty])?;
    assert_eq!(first.programs()[0].digest, second.programs()[0].digest);
    document["rules"][0]["reply"] = serde_json::json!(["Changed source reply."]);
    let changed = fixture_catalog(&document)?;
    assert_ne!(first.programs()[0].digest, changed.programs()[0].digest);
    Ok(())
}

#[test]
fn native_bigfoot_resolution_is_required_and_bounded_before_plan() -> Result<(), NpcRuleError> {
    let rule = fixture_rule(
        "native",
        serde_json::json!([{"kind":"bigfoot_matchmaker_target"}]),
    );
    let mut document = fixture_document(vec![rule]);
    let track = "oteryn:quest-progress/quest/u9_60/bigfoots_burden/matchmaker_id_needed";
    document["quest"] = "oteryn:quest.bigfoot_s_burden_quest".into();
    document["tracks"][0]["quest"] = "oteryn:quest.bigfoot_s_burden_quest".into();
    document["rules"][0]["quest"] = "oteryn:quest.bigfoot_s_burden_quest".into();
    document["tracks"][0]["key"] = track.into();
    let catalog = fixture_catalog(&document)?;
    let facts = Facts::empty();
    let input = facts.input("oteryn:npc.test", "mission", 0);
    assert!(matches!(
        catalog.plan(&input),
        Err(NpcRuleError::MissingNativeResolution(_))
    ));
    let mut resolutions = BTreeMap::new();
    resolutions.insert(
        "oteryn:quest-npc/test/native".into(),
        vec![NpcRuleEffect::Set {
            track: track.into(),
            value: 15815,
        }],
    );
    let plan = catalog
        .plan_with_native(&input, &resolutions)?
        .ok_or_else(|| NpcRuleError::Invalid("missing resolved native plan".into()))?;
    assert_eq!(plan.track_changes[0].after, 15815);
    assert!(matches!(
        plan.effects.as_slice(),
        [NpcRuleEffect::Set { value: 15815, .. }]
    ));
    resolutions.insert(
        "oteryn:quest-npc/test/native".into(),
        vec![NpcRuleEffect::Set {
            track: track.into(),
            value: 15816,
        }],
    );
    assert!(catalog.plan_with_native(&input, &resolutions).is_err());
    Ok(())
}

#[test]
fn pinned_source_ranges_are_valid_but_inverted_ranges_are_rejected() -> Result<(), NpcRuleError> {
    let mut document = fixture_document(vec![fixture_rule("range", serde_json::json!([]))]);
    document["rules"][0]["sources"] =
        serde_json::json!([format!("{SOURCE_PIN}data/npclib/npc.lua:13-20")]);
    fixture_catalog(&document)?;
    document["rules"][0]["sources"] =
        serde_json::json!([format!("{SOURCE_PIN}data/npclib/npc.lua:20-13")]);
    assert!(fixture_catalog(&document).is_err());
    Ok(())
}

#[test]
fn unqualified_hazard_receipt_and_mount_contracts_are_rejected() {
    let mut guard = fixture_rule("hazard", serde_json::json!([]));
    guard["guards"] = serde_json::json!([{"kind":"hazard_receipt","minimum":6}]);
    assert!(fixture_catalog(&fixture_document(vec![guard])).is_err());
    let effect = fixture_rule("mount", serde_json::json!([{"kind":"mount","mount":202}]));
    assert!(fixture_catalog(&fixture_document(vec![effect])).is_err());
}

#[test]
fn storage_owner_refuses_inventory_dependent_fallbacks() -> Result<(), NpcRuleError> {
    let mut conditional = fixture_rule("inventory-first", serde_json::json!([]));
    conditional["guards"] = serde_json::json!([
        {"kind":"item","item":"oteryn:item.tibia.i140","count":1}
    ]);
    let fallback = fixture_rule(
        "fallback",
        serde_json::json!([
            {"kind":"set","track":"oteryn:quest-progress/test/value","value":1}
        ]),
    );
    let catalogue = fixture_catalog(&fixture_document(vec![conditional, fallback]))?;
    let facts = Facts::empty();
    assert!(matches!(
        catalogue.plan_storage(&facts.input("oteryn:npc.test", "mission", 0)),
        Err(NpcRuleError::MissingNativeResolution(_))
    ));
    Ok(())
}

#[test]
fn storage_owner_preserves_order_and_rejects_unowned_effects() -> Result<(), NpcRuleError> {
    let mut first = fixture_rule(
        "first",
        serde_json::json!([
            {"kind":"set","track":"oteryn:quest-progress/test/value","value":3}
        ]),
    );
    first["continue_matching"] = true.into();
    let second = fixture_rule(
        "second",
        serde_json::json!([
            {"kind":"add","track":"oteryn:quest-progress/test/value","value":1},
            {"kind":"set_topic","value":2}
        ]),
    );
    let catalogue = fixture_catalog(&fixture_document(vec![first, second]))?;
    let facts = Facts::empty();
    let input = facts.input("oteryn:npc.test", "mission", 0);
    let plan = catalogue
        .plan_storage(&input)?
        .ok_or_else(|| NpcRuleError::Invalid("storage plan".into()))?;
    assert_eq!(plan.track_changes[0].after, 4);
    assert_eq!(plan.next_topic, 2);
    assert_eq!(plan.selected_rule_keys.len(), 2);
    let gift = fixture_rule(
        "gift",
        serde_json::json!([
            {"kind":"give_item","item":"oteryn:item.tibia.i140","count":1}
        ]),
    );
    let catalogue = fixture_catalog(&fixture_document(vec![gift]))?;
    assert!(matches!(
        catalogue.plan_storage(&input),
        Err(NpcRuleError::MissingNativeResolution(_))
    ));
    Ok(())
}

// The accepted source cohorts from both parents retain these exact predecessors.
// Draconia has no historical definition; Stag and schema2 have separate owners.
const EXPECTED_LEGACY_QUESTS: [&str; 39] = [
    "oteryn:quest.a_father_s_burden_quest",
    "oteryn:quest.a_pirates_tail",
    "oteryn:quest.adventurers_guild",
    "oteryn:quest.bigfoot_s_burden_quest",
    "oteryn:quest.blood_brothers_quest",
    "oteryn:quest.cults_of_tibia_quest",
    "oteryn:quest.dangerous_depths_quest",
    "oteryn:quest.demon_oak",
    "oteryn:quest.elemental_spheres_quest",
    "oteryn:quest.forgotten_knowledge_quest",
    "oteryn:quest.hero_of_rathleton_quest",
    "oteryn:quest.hot_cuisine_quest",
    "oteryn:quest.in_service_of_yalahar_quest",
    "oteryn:quest.killing_in_the_name_of_quest",
    "oteryn:quest.kilmaresh_quest",
    "oteryn:quest.marlin_trophy_quest",
    "oteryn:quest.oramond_quest",
    "oteryn:quest.outfit_and_addon_quests",
    "oteryn:quest.sea_of_light_quest",
    "oteryn:quest.shadows_of_yalahar_quest",
    "oteryn:quest.spike_task",
    "oteryn:quest.the_ape_city_quest",
    "oteryn:quest.the_beginning_quest",
    "oteryn:quest.the_djinn_war_efreet_faction",
    "oteryn:quest.the_djinn_war_marid_faction",
    "oteryn:quest.the_dream_courts_quest",
    "oteryn:quest.the_first_dragon_quest",
    "oteryn:quest.the_hidden_city_of_beregar_quest",
    "oteryn:quest.the_inquisition_quest",
    super::super::isle_of_evil::QUEST,
    "oteryn:quest.the_order_of_the_lion_quest",
    "oteryn:quest.the_paradox_tower_quest",
    "oteryn:quest.the_postman_missions_quest",
    "oteryn:quest.the_shattered_isles_quest",
    "oteryn:quest.the_white_raven_monastery_quest",
    "oteryn:quest.tibia_tales",
    "oteryn:quest.tower_defence_quest",
    "oteryn:quest.wrath_of_the_emperor_quest",
    "oteryn:quest.troll_sabotage_quest",
];

#[test]
fn npc_only_track_owners_keep_exact_existing_quest_predecessors() -> Result<(), String> {
    let text = include_str!("../../../../../../content/quests/missions/quest-state.json");
    let old = super::super::loader::parse_quest_state(text, "npc-legacy")
        .map_err(|error| format!("{error:?}"))?;
    let document: serde_json::Value =
        serde_json::from_str(text).map_err(|error| error.to_string())?;
    let mut bindings = BTreeMap::new();
    for quest in document["quests"].as_array().ok_or("quests")? {
        for track in quest["tracks"].as_array().ok_or("tracks")? {
            bindings.insert(
                track["key"].as_str().ok_or("key")?.to_owned(),
                track["source_key"].as_str().ok_or("source")?.to_owned(),
            );
        }
    }
    let active = extend(old.catalogue().clone(), &bindings)?;
    let runtime = NpcRuleCatalog::runtime().map_err(|error| error.to_string())?;
    for (quest, program_key) in [
        ("oteryn:quest.elemental_spheres_quest", None),
        (
            "oteryn:quest.outfit_and_addon_quests",
            Some("oteryn:quest-npc-program.citizen-source-sagas"),
        ),
    ] {
        let program = runtime
            .programs()
            .iter()
            .find(|program| {
                program.document.quest == quest
                    && program.document.program_key.as_deref() == program_key
            })
            .ok_or("accepted NPC owner")?;
        assert!(additive_legacy_owner(program));
        assert!(
            program
                .document
                .tracks
                .iter()
                .all(|track| !bindings.contains_key(&track.key))
        );
        let old_hash = old.catalogue().definition_hash(quest).ok_or("old hash")?;
        let defaults = old
            .catalogue()
            .tracks
            .values()
            .filter(|track| track.quest == quest)
            .map(|track| (track.key.clone(), track.initial))
            .collect::<BTreeMap<_, _>>();
        assert_ne!(active.definition_hash(quest), Some(old_hash));
        assert_eq!(legacy_defaults(&active, quest, &old_hash), Some(&defaults));
        let mut foreign_hash = old_hash;
        foreign_hash[0] ^= 1;
        assert!(legacy_defaults(&active, quest, &foreign_hash).is_none());

        let mut foreign_key = program.clone();
        foreign_key.document.program_key = Some("oteryn:quest-npc-program.foreign".into());
        assert!(!additive_legacy_owner(&foreign_key));
        let mut foreign_schema = program.clone();
        foreign_schema.document.schema = 2;
        assert!(!additive_legacy_owner(&foreign_schema));
        for foreign_quest in [
            "oteryn:quest.foreign",
            "oteryn:quest.draconia_quest",
            "oteryn:quest.the_order_of_the_stag_quest",
        ] {
            let mut foreign_owner = program.clone();
            foreign_owner.document.quest = foreign_quest.into();
            assert!(!additive_legacy_owner(&foreign_owner));
        }
        let mut crossed_owner = program.clone();
        crossed_owner.document.quest = if program_key.is_none() {
            "oteryn:quest.outfit_and_addon_quests"
        } else {
            "oteryn:quest.elemental_spheres_quest"
        }
        .into();
        assert!(!additive_legacy_owner(&crossed_owner));
    }
    Ok(())
}

#[test]
fn npc_activation_keeps_exact_legacy_hashes_defaults_and_rejects_incompatible_rollback()
-> Result<(), String> {
    let text = include_str!("../../../../../../content/quests/missions/quest-state.json");
    let old = super::super::loader::parse_quest_state(text, "npc-legacy")
        .map_err(|e| format!("{e:?}"))?;
    let document: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let mut bindings = BTreeMap::new();
    for quest in document["quests"].as_array().ok_or("quests")? {
        for track in quest["tracks"].as_array().ok_or("tracks")? {
            bindings.insert(
                track["key"].as_str().ok_or("key")?.to_owned(),
                track["source_key"].as_str().ok_or("source")?.to_owned(),
            );
        }
    }
    let active = extend(old.catalogue().clone(), &bindings)?;
    let runtime = NpcRuleCatalog::runtime().map_err(|e| e.to_string())?;
    // Exact activation closure: Hot Cuisine is intentional for authoritative
    // calendar/dismissal execution, alongside the independently bound programmes.
    let expected_programmes = std::collections::BTreeSet::from([
        "oteryn:quest.a_father_s_burden_quest",
        "oteryn:quest.a_pirates_tail",
        "oteryn:quest.adventurers_guild",
        "oteryn:quest.bigfoot_s_burden_quest",
        "oteryn:quest.demon_oak",
        "oteryn:quest.cults_of_tibia_quest",
        "oteryn:quest.dangerous_depths_quest",
        "oteryn:quest.blood_brothers_quest",
        "oteryn:quest.draconia_quest",
        "oteryn:quest.explorer_brooch_quest",
        "oteryn:quest.forgotten_knowledge_quest",
        "oteryn:quest.elemental_spheres_quest",
        "oteryn:quest.hero_of_rathleton_quest",
        "oteryn:quest.hot_cuisine_quest",
        "oteryn:quest.in_service_of_yalahar_quest",
        "oteryn:quest.marlin_trophy_quest",
        "oteryn:quest.oramond_quest",
        "oteryn:quest.outfit_and_addon_quests",
        "oteryn:quest.killing_in_the_name_of_quest",
        "oteryn:quest.kilmaresh_quest",
        "oteryn:quest.the_ape_city_quest",
        "oteryn:quest.the_beginning_quest",
        "oteryn:quest.the_djinn_war_efreet_faction",
        "oteryn:quest.the_djinn_war_marid_faction",
        "oteryn:quest.the_dream_courts_quest",
        "oteryn:quest.the_first_dragon_quest",
        "oteryn:quest.the_hidden_city_of_beregar_quest",
        crate::quest::sea_serpent::QUEST,
        "oteryn:quest.the_inquisition_quest",
        super::super::isle_of_evil::QUEST,
        "oteryn:quest.the_order_of_the_stag_quest",
        "oteryn:quest.the_order_of_the_lion_quest",
        "oteryn:quest.the_paradox_tower_quest",
        "oteryn:quest.the_postman_missions_quest",
        "oteryn:quest.the_shattered_isles_quest",
        "oteryn:quest.the_white_raven_monastery_quest",
        "oteryn:quest.spike_task",
        "oteryn:quest.sea_of_light_quest",
        "oteryn:quest.tibia_tales",
        "oteryn:quest.tower_defence_quest",
        "oteryn:quest.wrath_of_the_emperor_quest",
        "oteryn:quest.troll_sabotage_quest",
        "oteryn:quest.shadows_of_yalahar_quest",
        "oteryn:quest.the_pits_of_inferno_quest",
    ]);
    assert_eq!(
        runtime
            .programs()
            .iter()
            .filter(|program| program.document.schema == 1)
            .map(|p| p.document.quest.as_str())
            .collect::<std::collections::BTreeSet<_>>(),
        expected_programmes
    );
    let dangerous_depths_programmes: Vec<_> = runtime
        .programs()
        .iter()
        .filter(|program| program.document.quest == questpc2_gnomus_source::QUEST)
        .map(|program| program.document.program_key.as_deref())
        .collect();
    assert_eq!(dangerous_depths_programmes.len(), 3);
    assert_eq!(
        dangerous_depths_programmes
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>(),
        std::collections::BTreeSet::from([
            None,
            Some(questpc2_gnomus_source::PROGRAM),
            Some("oteryn:quest-npc-program.dangerous-depths-subterranean-life"),
        ])
    );
    let gnomally = runtime
        .programs()
        .iter()
        .find(|program| {
            program.document.program_key.as_deref()
                == Some("oteryn:quest-npc-program.gnomally-renown")
        })
        .ok_or("Gnomally Renown programme")?;
    assert_eq!(
        gnomally.document.quest,
        "oteryn:quest.bigfoot_s_burden_quest"
    );
    // Kilmaresh binds a second programme (the q115 investigation handoff).
    // q115 train 2 adds the schema 2 Annual Autumn Vintage cellar programme.
    // The distinct quest set counts Gnomus once; its second source programme
    // and the separately checked authored programmes each add a runtime owner.
    // Train 3 adds three programmes. Andrew Lyze shares Dream Courts with Stricken Soul.
    // Markwin shares Postman. Devovorga's Essence adds a fifth schema 2 programme.
    assert_eq!(runtime.programs().len(), expected_programmes.len() + 12);
    assert_eq!(
        runtime
            .programs()
            .iter()
            .filter(|program| program.document.schema == 2)
            .map(|program| program.document.quest.as_str())
            .collect::<std::collections::BTreeSet<_>>(),
        std::collections::BTreeSet::from([
            "oteryn:quest.authored.annual_autumn_vintage",
            "oteryn:quest.authored.devovorga_s_essence_mini_world_change",
            "oteryn:quest.authored.measuring_tibia_quest",
            "oteryn:quest.authored.mystery_of_the_valley_quest",
            "oteryn:quest.authored.royal_bounacean_advisor_outfits_quest",
        ])
    );
    assert!(
        !active
            .npc_legacy
            .contains_key("oteryn:quest.authored.mystery_of_the_valley_quest")
    );
    let hot_cuisine = "oteryn:quest.hot_cuisine_quest";
    assert_eq!(
        active.npc_legacy.get(hot_cuisine).map(|(hash, _)| *hash),
        old.catalogue().definition_hash(hot_cuisine)
    );
    assert!(active.npc_legacy.contains_key(hot_cuisine));
    assert_eq!(
        runtime
            .program("oteryn:quest.draconia_quest")
            .ok_or("Dragonlord programme")?
            .document
            .program_key
            .as_deref(),
        Some("oteryn:quest-npc-program.draconia")
    );
    assert!(
        runtime
            .program("oteryn:quest.marlin_trophy_quest")
            .is_some()
    );
    let corym = runtime
        .program("oteryn:quest.tibia_tales")
        .ok_or("Corym programme")?;
    assert_eq!(
        corym.document.program_key.as_deref(),
        Some(hidden_threats::PROGRAM)
    );
    assert!(
        corym
            .document
            .rules
            .iter()
            .all(|rule| rule.npc.starts_with("oteryn:npc.corym_"))
    );
    // The frozen catalogue predates Draconia, Explorer Brooch and Pits of Inferno.
    let expected_legacy = expected_programmes
        .iter()
        .copied()
        .filter(|quest| {
            !matches!(
                *quest,
                "oteryn:quest.draconia_quest"
                    | "oteryn:quest.the_order_of_the_stag_quest"
                    | "oteryn:quest.explorer_brooch_quest"
                    | "oteryn:quest.the_pits_of_inferno_quest"
                    | crate::quest::sea_serpent::QUEST
            )
        })
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        expected_legacy,
        std::collections::BTreeSet::from(EXPECTED_LEGACY_QUESTS)
    );
    assert_eq!(
        active
            .npc_legacy
            .keys()
            .map(String::as_str)
            .collect::<std::collections::BTreeSet<_>>(),
        expected_legacy
    );
    assert!(
        !active
            .npc_legacy
            .contains_key("oteryn:quest.draconia_quest")
    );
    let mut defaults = BTreeMap::new();
    for track in NpcRuleCatalog::embedded()
        .map_err(|e| e.to_string())?
        .programs()
        .iter()
        .flat_map(|program| &program.document.tracks)
    {
        *defaults.entry(track.initial).or_insert(0usize) += 1;
    }
    // M04 adds seven -1 defaults: three per Djinn faction and one monastery diary.
    // Paradox adds three source-backed Riddler tracks, also starting absent at -1.
    // Dream Courts, Tamoril, Gnomus, Julius and Citizen scopes remain registered.
    // Oramond adds Doubleday's survey equipment epoch, starting at 0.
    // Andrew adds one absent bait timer and two zero-initialized progress tracks.
    // Dream Courts registers its main quest line, which Myzzi starts from 0.
    // Blood Brothers adds 5 absent and 26 zero defaults, Shadows of Yalahar 6 and 22.
    // Explorer Brooch, Markwin and Pits of Inferno add one absent default each.
    // Bounac Guard and Shattered Isles Tavern add two zeroes each, Bigfoot's Burden one.
    // The joined quest lanes add two absent and five zero defaults.
    assert_eq!(
        defaults,
        BTreeMap::from([
            (-1, 220 + 5 + 2 + 1 + 14 + 2),
            (0, 104 + 10 + 3 + 2 + 1 + 53 + 5)
        ])
    );
    let postman = runtime
        .programs()
        .iter()
        .find(|p| {
            p.document.quest == "oteryn:quest.the_postman_missions_quest"
                && p.document.program_key.as_deref() == Some("oteryn:quest-npc-program.postman")
        })
        .ok_or("Postman programme")?;
    assert_eq!(postman.document.tracks.len(), 18);
    assert!(
        postman
            .document
            .tracks
            .iter()
            .all(|track| track.initial == 0)
    );
    let paradox = NpcRuleCatalog::embedded()
        .map_err(|error| error.to_string())?
        .program("oteryn:quest.the_paradox_tower_quest")
        .ok_or("Paradox source programme")?;
    for (suffix, line) in [
        ("the_feared_hugo", 78),
        ("favorite_colour", 109),
        ("mathemagics", 129),
    ] {
        let key = format!("oteryn:quest-progress/quest/u7_24/the_paradox_tower/{suffix}");
        let track = paradox
            .document
            .tracks
            .iter()
            .find(|track| track.key == key)
            .ok_or("Paradox Riddler track")?;
        assert_eq!(track.quest, "oteryn:quest.the_paradox_tower_quest");
        assert_eq!(
            (track.initial, track.min, track.max),
            (-1, -1, i64::from(i32::MAX))
        );
        assert_eq!(
            track.sources,
            vec![format!(
                "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/npc/riddler.lua:{line}"
            )]
        );
    }
    for program in NpcRuleCatalog::embedded()
        .map_err(|e| e.to_string())?
        .programs()
    {
        let quest = &program.document.quest;
        if let Some((hash, defaults)) = active.npc_legacy.get(quest) {
            assert_eq!(Some(*hash), old.catalogue().definition_hash(quest));
            assert_ne!(Some(*hash), active.definition_hash(quest));
            assert_eq!(legacy_defaults(&active, quest, hash), Some(defaults));
            assert!(legacy_defaults(&active, quest, &[0; 32]).is_none());
            // Old artifacts cannot accept a new pin: rollback requires this verified
            // compatibility adapter, never activation of an incompatible old binary.
            assert!(
                legacy_defaults(
                    old.catalogue(),
                    quest,
                    &active.definition_hash(quest).ok_or("hash")?
                )
                .is_none()
            );
            for track in old
                .catalogue()
                .tracks
                .values()
                .filter(|t| &t.quest == quest)
            {
                assert_eq!(defaults.get(&track.key), Some(&track.initial));
                let new = active.track(&track.key).ok_or("track")?;
                assert_eq!(
                    new.initial, track.initial,
                    "all existing native consumers keep their absent value"
                );
                assert!(new.min <= track.min && new.max >= track.max);
            }
            for transition in old
                .catalogue()
                .transitions
                .values()
                .filter(|t| &t.quest == quest)
            {
                assert_eq!(active.transition(&transition.key), Some(transition));
            }
        } else if runtime.program(quest).is_none() {
            assert_eq!(
                active.definition_hash(quest),
                old.catalogue().definition_hash(quest)
            );
        }
    }
    runtime
        .clone()
        .with_native_bounds(&active)
        .map_err(|e| e.to_string())?;
    let loaded = super::super::loader::load_embedded_quest_state("npc-legacy")
        .map_err(|e| format!("{e:?}"))?;
    let mut expected_loaded_legacy = expected_legacy;
    // The authored binding of Shadows of Yalahar owns its defaults, and the Pits of Inferno
    // programme adds to its own definition.
    assert!(expected_loaded_legacy.remove("oteryn:quest.shadows_of_yalahar_quest"));
    assert!(expected_loaded_legacy.insert("oteryn:quest.the_pits_of_inferno_quest"));
    let before_bindings = super::super::loader::lower_embedded_quest_state("npc-legacy")
        .map_err(|e| format!("{e:?}"))?;
    for quest in [
        "oteryn:quest.forgotten_knowledge_quest",
        "oteryn:quest.the_hidden_city_of_beregar_quest",
        // Vulturenose's two tavern rules precede the authored Shattered Isles route.
        "oteryn:quest.the_shattered_isles_quest",
    ] {
        assert!(expected_loaded_legacy.remove(quest));
        let (hash, _) = &before_bindings.catalogue().npc_legacy[quest];
        assert!(
            loaded.catalogue().predecessors[quest]
                .iter()
                .any(|prior| &prior.hash == hash)
        );
    }
    assert_eq!(
        loaded
            .catalogue()
            .npc_legacy
            .keys()
            .map(String::as_str)
            .collect::<std::collections::BTreeSet<_>>(),
        expected_loaded_legacy
    );
    // Draconia is a newly introduced programme, not a historical definition.
    // It must never acquire a fabricated legacy hash/default mapping.
    let draconia = "oteryn:quest.draconia_quest";
    assert!(old.catalogue().definition_hash(draconia).is_none());
    assert!(loaded.catalogue().definition_hash(draconia).is_some());
    assert!(!loaded.catalogue().npc_legacy.contains_key(draconia));
    assert!(
        legacy_defaults(
            old.catalogue(),
            draconia,
            &loaded
                .catalogue()
                .definition_hash(draconia)
                .ok_or("new Draconia hash")?
        )
        .is_none()
    );
    Ok(())
}

#[test]
fn storage_owner_plans_exact_father_acceptance_with_shared_cap() -> Result<(), NpcRuleError> {
    let source = NpcRuleCatalog::runtime()?;
    let facts = Facts::empty();
    let input = facts.input("oteryn:npc.tereban", "yes", 1);
    assert_eq!(MAX_NPC_TRACK_CHANGES, 16);
    let plan = source
        .plan_storage(&input)?
        .ok_or_else(|| NpcRuleError::Invalid("father acceptance".into()))?;
    assert_eq!(plan.track_changes.len(), 11);
    assert_eq!(
        plan.selected_rule_keys,
        vec!["oteryn:quest-npc/a_father_s_burden_quest/tereban_functions/mission-accept"]
    );
    assert!(facts.tracks.is_empty());
    Ok(())
}

#[test]
fn native_bounds_preserve_source_absence_without_accepting_out_of_range_rows() -> Result<(), String>
{
    let native = super::super::loader::load_embedded_quest_state("npc-bounds")
        .map_err(|error| format!("{error:?}"))?;
    let source = NpcRuleCatalog::runtime()
        .map_err(|error| error.to_string())?
        .clone()
        .with_native_bounds(native.catalogue())
        .map_err(|error| error.to_string())?;
    let mut facts = Facts::empty();
    let plan = source
        .plan_storage(&facts.input("oteryn:npc.tereban", "yes", 1))
        .map_err(|error| error.to_string())?
        .ok_or("Father acceptance")?;
    assert_eq!(plan.track_changes.len(), 11);
    assert!(plan.track_changes.iter().all(|change| change.before == -1));
    assert_eq!(
        source
            .plan_item_exchange(&facts.input("oteryn:npc.tereban", "yes", 1))
            .map_err(|error| error.to_string())?
            .ok_or("inventory-backed acceptance")?
            .track_changes,
        plan.track_changes
    );
    let quest_log = "oteryn:quest-progress/quest/u8_6/afathers_burden/quest_log";
    for invalid in [-1, 2] {
        facts.tracks.insert(quest_log.into(), invalid);
        assert!(
            matches!(source.plan_storage(&facts.input("oteryn:npc.tereban", "yes", 1)),
            Err(NpcRuleError::Invalid(message)) if message.contains("track outside bounds"))
        );
    }
    Ok(())
}

#[test]
fn shipped_npc_source_does_not_claim_an_unbound_native_catalogue() -> Result<(), String> {
    let source = NpcRuleCatalog::runtime().map_err(|error| error.to_string())?;
    let frozen = super::super::loader::parse_quest_state(
        include_str!("../../../../../../content/quests/missions/quest-state.json"),
        "npc-binding",
    )
    .map_err(|error| format!("{error:?}"))?;
    assert!(
        source
            .admitted_for_npc("oteryn:npc.palimuth", frozen.catalogue())
            .map_err(|error| error.to_string())?
            .is_none()
    );
    let loaded = super::super::loader::load_embedded_quest_state("npc-binding")
        .map_err(|error| format!("{error:?}"))?;
    let bound = source
        .admitted_for_npc("oteryn:npc.tereban", loaded.catalogue())
        .map_err(|error| error.to_string())?
        .ok_or("bound Father programme")?;
    assert_eq!(bound.programs().len(), 1);
    assert_eq!(
        bound.programs()[0].document.quest,
        "oteryn:quest.a_father_s_burden_quest"
    );
    Ok(())
}

#[test]
fn storage_owner_refuses_inventory_dependent_fallbacks_main_source() -> Result<(), NpcRuleError> {
    let mut conditional = fixture_rule("inventory-first", serde_json::json!([]));
    conditional["guards"] = serde_json::json!([
        {"kind":"item","item":"oteryn:item.tibia.i140","count":1}
    ]);
    let fallback = fixture_rule(
        "fallback",
        serde_json::json!([
            {"kind":"set","track":"oteryn:quest-progress/test/value","value":1}
        ]),
    );
    let catalogue = fixture_catalog(&fixture_document(vec![conditional, fallback]))?;
    let facts = Facts::empty();
    assert!(matches!(
        catalogue.plan_storage(&facts.input("oteryn:npc.test", "mission", 0)),
        Err(NpcRuleError::MissingNativeResolution(_))
    ));
    Ok(())
}

#[test]
fn storage_owner_preserves_order_and_rejects_unowned_effects_main_source()
-> Result<(), NpcRuleError> {
    let mut first = fixture_rule(
        "first",
        serde_json::json!([
            {"kind":"set","track":"oteryn:quest-progress/test/value","value":3}
        ]),
    );
    first["continue_matching"] = true.into();
    let second = fixture_rule(
        "second",
        serde_json::json!([
            {"kind":"add","track":"oteryn:quest-progress/test/value","value":1},
            {"kind":"set_topic","value":2}
        ]),
    );
    let catalogue = fixture_catalog(&fixture_document(vec![first, second]))?;
    let facts = Facts::empty();
    let input = facts.input("oteryn:npc.test", "mission", 0);
    let plan = catalogue
        .plan_storage(&input)?
        .ok_or_else(|| NpcRuleError::Invalid("storage plan".into()))?;
    assert_eq!(plan.track_changes[0].after, 4);
    assert_eq!(plan.next_topic, 2);
    assert_eq!(plan.selected_rule_keys.len(), 2);
    let gift = fixture_rule(
        "gift",
        serde_json::json!([
            {"kind":"give_item","item":"oteryn:item.tibia.i140","count":1}
        ]),
    );
    let catalogue = fixture_catalog(&fixture_document(vec![gift]))?;
    assert!(matches!(
        catalogue.plan_storage(&input),
        Err(NpcRuleError::MissingNativeResolution(_))
    ));
    Ok(())
}

#[test]
fn npc_activation_keeps_exact_legacy_hashes_defaults_and_rejects_incompatible_rollback_main_source()
-> Result<(), String> {
    let text = include_str!("../../../../../../content/quests/missions/quest-state.json");
    let old = super::super::loader::parse_quest_state(text, "npc-legacy")
        .map_err(|e| format!("{e:?}"))?;
    let document: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let mut bindings = BTreeMap::new();
    for quest in document["quests"].as_array().ok_or("quests")? {
        for track in quest["tracks"].as_array().ok_or("tracks")? {
            bindings.insert(
                track["key"].as_str().ok_or("key")?.to_owned(),
                track["source_key"].as_str().ok_or("source")?.to_owned(),
            );
        }
    }
    let active = extend(old.catalogue().clone(), &bindings)?;
    let runtime = NpcRuleCatalog::runtime().map_err(|e| e.to_string())?;
    let mut expected_programmes: Vec<_> = EXPECTED_LEGACY_QUESTS
        .into_iter()
        .map(|quest| {
            let program = match quest {
                questpc2_gerimor_source::QUEST => Some(questpc2_gerimor_source::PROGRAM),
                questpc2_oldrak_source::QUEST => Some(questpc2_oldrak_source::PROGRAM),
                questpc2_albinius_source::QUEST => Some(questpc2_albinius_source::PROGRAM),
                questpc2_henricus_source::QUEST => Some(questpc2_henricus_source::PROGRAM),
                "oteryn:quest.kilmaresh_quest" => {
                    Some("oteryn:quest-npc-program.m41_kilmaresh_finale")
                }
                "oteryn:quest.outfit_and_addon_quests" => {
                    Some("oteryn:quest-npc-program.citizen-source-sagas")
                }
                "oteryn:quest.the_first_dragon_quest" => {
                    Some("oteryn:quest-npc-program.first-dragon-calendar")
                }
                super::super::isle_of_evil::QUEST => {
                    Some("oteryn:quest-npc-program.isle-of-evil-travel")
                }
                "oteryn:quest.the_order_of_the_lion_quest" => {
                    Some("oteryn:quest-npc-program.bounac-guard")
                }
                "oteryn:quest.the_shattered_isles_quest" => {
                    Some("oteryn:quest-npc-program.shattered-isles-tavern")
                }
                "oteryn:quest.the_postman_missions_quest" => {
                    Some("oteryn:quest-npc-program.postman")
                }
                "oteryn:quest.tibia_tales" => Some("oteryn:quest-npc-program.hidden_threats"),
                "oteryn:quest.killing_in_the_name_of_quest" => {
                    Some("oteryn:quest-npc-program.hunting-tasks")
                }
                "oteryn:quest.wrath_of_the_emperor_quest" => {
                    Some("oteryn:quest-npc-program.wrath-city")
                }
                _ => None,
            };
            (quest, program)
        })
        .collect();
    expected_programmes.extend([
        ("oteryn:quest.explorer_brooch_quest", None),
        (
            "oteryn:quest.the_postman_missions_quest",
            Some("oteryn:quest-npc-program.markwin"),
        ),
        (
            "oteryn:quest.the_dream_courts_quest",
            Some("oteryn:quest-npc-program.dream-courts-unsafe-release"),
        ),
        (
            "oteryn:quest.kilmaresh_quest",
            Some("oteryn:quest-npc-program.kilmaresh-investigation"),
        ),
        (
            "oteryn:quest.draconia_quest",
            Some("oteryn:quest-npc-program.draconia"),
        ),
        ("oteryn:quest.the_order_of_the_stag_quest", None),
        // The Isle of Evil journey programme (isle-of-evil.json) has no program key.
        (super::super::isle_of_evil::QUEST, None),
        (crate::quest::sea_serpent::QUEST, None),
        (
            questpc2_gnomus_source::QUEST,
            Some(questpc2_gnomus_source::PROGRAM),
        ),
        (
            questpc2_gnomus_source::QUEST,
            Some("oteryn:quest-npc-program.dangerous-depths-subterranean-life"),
        ),
        (
            "oteryn:quest.bigfoot_s_burden_quest",
            Some("oteryn:quest-npc-program.gnomally-renown"),
        ),
        (
            "oteryn:quest.the_pits_of_inferno_quest",
            Some("oteryn:quest-npc-program.pits-of-inferno"),
        ),
    ]);
    let programmes: Vec<_> = runtime
        .programs()
        .iter()
        .filter(|program| program.document.schema == 1)
        .map(|program| {
            (
                program.document.quest.as_str(),
                program.document.program_key.as_deref(),
            )
        })
        .collect();
    assert_eq!(programmes.len(), expected_programmes.len());
    assert_eq!(
        programmes
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>(),
        expected_programmes.into_iter().collect()
    );
    // Canonical main adds the exact source cohort checked above; schema2
    // Mystery has no fabricated legacy definition or absent-value mapping.
    assert_eq!(
        active
            .npc_legacy
            .keys()
            .map(String::as_str)
            .collect::<std::collections::BTreeSet<_>>(),
        std::collections::BTreeSet::from(EXPECTED_LEGACY_QUESTS)
    );
    // Main adds independently owned programmes; retain the exact original lane set.
    let original = [
        "oteryn:quest.a_father_s_burden_quest",
        "oteryn:quest.a_pirates_tail",
        "oteryn:quest.bigfoot_s_burden_quest",
        "oteryn:quest.hero_of_rathleton_quest",
        "oteryn:quest.hot_cuisine_quest",
        "oteryn:quest.in_service_of_yalahar_quest",
        "oteryn:quest.the_order_of_the_stag_quest",
    ];
    assert_eq!(
        runtime
            .programs()
            .iter()
            .filter(|p| original.contains(&p.document.quest.as_str()))
            .count(),
        original.len() + 1
    );
    assert_eq!(
        active
            .npc_legacy
            .keys()
            .filter(|q| original.contains(&q.as_str()))
            .count(),
        6
    );
    let mut defaults = BTreeMap::new();
    for track in NpcRuleCatalog::embedded()
        .map_err(|e| e.to_string())?
        .programs()
        .iter()
        .flat_map(|program| &program.document.tracks)
    {
        *defaults.entry(track.initial).or_insert(0usize) += 1;
    }
    // Oramond adds Doubleday's survey equipment epoch, starting at 0.
    // Andrew adds one absent bait timer and two zero-initialized progress tracks.
    // Dream Courts registers its main quest line, which Myzzi starts from 0.
    // Blood Brothers adds 5 absent and 26 zero defaults, Shadows of Yalahar 6 and 22.
    // Explorer Brooch, Markwin and Pits of Inferno add one absent default each.
    // Bounac Guard and Shattered Isles Tavern add two zeroes each, Bigfoot's Burden one.
    // The joined quest lanes add two absent and five zero defaults.
    assert_eq!(
        defaults,
        BTreeMap::from([
            (-1, 220 + 5 + 2 + 1 + 14 + 2),
            (0, 104 + 10 + 3 + 2 + 1 + 53 + 5)
        ])
    );
    for program in NpcRuleCatalog::embedded()
        .map_err(|e| e.to_string())?
        .programs()
    {
        let quest = &program.document.quest;
        if let Some((hash, defaults)) = active.npc_legacy.get(quest) {
            assert_eq!(Some(*hash), old.catalogue().definition_hash(quest));
            assert_ne!(Some(*hash), active.definition_hash(quest));
            assert_eq!(legacy_defaults(&active, quest, hash), Some(defaults));
            assert!(legacy_defaults(&active, quest, &[0; 32]).is_none());
            // Old artifacts cannot accept a new pin: rollback requires this verified
            // compatibility adapter, never activation of an incompatible old binary.
            assert!(
                legacy_defaults(
                    old.catalogue(),
                    quest,
                    &active.definition_hash(quest).ok_or("hash")?
                )
                .is_none()
            );
            for track in old
                .catalogue()
                .tracks
                .values()
                .filter(|t| &t.quest == quest)
            {
                assert_eq!(defaults.get(&track.key), Some(&track.initial));
                let new = active.track(&track.key).ok_or("track")?;
                assert_eq!(
                    new.initial, track.initial,
                    "all existing native consumers keep their absent value"
                );
                assert!(new.min <= track.min && new.max >= track.max);
            }
            for transition in old
                .catalogue()
                .transitions
                .values()
                .filter(|t| &t.quest == quest)
            {
                assert_eq!(active.transition(&transition.key), Some(transition));
            }
        } else if runtime.program(quest).is_none() {
            assert_eq!(
                active.definition_hash(quest),
                old.catalogue().definition_hash(quest)
            );
        }
    }
    runtime
        .clone()
        .with_native_bounds(&active)
        .map_err(|e| e.to_string())?;
    let loaded = super::super::loader::load_embedded_quest_state("npc-legacy")
        .map_err(|e| format!("{e:?}"))?;
    let mut expected_loaded_legacy = std::collections::BTreeSet::from(EXPECTED_LEGACY_QUESTS);
    assert!(expected_loaded_legacy.remove("oteryn:quest.shadows_of_yalahar_quest"));
    assert!(expected_loaded_legacy.insert("oteryn:quest.the_pits_of_inferno_quest"));
    assert!(expected_loaded_legacy.remove("oteryn:quest.forgotten_knowledge_quest"));
    assert!(expected_loaded_legacy.remove("oteryn:quest.the_hidden_city_of_beregar_quest"));
    assert!(expected_loaded_legacy.remove("oteryn:quest.the_shattered_isles_quest"));
    assert_eq!(
        loaded
            .catalogue()
            .npc_legacy
            .keys()
            .map(String::as_str)
            .collect::<std::collections::BTreeSet<_>>(),
        expected_loaded_legacy
    );
    assert!(
        !loaded
            .catalogue()
            .npc_legacy
            .contains_key("oteryn:quest.authored.mystery_of_the_valley_quest")
    );
    assert_eq!(
        loaded
            .catalogue()
            .npc_legacy
            .keys()
            .filter(|quest| original.contains(&quest.as_str()))
            .count(),
        6
    );
    Ok(())
}

#[test]
fn storage_owner_commits_exact_father_acceptance_without_raising_general_cap_main_source()
-> Result<(), NpcRuleError> {
    let source = NpcRuleCatalog::runtime()?;
    let facts = Facts::empty();
    let input = facts.input("oteryn:npc.tereban", "yes", 1);
    assert_eq!(MAX_NPC_TRACK_CHANGES, 16);
    let plan = source
        .plan_storage(&input)?
        .ok_or_else(|| NpcRuleError::Invalid("father acceptance".into()))?;
    assert_eq!(plan.track_changes.len(), 11);
    assert_eq!(
        plan.selected_rule_keys,
        vec!["oteryn:quest-npc/a_father_s_burden_quest/tereban_functions/mission-accept"]
    );
    assert!(facts.tracks.is_empty());
    Ok(())
}

#[test]
fn authored_npc_program_requires_explicit_recipe_provenance() -> Result<(), NpcRuleError> {
    let mut document: serde_json::Value =
        serde_json::from_str(include_str!("test-fixtures/hero_greeting.json"))
            .map_err(|e| NpcRuleError::Json(e.to_string()))?;
    let quest = "oteryn:quest.authored.mystery_of_the_valley_quest";
    let source = "oteryn-authored:chosen-recipe:mystery-of-the-valley-quest:authored-r1";
    document["schema"] = serde_json::json!(2);
    document["quest"] = serde_json::json!(quest);
    for group in ["tracks", "rules"] {
        for row in document[group]
            .as_array_mut()
            .ok_or_else(|| NpcRuleError::Invalid("rows".into()))?
        {
            row["quest"] = serde_json::json!(quest);
            row["sources"] = serde_json::json!([source]);
        }
    }
    let encode = |value: &serde_json::Value| {
        serde_json::to_string(value).map_err(|e| NpcRuleError::Json(e.to_string()))
    };
    NpcRuleCatalog::from_json_documents(&[&encode(&document)?])?;
    for (schema, quest, provenance) in [
        (1, quest, source),
        (2, "oteryn:quest.hero_of_rathleton_quest", source),
        (
            2,
            quest,
            "oteryn-authored:chosen-recipe:unrelated:authored-r1",
        ),
        (
            2,
            quest,
            "https://tibia.fandom.com/wiki/Mystery_of_the_Valley_Quest",
        ),
    ] {
        let mut invalid = document.clone();
        invalid["schema"] = serde_json::json!(schema);
        invalid["quest"] = serde_json::json!(quest);
        invalid["rules"][0]["sources"] = serde_json::json!([provenance]);
        assert!(NpcRuleCatalog::from_json_documents(&[&encode(&invalid)?]).is_err());
    }
    // The original source-only schema remains valid and keeps its digest contract.
    NpcRuleCatalog::from_json_documents(&[include_str!("test-fixtures/hero_greeting.json")])?;
    Ok(())
}

#[test]
fn mystery_access_source_transitions_preserve_their_native_effects() -> Result<(), String> {
    let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|e| format!("{e:?}"))?;
    for key in [
        "oteryn:quest-transition/quest/u8_0/the_ice_islands/mission06/npc_1",
        "oteryn:quest-transition/quest/u8_54/the_new_frontier/mission08/movement_1",
    ] {
        let transition = loaded
            .catalogue()
            .transition(key)
            .ok_or_else(|| format!("missing {key}"))?;
        assert_eq!(transition.effects.len(), 1);
        if key.contains("mission08") {
            assert_eq!(
                transition.effects[0].effect,
                crate::quest::QuestEffectKind::Computed
            );
        } else {
            assert_eq!(
                transition.effects[0].effect,
                crate::quest::QuestEffectKind::Set(1)
            );
        }
    }
    let access = loaded
        .catalogue()
        .transition("oteryn:quest-transition/quest/u8_54/the_new_frontier/questline/action_2")
        .ok_or("native prison secret-door event")?;
    assert_eq!(
        access.effects[0].from,
        crate::quest::QuestComparison::Lt(23)
    );
    assert_eq!(
        access.effects[0].effect,
        crate::quest::QuestEffectKind::Set(23)
    );
    Ok(())
}

#[test]
fn durable_outfit_exchange_uses_owned_snapshot_and_keeps_unknown_effects_closed()
-> Result<(), NpcRuleError> {
    let mut rule = fixture_rule(
        "outfit",
        serde_json::json!([
            {"kind":"take_item","item":"oteryn:item.tibia.i5890","count":1},
            {"kind":"outfit_addon","look_type":128,"addon":1},
            {"kind":"set","track":"oteryn:quest-progress/test/value","value":1}
        ]),
    );
    rule["guards"] = serde_json::json!([{"kind":"outfit","look_type":128,"addon":0}]);
    let catalogue = fixture_catalog(&fixture_document(vec![rule.clone()]))?;
    let mut facts = Facts::empty();
    facts.inventory.items.insert(
        NpcItemKey {
            item: "oteryn:item.tibia.i5890".into(),
            subtype: None,
        },
        1,
    );
    assert!(
        catalogue
            .plan_item_exchange(&facts.input("oteryn:npc.test", "mission", 0))?
            .is_none()
    );
    facts.outfits.insert(128, 0);
    let plan = catalogue
        .plan_item_exchange(&facts.input("oteryn:npc.test", "mission", 0))?
        .ok_or_else(|| NpcRuleError::Invalid("missing outfit hand-in".into()))?;
    assert_eq!(plan.track_changes.len(), 1);
    assert!(plan.effects.iter().any(|effect| matches!(
        effect,
        NpcRuleEffect::OutfitAddon {
            look_type: 128,
            addon: 1
        }
    )));
    rule["effects"]
        .as_array_mut()
        .ok_or_else(|| NpcRuleError::Invalid("effects".into()))?
        .push(serde_json::json!({"kind":"give_money","amount":1}));
    assert!(
        fixture_catalog(&fixture_document(vec![rule]))?
            .plan_item_exchange(&facts.input("oteryn:npc.test", "mission", 0))
            .is_err()
    );
    Ok(())
}

fn grants_outfit(plan: Option<NpcRulePlan>) -> bool {
    plan.is_some_and(|plan| {
        plan.effects.iter().any(|effect| {
            matches!(
                effect,
                NpcRuleEffect::Outfit { .. } | NpcRuleEffect::OutfitAddon { .. }
            )
        })
    })
}

#[test]
fn native_yalahar_outfit_branch_has_a_durable_source_plan() -> Result<(), NpcRuleError> {
    let mut facts = Facts::empty();
    facts.tracks.insert(
        "oteryn:quest-progress/quest/u8_4/in_service_of_yalahar/questline".into(),
        52,
    );
    let runtime = NpcRuleCatalog::runtime()?;
    // The outfit needs a current Premium account.
    let mut input = facts.input("oteryn:npc.palimuth", "mission", 0);
    assert!(!grants_outfit(runtime.plan_outfit_exchange(&input)?));
    input.premium_current = true;
    let plan = runtime
        .plan_outfit_exchange(&input)?
        .ok_or_else(|| NpcRuleError::Invalid("missing native outfit branch".into()))?;
    assert_eq!(
        plan.selected_rule_keys,
        vec!["oteryn:quest-npc/in_service_of_yalahar_quest/palimuth/conversation-244-27-1-1"]
    );
    assert_eq!(plan.track_changes.len(), 3);
    assert_eq!(
        plan.effects
            .iter()
            .filter(|effect| matches!(effect, NpcRuleEffect::Outfit { .. }))
            .count(),
        2
    );
    Ok(())
}

#[test]
fn native_yalahar_addon_branch_takes_the_crest_and_grants_the_side_achievement()
-> Result<(), NpcRuleError> {
    const TRACKS: &str = "oteryn:quest-progress/quest/u8_4/in_service_of_yalahar";
    const CREST: &str = "oteryn:item.tibia.i9041";
    const BLOOD_BROTHERS: &str = "oteryn:quest-progress/quest/u8_4/blood_brothers/mission10";
    for (side, title) in [(1, "Yalahari of Wisdom"), (2, "Yalahari of Power")] {
        let mut facts = Facts::empty();
        facts.tracks.insert(format!("{TRACKS}/questline"), 54);
        facts.tracks.insert(format!("{TRACKS}/side_decision"), side);
        facts.tracks.insert(BLOOD_BROTHERS.into(), 1);
        facts.inventory.items.insert(
            NpcItemKey {
                item: CREST.into(),
                subtype: None,
            },
            1,
        );
        let runtime = NpcRuleCatalog::runtime()?;
        // The addon needs a current Premium account and the tenth Blood Brothers mission.
        let mut input = facts.input("oteryn:npc.palimuth", "yes", 6);
        input.premium_current = true;
        assert!(!grants_outfit(runtime.plan_outfit_exchange(&input)?));
        facts.tracks.insert(BLOOD_BROTHERS.into(), 2);
        let mut input = facts.input("oteryn:npc.palimuth", "yes", 6);
        assert!(!grants_outfit(runtime.plan_outfit_exchange(&input)?));
        input.premium_current = true;
        let plan = runtime
            .plan_outfit_exchange(&input)?
            .ok_or_else(|| NpcRuleError::Invalid("missing native addon branch".into()))?;
        assert_eq!(
            plan.effects
                .iter()
                .filter(|effect| matches!(effect, NpcRuleEffect::TakeItem { item, count: 1, .. } if item == CREST))
                .count(),
            1
        );
        assert!(
            plan.effects.iter().any(
                |effect| matches!(effect, NpcRuleEffect::Achievement { name } if name == title)
            )
        );
    }
    Ok(())
}

#[test]
fn live_eligibility_guards_refuse_below_level_wrong_vocation_and_expired_premium()
-> Result<(), NpcRuleError> {
    let mut rule = fixture_rule(
        "live_eligibility",
        serde_json::json!([
            {"kind":"set","track":"oteryn:quest-progress/test/value","value":1}
        ]),
    );
    rule["guards"] = serde_json::json!([
        {"kind":"level","op":"ge","value":80},
        {"kind":"vocation","value":"oteryn:vocation.knight"},
        {"kind":"premium","value":true}
    ]);
    let catalog = fixture_catalog(&fixture_document(vec![rule]))?;
    let facts = Facts::empty();
    for (level, vocation, premium, accepted) in [
        (79, "oteryn:vocation.knight", true, false),
        (80, "oteryn:vocation.druid", true, false),
        (80, "oteryn:vocation.knight", false, false),
        (80, "oteryn:vocation.knight", true, true),
    ] {
        let mut input = facts.input("oteryn:npc.test", "mission", 0);
        input.level = level;
        input.vocation = vocation;
        input.premium_current = premium;
        assert_eq!(catalog.plan_storage(&input)?.is_some(), accepted);
    }
    Ok(())
}

#[test]
fn elemental_spheres_live_eligibility_selects_each_source_vocation_reward()
-> Result<(), NpcRuleError> {
    let catalog = NpcRuleCatalog::runtime()?;
    let track = "oteryn:quest-progress/elemental_spheres/quest_line";
    for (vocation, reward) in [
        ("sorcerer", 8039),
        ("druid", 8041),
        ("paladin", 8025),
        ("knight", 8055),
    ] {
        let mut facts = Facts::empty();
        facts.tracks.insert(track.into(), 2);
        facts.inventory.items.insert(
            NpcItemKey {
                item: "oteryn:item.tibia.i954".into(),
                subtype: None,
            },
            1,
        );
        let key = format!("oteryn:vocation.{vocation}");
        let mut input = facts.input("oteryn:npc.arkulius", "mission", 0);
        input.vocation = &key;
        input.level = 80;
        input.premium_current = true;
        let plan = catalog
            .plan_item_exchange(&input)?
            .ok_or_else(|| NpcRuleError::Invalid("missing sphere reward".into()))?;
        assert!(plan.effects.iter().any(|effect| matches!(effect,
            NpcRuleEffect::GiveItem {item,count:1,..} if item == &format!("oteryn:item.tibia.i{reward}"))));
        assert!(plan.track_changes.iter().any(|change| change.after == 3));
        input.premium_current = false;
        assert!(catalog.plan_item_exchange(&input)?.is_none());
    }
    Ok(())
}

#[test]
fn m54_source_completion_does_not_complete_shared_canonical_quest() -> Result<(), NpcRuleError> {
    let marker = "oteryn:quest-progress/source-completion/test_npc/rook";
    let rule = fixture_rule(
        "rook",
        serde_json::json!([
            {"kind":"complete_source", "track":marker}
        ]),
    );
    let mut document = fixture_document(vec![rule]);
    document["tracks"][0]["key"] = marker.into();
    document["tracks"][0]["initial"] = 0.into();
    document["tracks"][0]["min"] = 0.into();
    document["tracks"][0]["max"] = 1.into();
    let catalog = fixture_catalog(&document)?;
    let mut facts = Facts::empty();
    facts.tracks.insert(
        "oteryn:quest-progress/source-completion/test_npc/mainland".into(),
        1,
    );
    let plan = catalog
        .plan_storage(&facts.input("oteryn:npc.test", "mission", 0))?
        .ok_or_else(|| NpcRuleError::Invalid("source completion plan".into()))?;
    assert!(!plan.completes);
    assert_eq!(
        plan.track_changes,
        vec![NpcTrackChange {
            key: marker.into(),
            before: 0,
            after: 1
        }]
    );
    facts.tracks.insert(marker.into(), 1);
    assert!(
        catalog
            .plan_storage(&facts.input("oteryn:npc.test", "mission", 0))?
            .is_none()
    );
    document["rules"][0]["completes"] = true.into();
    assert!(fixture_catalog(&document).is_err());
    document["rules"][0]["completes"] = false.into();
    document["rules"][0]["effects"][0]["track"] = "oteryn:quest-progress/test/value".into();
    assert!(fixture_catalog(&document).is_err());
    Ok(())
}

#[test]
fn m54_citizen_source_aliases_require_both_local_sagas() -> Result<(), NpcRuleError> {
    let runtime = NpcRuleCatalog::runtime()?;
    let loaded = super::super::loader::load_embedded_quest_state("m54-source-sagas")
        .map_err(|e| NpcRuleError::Invalid(format!("{e:?}")))?;
    let native = loaded.catalogue();
    let prefix = "oteryn:quest-progress/quest/u7_8/";
    let mut facts = Facts::empty();
    for (track, value) in [
        ("citizen_outfits/addon_backpack", 3),
        ("citizen_outfits/addon_hat", 2),
        ("citizen_outfits_rook/addon_backpack_rook", 0),
        ("citizen_outfits_rook/addon_hat_rook", 0),
    ] {
        facts.tracks.insert(format!("{prefix}{track}"), value);
    }
    for npc in ["oteryn:npc.lubo", "oteryn:npc.hanna", "oteryn:npc.amber"] {
        let admitted = runtime
            .admitted_for_npc(npc, native)?
            .ok_or_else(|| NpcRuleError::Invalid(format!("missing Citizen alias {npc}")))?;
        let plan = admitted.plan_storage(&facts.input(npc, "addon", 0))?;
        if npc == "oteryn:npc.amber" {
            assert!(plan.is_none());
        } else {
            let plan = plan.ok_or_else(|| NpcRuleError::Invalid("mainland proof".into()))?;
            assert!(!plan.completes);
            assert_eq!(plan.quest, "oteryn:quest.outfit_and_addon_quests");
            assert_eq!(
                plan.track_changes[0].key,
                "oteryn:quest-progress/source-completion/outfit_and_addon_quests/citizen-mainland"
            );
        }
    }
    facts.tracks.insert(
        format!("{prefix}citizen_outfits_rook/addon_backpack_rook"),
        3,
    );
    let rook = runtime
        .admitted_for_npc("oteryn:npc.amber", native)?
        .ok_or_else(|| NpcRuleError::Invalid("Rook source".into()))?;
    assert!(
        rook.plan_storage(&facts.input("oteryn:npc.amber", "addon", 0))?
            .is_none()
    );
    facts
        .tracks
        .insert(format!("{prefix}citizen_outfits_rook/addon_hat_rook"), 2);
    let plan = rook
        .plan_storage(&facts.input("oteryn:npc.amber", "addon", 0))?
        .ok_or_else(|| NpcRuleError::Invalid("Rook proof".into()))?;
    assert!(!plan.completes);
    assert_eq!(
        plan.track_changes[0].key,
        "oteryn:quest-progress/source-completion/outfit_and_addon_quests/citizen-rook"
    );
    Ok(())
}

#[test]
fn measurements_offer_reopens_at_the_stored_deadline() -> Result<(), NpcRuleError> {
    let catalogue = NpcRuleCatalog::runtime()?;
    let mut facts = Facts::empty();
    let prefix = "oteryn:quest-progress/quest/u11_50/dangerous_depths/gnomes/";
    facts.tracks.insert(format!("{prefix}measurements"), 2);
    facts
        .tracks
        .insert(format!("{prefix}time_task_measurements"), 1_700_000_000);
    let mut input = facts.input("oteryn:npc.gnomus", "measurements", 0);
    input.now_epoch_seconds -= 1;
    let cooldown = catalogue
        .plan(&input)?
        .ok_or_else(|| NpcRuleError::Invalid("missing measurements cooldown".into()))?;
    assert_eq!(cooldown.next_topic, 1);
    input.now_epoch_seconds += 1;
    let offer = catalogue
        .plan(&input)?
        .ok_or_else(|| NpcRuleError::Invalid("missing measurements restart".into()))?;
    assert_eq!(offer.next_topic, 2);
    assert!(offer.track_changes.is_empty());
    Ok(())
}

#[test]
fn subterranean_life_accepts_reports_and_restarts() -> Result<(), NpcRuleError> {
    let catalogue = NpcRuleCatalog::runtime()?;
    let mut facts = Facts::empty();
    let prefix = "oteryn:quest-progress/quest/u11_50/dangerous_depths/dwarves/";
    let npc = "oteryn:npc.klom_stonecutter";
    let offer = catalogue
        .plan(&facts.input(npc, "subterraneans", 0))?
        .ok_or_else(|| NpcRuleError::Invalid("missing Subterranean Life offer".into()))?;
    let mut confirm = facts.input(npc, "yes", offer.next_topic);
    assert!(catalogue.plan(&confirm)?.is_none());
    confirm.premium_current = true;
    confirm.level = 99;
    assert!(catalogue.plan(&confirm)?.is_none());
    confirm.level = 100;
    let accept = catalogue
        .plan(&confirm)?
        .ok_or_else(|| NpcRuleError::Invalid("missing Subterranean Life acceptance".into()))?;
    for change in accept.track_changes {
        facts.tracks.insert(change.key, change.after);
    }
    assert_eq!(facts.tracks.get(&format!("{prefix}subterranean")), Some(&1));
    assert_eq!(facts.tracks.get(&format!("{prefix}organisms")), Some(&0));
    facts.tracks.insert(format!("{prefix}organisms"), 50);
    let report = catalogue
        .plan(&facts.input(npc, "subterraneans", accept.next_topic))?
        .ok_or_else(|| NpcRuleError::Invalid("missing Subterranean Life report".into()))?;
    assert!(report.effects.iter().any(|effect| matches!(effect,
        NpcRuleEffect::GiveItem { item, count: 1, .. } if item == "oteryn:item.tibia.i27654")));
    for change in report.track_changes {
        facts.tracks.insert(change.key, change.after);
    }
    assert_eq!(facts.tracks.get(&format!("{prefix}subterranean")), Some(&2));
    assert_eq!(facts.tracks.get(&format!("{prefix}points")), Some(&1));
    let mut input = facts.input(npc, "subterraneans", report.next_topic);
    input.now_epoch_seconds += 71_999;
    let cooldown = catalogue
        .plan(&input)?
        .ok_or_else(|| NpcRuleError::Invalid("missing cooldown".into()))?;
    assert_eq!(cooldown.next_topic, 1);
    input.now_epoch_seconds += 1;
    let restart = catalogue
        .plan(&input)?
        .ok_or_else(|| NpcRuleError::Invalid("missing restart".into()))?;
    assert_eq!(restart.next_topic, offer.next_topic);
    Ok(())
}

#[test]
fn spike_tasks_enforce_level_attempt_and_report_cooldown() -> Result<(), NpcRuleError> {
    let catalogue = NpcRuleCatalog::runtime()?;
    let prefix = "oteryn:quest-progress/quest/u10_20/spike_task_quest/";
    for (npc, task, word, report_word, level, goal, xp) in [
        ("gnomilly", "upper_mound", "release", "release", 25, 1, 1000),
        ("gnomilly", "upper_track", "track", "tracking", 25, 3, 1000),
        ("gnombold", "middle_nest", "nests", "nests", 50, 8, 2000),
        (
            "gnomargery",
            "lower_parcel",
            "deliver",
            "delivery",
            80,
            4,
            3500,
        ),
        (
            "gnomargery",
            "lower_lava",
            "temperature",
            "temperature",
            80,
            1,
            3500,
        ),
        ("gnomilly", "upper_kill", "kill", "killing", 25, 7, 1000),
        ("gnombold", "middle_kill", "kill", "killing", 50, 7, 2000),
        ("gnomargery", "lower_kill", "kill", "kill", 80, 7, 3500),
        (
            "gnomilly",
            "upper_pacifier",
            "pacifiers",
            "pacifiers",
            25,
            7,
            1000,
        ),
        (
            "gnombold",
            "middle_mushroom",
            "fertilise",
            "fertilisation",
            50,
            4,
            2000,
        ),
        (
            "gnombold",
            "middle_charge",
            "charges",
            "charges",
            50,
            3,
            2000,
        ),
    ] {
        let mut facts = Facts::empty();
        let npc = format!("oteryn:npc.{npc}");
        let stage = format!("{prefix}spike_{task}_main");
        let mut request = facts.input(&npc, word, 0);
        request.level = level;
        let offer = catalogue
            .plan(&request)?
            .ok_or_else(|| NpcRuleError::Invalid(format!("missing {task} offer")))?;
        assert_ne!(offer.next_topic, 0);
        request.level -= 1;
        let refusal = catalogue
            .plan(&request)?
            .ok_or_else(|| NpcRuleError::Invalid("missing level refusal".into()))?;
        assert_eq!(refusal.next_topic, 0);
        assert!(refusal.track_changes.is_empty());
        assert!(refusal.reply[0].contains("required"));
        let mut confirm = facts.input(&npc, "yes", offer.next_topic);
        confirm.level = level;
        let start = catalogue
            .plan(&confirm)?
            .ok_or_else(|| NpcRuleError::Invalid(format!("missing {task} acceptance")))?;
        assert!(
            start
                .track_changes
                .iter()
                .any(|change| change.key == stage && change.after == 0)
        );
        if task == "lower_parcel" {
            let parcels: Vec<_> = start
                .effects
                .iter()
                .filter_map(|effect| match effect {
                    NpcRuleEffect::GiveItem { item, count, .. }
                        if item == "oteryn:item.tibia.i19219" =>
                    {
                        Some(*count)
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(parcels, [4]);
        }
        facts.tracks.insert(stage.clone(), goal);
        let report = catalogue
            .plan(&facts.input(&npc, &format!("report {report_word}"), 0))?
            .ok_or_else(|| NpcRuleError::Invalid("missing report prompt".into()))?;
        let result = catalogue
            .plan(&facts.input(&npc, report_word, report.next_topic))?
            .ok_or_else(|| NpcRuleError::Invalid(format!("missing {task} report")))?;
        assert!(
            result
                .effects
                .contains(&NpcRuleEffect::Experience { amount: xp })
        );
        assert!(
            result
                .track_changes
                .iter()
                .any(|change| change.key == stage && change.after == -1)
        );
        for change in result.track_changes {
            facts.tracks.insert(change.key, change.after);
        }
        let mut request = facts.input(&npc, word, 0);
        request.level = level;
        request.now_epoch_seconds += 3600;
        request.level -= 1;
        let cooldown = catalogue
            .plan(&request)?
            .ok_or_else(|| NpcRuleError::Invalid("missing cooldown".into()))?;
        assert!(cooldown.reply[0].contains("19 hours"));
        request.level += 1;
        request.now_epoch_seconds += 19 * 3600;
        assert_eq!(
            catalogue.plan(&request)?.map(|plan| plan.next_topic),
            Some(0)
        );
        request.now_epoch_seconds += 1;
        assert_eq!(
            catalogue.plan(&request)?.map(|plan| plan.next_topic),
            Some(offer.next_topic)
        );
    }
    Ok(())
}

#[test]
fn spike_pending_selections_and_report_answers_follow_the_conversation() -> Result<(), NpcRuleError>
{
    let catalogue = NpcRuleCatalog::runtime()?;
    let facts = Facts::empty();
    let talk = |npc, message, topic| {
        let mut input = facts.input(npc, message, topic);
        input.level = 25;
        catalogue
            .plan(&input)?
            .ok_or_else(|| NpcRuleError::Invalid(format!("missing {message}")))
    };
    let gnomilly = "oteryn:npc.gnomilly";
    let first = talk(gnomilly, "pacifiers", 0)?;
    let second = talk(gnomilly, "kill", first.next_topic)?;
    let menu = talk(gnomilly, "mission", second.next_topic)?;
    assert_eq!(menu.next_topic, second.next_topic);
    let start = talk(gnomilly, "yes", menu.next_topic)?;
    assert!(
        start
            .track_changes
            .iter()
            .any(|change| change.key.ends_with("/spike_upper_kill_main") && change.after == 0)
    );
    for (npc, word) in [
        (gnomilly, "release"),
        (gnomilly, "tracking"),
        ("oteryn:npc.gnombold", "nests"),
        ("oteryn:npc.gnomargery", "delivery"),
        ("oteryn:npc.gnomargery", "temperature"),
    ] {
        let prompt = talk(npc, "report killing", 0)?;
        assert!(prompt.reply[0].contains(word));
        let result = talk(npc, word, prompt.next_topic)?;
        assert_eq!(result.reply, ["You have not started that mission."]);
        assert_eq!(result.next_topic, 0);
        let invalid = talk(npc, "unrelated", prompt.next_topic)?;
        assert_eq!(invalid.reply, ["That's not a valid mission name."]);
        assert_eq!(invalid.next_topic, 0);
    }
    Ok(())
}

#[test]
fn spike_report_menu_answers_are_known_for_every_gnome() -> Result<(), NpcRuleError> {
    let source = NpcRuleCatalog::runtime()?;
    for (npc, answer) in [
        ("oteryn:npc.gnomargery", "undercover"),
        ("oteryn:npc.gnomilly", "pacifiers"),
        ("oteryn:npc.gnombold", "fertilisation"),
        ("oteryn:npc.gnombold", "Charges"),
    ] {
        assert!(source.answers_spike_report(npc, answer), "{npc} {answer}");
    }
    assert!(!source.answers_spike_report("oteryn:npc.gnomargery", "yes"));
    assert!(!source.answers_spike_report("oteryn:npc.sterling", "undercover"));
    Ok(())
}

#[test]
fn spike_undercover_counts_each_contact_once_per_server_run() -> Result<(), NpcRuleError> {
    let catalogue = NpcRuleCatalog::runtime()?;
    let mut facts = Facts::empty();
    let stage = "oteryn:quest-progress/quest/u10_20/spike_task_quest/spike_lower_undercover_main";
    facts.tracks.insert(stage.into(), 0);
    for (index, npc) in [
        "oteryn:npc.a_drillworm",
        "oteryn:npc.a_vulcongra",
        "oteryn:npc.a_lost_thrower",
    ]
    .into_iter()
    .enumerate()
    {
        let mut hello = facts.input(npc, "hi", 0);
        hello.trigger = NpcRuleTrigger::Greet;
        let report = catalogue
            .plan(&hello)?
            .ok_or_else(|| NpcRuleError::Invalid("undercover contact missing".into()))?;
        assert!(
            report
                .track_changes
                .iter()
                .any(|change| change.key == stage && change.after == index as i64 + 1)
        );
        for change in report.track_changes {
            facts.tracks.insert(change.key, change.after);
        }
        let mut hello = facts.input(npc, "hi", 0);
        hello.trigger = NpcRuleTrigger::Greet;
        assert!(catalogue.plan(&hello)?.is_none());
    }
    // A later acceptance resets the report counter while keeping the same contacts.
    facts.tracks.insert(stage.into(), 0);
    let mut repeat = facts.input("oteryn:npc.a_drillworm", "hi", 0);
    repeat.trigger = NpcRuleTrigger::Greet;
    assert!(catalogue.plan(&repeat)?.is_none());
    for npc in [
        "oteryn:npc.a_behemoth",
        "oteryn:npc.a_lost_husher",
        "oteryn:npc.a_nightmare_scion",
        "oteryn:npc.a_wyrm",
    ] {
        let mut hello = facts.input(npc, "hi", 0);
        hello.trigger = NpcRuleTrigger::Greet;
        let report = catalogue
            .plan(&hello)?
            .ok_or_else(|| NpcRuleError::Invalid(format!("missing undercover contact {npc}")))?;
        assert!(
            report
                .track_changes
                .iter()
                .any(|c| c.key == stage && c.after == 1)
        );
    }
    Ok(())
}

#[test]
fn dangerous_depths_offers_reset_the_distinct_survey_flags() -> Result<(), NpcRuleError> {
    let catalogue = NpcRuleCatalog::runtime()?;
    let prefix = "oteryn:quest-progress/quest/u11_50/dangerous_depths/gnomes/";
    let npc = "oteryn:npc.gnomus";
    for (name, counter, source, flags) in [
        (
            "measurements",
            "location_count",
            "gnome_chart_chest",
            &[
                "location_a",
                "location_b",
                "location_c",
                "location_d",
                "location_e",
            ][..],
        ),
        (
            "charting",
            "charting_count",
            "gnome_chart_paper",
            &[
                "old_gate",
                "lost_ruin",
                "the_gaze",
                "outpost",
                "bastion",
                "broken_tower",
            ][..],
        ),
    ] {
        let mut facts = Facts::empty();
        facts.tracks.insert(format!("{prefix}{name}"), 2);
        facts
            .tracks
            .insert(format!("{prefix}time_task_{name}"), 1_700_000_000);
        for flag in flags {
            facts.tracks.insert(format!("{prefix}{flag}"), 1);
        }
        let offer = catalogue
            .plan(&facts.input(npc, name, 0))?
            .ok_or_else(|| NpcRuleError::Invalid(format!("missing {name} offer")))?;
        let mut confirm = facts.input(npc, "yes", offer.next_topic);
        assert!(catalogue.plan(&confirm)?.is_none());
        confirm.premium_current = true;
        confirm.level = 99;
        assert!(catalogue.plan(&confirm)?.is_none());
        confirm.level = 100;
        let accepted = catalogue
            .plan(&confirm)?
            .ok_or_else(|| NpcRuleError::Invalid(format!("missing {name} acceptance")))?;
        for (key, expected) in [(name, 1), (counter, 0), (source, 1)]
            .into_iter()
            .chain(flags.iter().map(|flag| (*flag, 0)))
        {
            assert!(
                accepted.track_changes.iter().any(
                    |change| change.key == format!("{prefix}{key}") && change.after == expected
                ),
                "{key}"
            );
        }
    }
    Ok(())
}

#[test]
fn gnomus_charting_bonus_plans_two_separate_jar_outputs() -> Result<(), NpcRuleError> {
    let catalogue = NpcRuleCatalog::runtime()?;
    let mut facts = Facts::empty();
    let prefix = "oteryn:quest-progress/quest/u11_50/dangerous_depths/gnomes/";
    facts.tracks.insert(format!("{prefix}charting"), 1);
    facts.tracks.insert(format!("{prefix}charting_count"), 6);
    let report = catalogue
        .plan(&facts.input("oteryn:npc.gnomus", "charting", 0))?
        .ok_or_else(|| NpcRuleError::Invalid("missing charting report".into()))?;
    assert!(report.track_changes.iter().any(|change| {
        change.key == format!("{prefix}points") && change.before == 0 && change.after == 2
    }));
    let gifts: Vec<_> = report
        .effects
        .iter()
        .filter_map(|effect| match effect {
            NpcRuleEffect::GiveItem { item, count, .. } => Some((item.as_str(), *count)),
            _ => None,
        })
        .collect();
    assert_eq!(gifts, [("oteryn:item.tibia.i27654", 1); 2]);
    Ok(())
}

#[test]
fn completed_regional_hunts_route_reports_to_the_reward_owner() -> Result<(), NpcRuleError> {
    let rules = NpcRuleCatalog::runtime()?;
    let loaded = crate::quest::loader::load_embedded_quest_state("regional-hunt-dialogue")
        .map_err(|error| NpcRuleError::Invalid(format!("{error:?}")))?;
    let offered = crate::quest::reward_callbacks::offered_for(loaded.catalogue())
        .map_err(NpcRuleError::Invalid)?;
    for (npc, hunt, quota, messages) in [
        ("oteryn:npc.budrik", "minotaurs", 5000, ["mission", "quest"]),
        (
            "oteryn:npc.malor",
            "blue-djinns",
            500,
            ["task", "I finished the task"],
        ),
        (
            "oteryn:npc.gabel",
            "green-djinns",
            500,
            ["task", "I finished the task"],
        ),
        (
            "oteryn:npc.lugri",
            "necromancers",
            4000,
            ["task", "I finished the task"],
        ),
    ] {
        let phase = format!("oteryn:quest-progress/hunting-tasks/{hunt}/phase");
        let count = format!("oteryn:quest-progress/hunting-tasks/{hunt}/count");
        let tracks = BTreeMap::from([(phase.clone(), 1), (count.clone(), quota)]);
        let input = NpcRuleInput {
            npc,
            trigger: NpcRuleTrigger::Say,
            message: "task",
            player_name: None,
            topic: 0,
            tracks: &tracks,
            inventory: &NpcInventorySnapshot::default(),
            now_epoch_seconds: 1_700_000_000,
            calendar_month: 11,
            premium_current: false,
            level: 100,
            vocation: "oteryn:vocation.knight",
            sex: 0,
            outfits: &BTreeMap::new(),
        };
        let admitted = rules
            .admitted_for_npc(npc, loaded.catalogue())?
            .ok_or_else(|| NpcRuleError::Invalid(format!("missing hunt programme: {hunt}")))?;
        let key = format!("oteryn:quest-reward/hunting-tasks/{hunt}/report");
        let callback = offered
            .iter()
            .find(|callback| callback.key == key)
            .ok_or(NpcRuleError::Invalid(key))?;
        assert_eq!(callback.npc, npc);
        assert_eq!(i32::from(callback.topic), input.topic);
        assert!(callback.storage.iter().any(|state| {
            state.track == phase && state.minimum == 1 && state.maximum == 1 && state.set == 2
        }));
        assert!(callback.storage.iter().any(|state| {
            state.track == count
                && state.minimum == quota
                && state.maximum == quota
                && state.preserve
        }));
        for message in messages {
            let input = NpcRuleInput { message, ..input };
            assert!(
                admitted.plan_storage(&input)?.is_none(),
                "{hunt}: {message}"
            );
            assert!(callback.matches_keyword(message), "{hunt}: {message}");
        }
    }
    Ok(())
}

#[test]
fn tarun_program_and_remains_share_loaded_adventurers_guild_tracks() -> Result<(), String> {
    let catalogue = crate::quest::loader::load_embedded_quest_state("lost-brother")
        .map_err(|error| format!("{error:?}"))?;
    let source = NpcRuleCatalog::runtime().map_err(|error| error.to_string())?;
    let program = source
        .program("oteryn:quest.adventurers_guild")
        .ok_or("Tarun runtime program")?;
    let remains = catalogue
        .catalogue()
        .transition("oteryn:quest-callback/the-lost-brother-remains")
        .ok_or("remains transition")?;
    assert_eq!(program.document.quest, remains.quest);
    let track = &remains.effects.first().ok_or("remains track write")?.track;
    let writes = program
        .document
        .rules
        .iter()
        .flat_map(|rule| &rule.effects)
        .filter_map(|effect| match effect {
            NpcRuleEffect::Set {
                track: written,
                value,
            } if written == track => Some(*value),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(writes, [3, 1]);
    Ok(())
}

#[test]
fn troll_sabotage_source_topics_award_necklace_and_exchange_it_for_rope() -> Result<(), NpcRuleError>
{
    let catalogue = NpcRuleCatalog::runtime()?;
    let track = "oteryn:quest-progress/quest/u8_2/troll_sabotage_quest/questline";
    let chief = "oteryn:npc.chief_grarkharok";
    let jerom = "oteryn:npc.jerom";
    let mut facts = Facts::empty();
    let plan =
        |facts: &Facts, npc, message, topic| catalogue.plan(&facts.input(npc, message, topic));
    assert!(plan(&facts, chief, "kill", 0)?.is_none());
    facts.tracks.insert(track.into(), 1);
    for (message, old, new) in [("kill", 0, 1), ("lady", 1, 2), ("yes", 2, 3)] {
        let next = plan(&facts, chief, message, old)?
            .ok_or_else(|| NpcRuleError::Invalid(format!("missing Chief topic {message}")))?;
        assert_eq!(next.next_topic, new);
    }
    let necklace = plan(&facts, chief, "Griselda", 3)?
        .ok_or_else(|| NpcRuleError::Invalid("missing necklace plan".into()))?;
    assert_eq!(necklace.track_changes[0].after, 2);
    assert!(necklace.effects.iter().any(|effect| matches!(
        effect, NpcRuleEffect::GiveItem { item, count: 1, subtype: None } if item == "oteryn:item.tibia.i7754"
    )));
    facts.tracks.insert(track.into(), 2);
    assert!(plan(&facts, jerom, "mission", 0)?.is_none());
    facts.inventory.items.insert(
        NpcItemKey {
            item: "oteryn:item.tibia.i7754".into(),
            subtype: None,
        },
        1,
    );
    let rope = plan(&facts, jerom, "quest", 0)?
        .ok_or_else(|| NpcRuleError::Invalid("missing rope plan".into()))?;
    assert_eq!(rope.track_changes[0].after, 3);
    assert!(rope.completes);
    assert!(rope.effects.iter().any(|effect| matches!(
        effect, NpcRuleEffect::GiveItem { item, count: 1, subtype: None } if item == "oteryn:item.tibia.i646"
    )));
    facts.tracks.insert(track.into(), 3);
    assert!(plan(&facts, jerom, "quest", 0)?.is_none());
    Ok(())
}

#[test]
fn ape_city_and_beginning_programs_are_admitted_by_the_production_loader()
-> Result<(), NpcRuleError> {
    let loaded = super::super::loader::load_embedded_quest_state("ape-city-and-beginning")
        .map_err(|error| NpcRuleError::Invalid(format!("{error:?}")))?;
    let source = NpcRuleCatalog::runtime()?;
    for npc in [
        "oteryn:npc.hairycles",
        "oteryn:npc.santiago",
        "oteryn:npc.zirella",
        "oteryn:npc.carlos",
    ] {
        assert!(
            source.admitted_for_npc(npc, loaded.catalogue())?.is_some(),
            "{npc}"
        );
    }
    Ok(())
}

#[test]
fn ape_city_final_report_requires_the_destroyed_monument() -> Result<(), NpcRuleError> {
    let loaded = super::super::loader::load_embedded_quest_state("ape-city-final-report")
        .map_err(|error| NpcRuleError::Invalid(format!("{error:?}")))?;
    let npc = "oteryn:npc.hairycles";
    let source = NpcRuleCatalog::runtime()?
        .admitted_for_npc(npc, loaded.catalogue())?
        .ok_or_else(|| NpcRuleError::Invalid("Hairycles".into()))?;
    let stage = "oteryn:quest-progress/quest/u7_6/the_ape_city/questline";
    let monument = "oteryn:quest-progress/quest/u7_6/the_ape_city/snake_destroyer";
    let mut facts = Facts::empty();
    facts.tracks.insert(stage.into(), 17);
    let pending = source
        .plan_item_exchange(&facts.input(npc, "mission", 0))?
        .ok_or_else(|| NpcRuleError::Invalid("mission reminder".into()))?;
    assert!(pending.track_changes.is_empty());
    assert!(!pending.completes);

    facts.tracks.insert(monument.into(), 1);
    let finished = source
        .plan_item_exchange(&facts.input(npc, "mission", 0))?
        .ok_or_else(|| NpcRuleError::Invalid("mission report".into()))?;
    assert!(finished.completes);
    assert_eq!(finished.track_changes[0].key, stage);
    assert_eq!(finished.track_changes[0].after, 18);
    assert!(finished.effects.contains(&NpcRuleEffect::Achievement {
        name: "Friend of the Apes".into(),
    }));

    facts.tracks.insert(stage.into(), 18);
    let replay = source
        .plan_item_exchange(&facts.input(npc, "mission", 0))?
        .ok_or_else(|| NpcRuleError::Invalid("finished reply".into()))?;
    assert!(!replay.completes);
    assert!(replay.track_changes.is_empty());
    Ok(())
}

#[test]
fn beginning_reports_bind_three_legs_and_the_wood_delivery() -> Result<(), NpcRuleError> {
    let loaded = super::super::loader::load_embedded_quest_state("beginning-reports")
        .map_err(|error| NpcRuleError::Invalid(format!("{error:?}")))?;
    let source = NpcRuleCatalog::runtime()?;
    let npc = "oteryn:npc.santiago";
    let program = source
        .admitted_for_npc(npc, loaded.catalogue())?
        .ok_or_else(|| NpcRuleError::Invalid("Santiago".into()))?;
    let mut facts = Facts::empty();
    facts.tracks.insert(
        "oteryn:quest-progress/quest/u8_2/the_beginning_quest/santiago_npc_greet_storage".into(),
        6,
    );
    let leg = NpcItemKey {
        item: "oteryn:item.tibia.i7882".into(),
        subtype: None,
    };
    for count in [2, 3] {
        facts.inventory.items.insert(leg.clone(), count);
        let mut input = facts.input(npc, "hi", 0);
        input.trigger = NpcRuleTrigger::Greet;
        let plan = program
            .plan_item_exchange(&input)?
            .ok_or_else(|| NpcRuleError::Invalid("Santiago report".into()))?;
        assert_eq!(
            plan.effects
                .contains(&NpcRuleEffect::Experience { amount: 100 }),
            count == 3
        );
        assert_eq!(
            plan.inventory_after.items.get(&leg).copied().unwrap_or(0),
            if count == 3 { 0 } else { count }
        );
    }
    let npc = "oteryn:npc.zirella";
    let program = source
        .admitted_for_npc(npc, loaded.catalogue())?
        .ok_or_else(|| NpcRuleError::Invalid("Zirella".into()))?;
    for value in [6, 7] {
        facts.tracks.insert(
            "oteryn:quest-progress/quest/u8_2/the_beginning_quest/zirella_npc_greet_storage".into(),
            value,
        );
        let plan = program.plan_storage(&facts.input(npc, "yes", 8))?;
        assert_eq!(
            plan.is_some_and(|plan| {
                plan.effects
                    .contains(&NpcRuleEffect::Experience { amount: 50 })
                    && plan.track_changes.iter().all(|change| change.after == 8)
            }),
            value == 7
        );
    }
    Ok(())
}

#[test]
fn beginning_carlos_outfit_branch_completes_the_tutorial() -> Result<(), NpcRuleError> {
    let loaded = super::super::loader::load_embedded_quest_state("beginning-completion")
        .map_err(|error| NpcRuleError::Invalid(format!("{error:?}")))?;
    let npc = "oteryn:npc.carlos";
    let source = NpcRuleCatalog::runtime()?
        .admitted_for_npc(npc, loaded.catalogue())?
        .ok_or_else(|| NpcRuleError::Invalid("Carlos".into()))?;
    let greet = "oteryn:quest-progress/quest/u8_2/the_beginning_quest/carlos_npc_greet_storage";
    let log = "oteryn:quest-progress/quest/u8_2/the_beginning_quest/carlos_quest_log";
    let mut facts = Facts::empty();
    facts.tracks.insert(greet.into(), 1);
    facts.tracks.insert(log.into(), 1);
    assert!(
        source
            .plan_storage(&facts.input(npc, "outfit", 0))?
            .is_none()
    );
    let plan = source
        .plan_storage(&facts.input(npc, "outfit", 1))?
        .ok_or_else(|| NpcRuleError::Invalid("Carlos outfit branch".into()))?;
    assert!(plan.completes);
    assert_eq!(plan.track_changes.len(), 2);
    assert!(
        plan.track_changes
            .iter()
            .any(|change| change.key == greet && change.after == 8)
    );
    assert!(
        plan.track_changes
            .iter()
            .any(|change| change.key == log && change.after == 7)
    );
    Ok(())
}

#[test]
fn royal_bounacean_john_requires_preservation_base_entitlement_and_night()
-> Result<(), NpcRuleError> {
    let catalogue = NpcRuleCatalog::runtime()?;
    let inventory = NpcInventorySnapshot::default();
    let track = "oteryn:quest-progress/royal-bounacean-advisor/stage".to_owned();
    let owned = BTreeMap::from([(1436, 0)]);
    let empty = BTreeMap::new();
    for (stage, minute, outfits, eligible) in [
        (2, 59, &owned, false),
        (3, 59, &empty, false),
        (3, 44, &owned, false),
        (3, 45, &owned, true),
        (3, 14, &owned, true),
        (3, 15, &owned, false),
        (4, 59, &owned, false),
    ] {
        let plan = catalogue.plan_outfit_exchange(&NpcRuleInput {
            npc: "oteryn:npc.john_bounac",
            trigger: NpcRuleTrigger::Say,
            message: "Yselda",
            player_name: None,
            topic: 0,
            tracks: &BTreeMap::from([(track.clone(), stage)]),
            inventory: &inventory,
            now_epoch_seconds: minute * 60,
            calendar_month: 1,
            premium_current: true,
            level: 250,
            vocation: "",
            sex: 1,
            outfits,
        })?;
        assert_eq!(plan.is_some(), eligible, "stage={stage} minute={minute}");
        if let Some(plan) = plan {
            assert!(
                plan.effects
                    .iter()
                    .any(|effect| matches!(effect, NpcRuleEffect::OutfitAddon { addon: 1, .. }))
            );
        }
    }
    Ok(())
}

#[test]
fn measuring_tibia_dialogue_requires_named_milestones_and_grants_achievements()
-> Result<(), NpcRuleError> {
    use std::collections::BTreeSet;
    const QUEST: &str = "oteryn:quest.authored.measuring_tibia_quest";
    let source = NpcRuleCatalog::runtime()?;
    let program = source
        .program(QUEST)
        .ok_or_else(|| NpcRuleError::Invalid(QUEST.into()))?;
    let track = &program.document.tracks[0].key;
    let inventory = NpcInventorySnapshot::default();
    let outfits = BTreeMap::new();
    let plan = |message, topic, stage, completed_areas: Option<&BTreeSet<u32>>| {
        source
            .plan_outfit_exchange_with_areas(
                &NpcRuleInput {
                    npc: "oteryn:npc.charos",
                    trigger: NpcRuleTrigger::Say,
                    message,
                    player_name: None,
                    topic,
                    tracks: &BTreeMap::from([(track.clone(), stage)]),
                    inventory: &inventory,
                    now_epoch_seconds: 0,
                    calendar_month: 1,
                    premium_current: true,
                    level: 1,
                    vocation: "oteryn:vocation.none",
                    sex: 0,
                    outfits: &outfits,
                },
                completed_areas,
            )?
            .ok_or_else(|| NpcRuleError::Invalid("missing Charos branch".into()))
    };
    // Global transcript: outfit -> yes -> yes -> "ten, fifteen or twenty?".
    assert_eq!(plan("outfit", 0, 0, None)?.next_topic, 1);
    assert_eq!(plan("yes", 1, 0, None)?.next_topic, 2);
    let enrol = plan("yes", 2, 0, None)?;
    assert_eq!((enrol.next_topic, enrol.track_changes[0].after), (3, 1));
    assert!(plan("yes", 2, 2, None)?.track_changes.is_empty());
    for (stage, minimum, word) in [(1, 10, "ten"), (2, 15, "fifteen"), (3, 20, "twenty")] {
        let areas = program
            .document
            .rules
            .iter()
            .flat_map(|rule| &rule.guards)
            .find_map(|guard| match guard {
                NpcRuleGuard::CyclopediaAreas {
                    areas,
                    minimum: required,
                } if *required == minimum => Some(areas),
                _ => None,
            })
            .ok_or_else(|| NpcRuleError::Invalid("missing area milestone".into()))?;
        assert!(plan(word, 3, stage, None)?.track_changes.is_empty());
        let mut completed: BTreeSet<_> = areas[..minimum - 1].iter().copied().collect();
        completed.insert(1024);
        let short = plan(word, 3, stage, Some(&completed))?;
        assert!(short.track_changes.is_empty());
        assert!(short.reply[0].contains("not enough"));
        completed.insert(areas[minimum - 1]);
        let report = plan(word, 3, stage, Some(&completed))?;
        assert_eq!(report.track_changes[0].after, stage + 1);
        assert_eq!(report.completes, minimum == 20);
        assert_eq!(
            report
                .effects
                .iter()
                .filter(|effect| matches!(
                    effect,
                    NpcRuleEffect::Outfit { .. } | NpcRuleEffect::OutfitAddon { .. }
                ))
                .count(),
            2
        );
        let achievements: Vec<_> = report
            .effects
            .iter()
            .filter_map(|effect| match effect {
                NpcRuleEffect::Achievement { name } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            achievements,
            match stage {
                1 => vec!["Widely Travelled"],
                3 => vec!["Measuring the World"],
                _ => vec![],
            }
        );
        let gained = plan(word, 3, stage + 1, Some(&completed))?;
        assert!(
            gained
                .effects
                .iter()
                .all(|effect| matches!(effect, NpcRuleEffect::SetTopic { .. }))
        );
        assert!(gained.reply[0].contains("already gained"));
    }
    Ok(())
}

#[test]
fn measuring_tibia_reports_require_distinct_named_completed_areas() -> Result<(), NpcRuleError> {
    use std::collections::BTreeSet;
    const QUEST: &str = "oteryn:quest.authored.measuring_tibia_quest";
    let source = NpcRuleCatalog::runtime()?;
    let program = source
        .program(QUEST)
        .ok_or_else(|| NpcRuleError::Invalid(QUEST.into()))?;
    let track = &program.document.tracks[0].key;
    let inventory = NpcInventorySnapshot::default();
    let outfits = BTreeMap::new();
    let plan = |stage, completed_areas: Option<&BTreeSet<u32>>| {
        source
            .plan_outfit_exchange_with_areas(
                &NpcRuleInput {
                    npc: "oteryn:npc.charos",
                    trigger: NpcRuleTrigger::Say,
                    message: "report",
                    player_name: None,
                    topic: 0,
                    tracks: &BTreeMap::from([(track.clone(), stage)]),
                    inventory: &inventory,
                    now_epoch_seconds: 0,
                    calendar_month: 1,
                    premium_current: true,
                    level: 1,
                    vocation: "oteryn:vocation.none",
                    sex: 0,
                    outfits: &outfits,
                },
                completed_areas,
            )?
            .ok_or_else(|| NpcRuleError::Invalid("missing Charos report branch".into()))
    };
    assert_eq!(plan(0, None)?.track_changes[0].after, 1);
    for (stage, minimum) in [(1, 10), (2, 15), (3, 20)] {
        let areas = program
            .document
            .rules
            .iter()
            .flat_map(|rule| &rule.guards)
            .find_map(|guard| match guard {
                NpcRuleGuard::CyclopediaAreas {
                    areas,
                    minimum: required,
                } if *required == minimum => Some(areas),
                _ => None,
            })
            .ok_or_else(|| NpcRuleError::Invalid("missing area milestone".into()))?;
        assert!(plan(stage, None)?.track_changes.is_empty());
        let mut completed: BTreeSet<_> = areas[..minimum - 1].iter().copied().collect();
        completed.insert(1024);
        assert!(plan(stage, Some(&completed))?.track_changes.is_empty());
        completed.insert(areas[minimum - 1]);
        let report = plan(stage, Some(&completed))?;
        assert_eq!(report.track_changes[0].after, stage + 1);
        assert_eq!(report.completes, minimum == 20);
        assert_eq!(
            report
                .effects
                .iter()
                .filter(|effect| matches!(
                    effect,
                    NpcRuleEffect::Outfit { .. } | NpcRuleEffect::OutfitAddon { .. }
                ))
                .count(),
            2
        );
        assert!(plan(4, Some(&completed))?.effects.is_empty());
    }
    Ok(())
}

#[test]
fn santiago_damage_lesson_requires_the_health_confirmation() -> Result<(), NpcRuleError> {
    let loaded = super::super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| NpcRuleError::Invalid(format!("{error:?}")))?;
    let native = loaded.catalogue();
    let quest = "oteryn:quest.the_beginning_quest";
    let old = [
        0xe7, 0x26, 0x25, 0x52, 0x55, 0x8e, 0x41, 0xf8, 0x21, 0x3c, 0x5f, 0x4a, 0x8d, 0xd3, 0x8f,
        0x9b, 0x97, 0x6f, 0x77, 0x26, 0x06, 0xb0, 0x6d, 0xf3, 0xba, 0x25, 0x8b, 0x3f, 0xd5, 0x45,
        0xe0, 0xec,
    ];
    assert_ne!(native.definition_hash(quest), Some(old));
    assert!(legacy_defaults(native, quest, &old).is_some_and(BTreeMap::is_empty));
    let mut facts = Facts::empty();
    let track = "oteryn:quest-progress/quest/u8_2/the_beginning_quest/santiago_npc_greet_storage";
    let npc = "oteryn:npc.santiago";
    let catalogue = NpcRuleCatalog::runtime()?
        .admitted_for_npc(npc, native)?
        .ok_or_else(|| NpcRuleError::Invalid("missing Santiago programme".into()))?;
    facts.tracks.insert(track.into(), 9);
    for answer in ["yes", "hurt"] {
        let plan = catalogue
            .plan_item_exchange(&facts.input(npc, answer, 6))?
            .ok_or_else(|| NpcRuleError::Invalid("missing health lesson".into()))?;
        assert!(plan.effects.contains(&NpcRuleEffect::DamagePlayer {
            amount: 20,
            tutorial_hint: Some(19),
        }));
        assert_eq!(plan.next_topic, 7);
        assert!(
            plan.reply
                .iter()
                .any(|line| line.contains("status bar again"))
        );
    }
    facts.tracks.insert(track.into(), 10);
    assert!(
        catalogue
            .plan_item_exchange(&facts.input(npc, "hurt", 6))?
            .is_none()
    );
    Ok(())
}

#[test]
fn sea_of_light_hand_in_requires_plans_and_stages_the_timer_with_xp() -> Result<(), NpcRuleError> {
    let catalogue = NpcRuleCatalog::runtime()?;
    let prefix = "oteryn:quest-progress/quest/u8_54/sea_of_light/";
    let npc = "oteryn:npc.spectulus";
    let mut facts = Facts::empty();
    facts.tracks.insert(format!("{prefix}questline"), 2);
    facts.tracks.insert(format!("{prefix}mission1"), 2);
    let plan = catalogue
        .plan_item_exchange(&facts.input(npc, "mission", 0))?
        .ok_or_else(|| NpcRuleError::Invalid("missing plans reply".into()))?;
    assert!(plan.track_changes.is_empty());
    facts.inventory.items.insert(
        NpcItemKey {
            item: "oteryn:item.tibia.i9696".into(),
            subtype: None,
        },
        1,
    );
    let input = facts.input(npc, "mission", 0);
    let plan = catalogue
        .plan_item_exchange(&input)?
        .ok_or_else(|| NpcRuleError::Invalid("missing plans hand-in".into()))?;
    assert!(plan.effects.iter().any(|effect| matches!(effect,
        NpcRuleEffect::TakeItem { item, count: 1, .. } if item == "oteryn:item.tibia.i9696")));
    assert!(
        plan.effects
            .contains(&NpcRuleEffect::Experience { amount: 400 })
    );
    for (name, after) in [
        ("questline", 3),
        ("mission1", 3),
        ("study_timer", input.now_epoch_seconds + 1800),
    ] {
        assert!(
            plan.track_changes
                .iter()
                .any(|change| change.key == format!("{prefix}{name}") && change.after == after)
        );
        facts.tracks.insert(format!("{prefix}{name}"), after);
    }
    let mut input = facts.input(npc, "mission", 0);
    input.now_epoch_seconds += 1800;
    let plan = catalogue
        .plan_item_exchange(&input)?
        .ok_or_else(|| NpcRuleError::Invalid("missing timer boundary reply".into()))?;
    assert_eq!(plan.next_topic, 0);
    input.now_epoch_seconds += 1;
    let plan = catalogue
        .plan_item_exchange(&input)?
        .ok_or_else(|| NpcRuleError::Invalid("missing expired timer reply".into()))?;
    assert_eq!(plan.next_topic, 2);
    Ok(())
}

#[test]
fn sea_of_light_registers_npc_and_all_three_uses_in_the_live_catalogue() -> Result<(), String> {
    use crate::quest::{loader, reward_callbacks, world_callbacks};

    let loaded =
        loader::load_embedded_quest_state("sea-of-light").map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    let source = NpcRuleCatalog::runtime().map_err(|error| error.to_string())?;
    for npc in ["oteryn:npc.spectulus", "oteryn:npc.shoddy_beggar"] {
        assert!(
            source
                .admitted_for_npc(npc, catalogue)
                .map_err(|error| error.to_string())?
                .is_some()
        );
    }
    let world = world_callbacks::load_for(catalogue)?;
    let mine = world
        .iter()
        .find(|c| c.key == "oteryn:quest-callback/sea-of-light/mine")
        .ok_or("missing mine callback")?;
    assert_eq!(mine.effects.success_percent, Some(30));
    assert!(
        mine.item_on_target
            .as_ref()
            .is_some_and(|tool| tool.reusable && tool.selected_instance)
    );
    let well = world
        .iter()
        .find(|c| c.key == "oteryn:quest-callback/sea-of-light/well")
        .ok_or("missing well callback")?;
    assert!(well.teleport.is_some());
    assert!(
        well.item_on_target
            .as_ref()
            .is_some_and(|tool| !tool.reusable && tool.selected_instance)
    );

    let key = "oteryn:quest-reward/sea-of-light/pack-mirror-crystal";
    assert!(catalogue.transition(key).is_some());
    let reward = reward_callbacks::load_for(catalogue)?
        .into_iter()
        .find(|c| c.key == key)
        .ok_or("missing collector callback")?;
    assert_eq!(
        reward.creature_target.as_deref(),
        Some("oteryn:creature.the_collector")
    );
    assert!(reward.corpse_target.is_some());
    Ok(())
}

#[test]
fn dangerous_depths_escort_turn_in_points_bonus_and_repeat_boundary() -> Result<(), NpcRuleError> {
    let catalogue = NpcRuleCatalog::runtime()?;
    let prefix = "oteryn:quest-progress/quest/u11_50/dangerous_depths/gnomes/";
    let mut facts = Facts::empty();
    let mission = format!("{prefix}ordnance");
    let cooldown = format!("{prefix}time_task_ordnance");
    facts.tracks.insert(mission.clone(), 2);
    facts.tracks.insert(format!("{prefix}gnomes_count"), 5);
    for (crawlers, count) in [(2, 1), (3, 2)] {
        facts
            .tracks
            .insert(format!("{prefix}crawlers_count"), crawlers);
        let input = facts.input("oteryn:npc.gnomus", "ordnance", 1);
        let plan = catalogue
            .plan(&input)?
            .ok_or_else(|| NpcRuleError::Invalid("escort report".into()))?;
        assert!(
            plan.track_changes
                .iter()
                .any(|change| change.key == mission && change.after == 3)
        );
        assert!(plan.track_changes.iter().any(
            |change| change.key == cooldown && change.after == input.now_epoch_seconds + 72_000
        ));
        assert!(
            plan.track_changes
                .iter()
                .any(|change| change.key == format!("{prefix}points")
                    && change.after - change.before == i64::try_from(count).unwrap_or(i64::MAX))
        );
        // The jar does not stack: the bonus is a second single jar.
        let jars: Vec<_> = plan
            .effects
            .iter()
            .filter_map(|effect| match effect {
                NpcRuleEffect::GiveItem { item, count, .. }
                    if item == "oteryn:item.tibia.i27654" =>
                {
                    Some(*count)
                }
                _ => None,
            })
            .collect();
        assert_eq!(jars, vec![1; count]);
    }
    facts.tracks.insert(mission, 3);
    let now = facts
        .input("oteryn:npc.gnomus", "ordnance", 1)
        .now_epoch_seconds;
    facts.tracks.insert(cooldown.clone(), now + 1);
    let input = facts.input("oteryn:npc.gnomus", "ordnance", 1);
    let blocked = catalogue
        .plan(&input)?
        .ok_or_else(|| NpcRuleError::Invalid("escort cooldown".into()))?;
    assert_eq!(blocked.next_topic, 1);
    facts.tracks.insert(cooldown, now);
    let input = facts.input("oteryn:npc.gnomus", "ordnance", 1);
    let repeat = catalogue
        .plan(&input)?
        .ok_or_else(|| NpcRuleError::Invalid("repeat offer".into()))?;
    assert_eq!(repeat.next_topic, 22);
    Ok(())
}

#[test]
fn unsafe_release_repairs_and_charges_the_compass_before_opening_port_hope()
-> Result<(), Box<dyn std::error::Error>> {
    const NPC: &str = "oteryn:npc.andrew_lyze";
    const STAGE: &str =
        "oteryn:quest-progress/quest/u12_00/the_dream_courts/unsafe_release/questline";
    const AXE: &str = "oteryn:quest-progress/quest/u12_00/the_dream_courts/unsafe_release/got_axe";
    const BAIT: &str =
        "oteryn:quest-progress/quest/u12_00/the_dream_courts/unsafe_release/has_bait";
    let native = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|e| format!("{e:?}"))?;
    let rules = NpcRuleCatalog::runtime()?
        .admitted_for_npc(NPC, native.catalogue())?
        .ok_or("Andrew missing")?;
    for keyword in ["trade", "offers"] {
        assert!(
            rules
                .plan_item_exchange(&Facts::empty().input(NPC, keyword, 0))?
                .is_none()
        );
    }
    let ward = crate::quest::world_callbacks::embedded_callbacks()?
        .iter()
        .find(|c| c.key.ends_with("/ward-port-hope"))
        .ok_or("ward")?;
    let transition = crate::quest::world_callbacks::primary_transition(ward)?;
    let gate = transition
        .effects
        .iter()
        .find(|e| e.track == STAGE)
        .ok_or("stage gate")?;
    let mut facts = Facts::empty();
    let mut topic = 0;
    let mut talk = |facts: &mut Facts, word: &str| -> Result<NpcRulePlan, NpcRuleError> {
        let mut input = facts.input(NPC, word, topic);
        if word == "hi" {
            input.trigger = NpcRuleTrigger::Greet;
        }
        let plan = rules
            .plan_item_exchange(&input)?
            .ok_or_else(|| NpcRuleError::Invalid(word.into()))?;
        topic = plan.next_topic;
        for change in &plan.track_changes {
            facts.tracks.insert(change.key.clone(), change.after);
        }
        facts.inventory = plan.inventory_after.clone();
        Ok(plan)
    };
    let item = |id: u32| NpcItemKey {
        item: format!("oteryn:item.tibia.i{id}"),
        subtype: None,
    };
    for word in ["hi", "monument", "deep", "sarcophagus", "materials"] {
        talk(&mut facts, word)?;
    }
    assert_eq!(facts.tracks[STAGE], 1);
    let callbacks = crate::quest::reward_callbacks::offered_rows(native.catalogue())?;
    let sale = callbacks
        .iter()
        .find(|c| c.npc == NPC && c.topic == 51 && c.matches_keyword("yes"))
        .ok_or("compass sale")?;
    let fee = sale.fee.as_ref().ok_or("price")?;
    assert_eq!(
        (fee.gold, fee.include_bank, sale.next_topic),
        (10000, true, 10)
    );
    let gift = sale.give.as_ref().ok_or("broken compass")?;
    facts.inventory.items.insert(
        NpcItemKey {
            item: gift.item.clone(),
            subtype: None,
        },
        gift.count.into(),
    );
    talk(&mut facts, "materials")?;
    assert_eq!(facts.inventory.items[&item(25746)], 1);
    for (id, count) in [(29346, 15), (29345, 50), (29347, 4)] {
        facts.inventory.items.insert(item(id), count);
    }
    let refusal = talk(&mut facts, "yes")?;
    assert_eq!(refusal.inventory_before, refusal.inventory_after);
    assert_eq!(facts.tracks[STAGE], 1);
    facts.inventory.items.insert(item(29347), 5);
    talk(&mut facts, "materials")?;
    let repaired = talk(&mut facts, "yes")?;
    assert_eq!(repaired.next_topic, 12);
    assert!(!repaired.inventory_failure_reply.is_empty());
    assert_eq!(facts.tracks[STAGE], 2);
    assert!(!gate.from.holds(facts.tracks[STAGE], 0));
    assert_eq!(facts.inventory.items[&item(29291)], 1);
    for word in ["no", "hi", "axe"] {
        talk(&mut facts, word)?;
    }
    assert!(!talk(&mut facts, "yes")?.inventory_failure_reply.is_empty());
    for word in ["axe", "yes", "bait"] {
        talk(&mut facts, word)?;
    }
    assert_eq!(facts.tracks[AXE], 1);
    assert_eq!(facts.inventory.items[&item(29286)], 1);
    assert_eq!(
        facts.tracks[BAIT],
        facts.input(NPC, "", 0).now_epoch_seconds + 180
    );
    assert!(talk(&mut facts, "bait")?.track_changes.is_empty());
    let mut expired = facts.input(NPC, "bait", 0);
    expired.now_epoch_seconds = facts.tracks[BAIT];
    let renewed = rules.plan_item_exchange(&expired)?.ok_or("renewal")?;
    assert_eq!(renewed.track_changes[0].after, facts.tracks[BAIT] + 180);
    for (id, count) in [(29287, 5), (29288, 3), (29289, 1)] {
        facts.inventory.items.insert(item(id), count);
    }
    let refusal = talk(&mut facts, "unleash")?;
    assert_eq!(refusal.inventory_before, refusal.inventory_after);
    assert_eq!(facts.tracks[STAGE], 2);
    facts.inventory.items.insert(item(29348), 1);
    assert!(
        !talk(&mut facts, "unleash")?
            .inventory_failure_reply
            .is_empty()
    );
    assert_eq!(facts.tracks[STAGE], 3);
    assert!(gate.from.holds(facts.tracks[STAGE], 0));
    assert_eq!(facts.inventory.items[&item(29294)], 1);
    assert_eq!(facts.inventory.items.values().sum::<u32>(), 2);
    Ok(())
}
