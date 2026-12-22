//! Full dump of the talk book, to compare two revisions byte for byte. It does nothing unless
//! `OTERYN_NPC_TALK_CAPTURE` names the output file.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use super::*;

/// Every NPC key that the talk sources named when this capture was written.
const NAMED: &[&str] = &[
    "oteryn:npc.a_bearded_woman",
    "oteryn:npc.a_beggar",
    "oteryn:npc.a_confused_frog",
    "oteryn:npc.a_fading_memory",
    "oteryn:npc.a_frog",
    "oteryn:npc.a_ghostly_woman",
    "oteryn:npc.a_prisoner",
    "oteryn:npc.a_sleeping_dragon",
    "oteryn:npc.a_sleeping_dragon_fake",
    "oteryn:npc.a_weakened_forest_fury",
    "oteryn:npc.a_wrinkled_bonelord",
    "oteryn:npc.al_dee",
    "oteryn:npc.albinius",
    "oteryn:npc.alesar",
    "oteryn:npc.alexander",
    "oteryn:npc.alkestios",
    "oteryn:npc.allen",
    "oteryn:npc.altar",
    "oteryn:npc.ambassador_manop",
    "oteryn:npc.aneus",
    "oteryn:npc.appaloosa",
    "oteryn:npc.arden_cole",
    "oteryn:npc.arito",
    "oteryn:npc.arkarra",
    "oteryn:npc.ashari",
    "oteryn:npc.ashtamor",
    "oteryn:npc.asima",
    "oteryn:npc.atui",
    "oteryn:npc.augustin",
    "oteryn:npc.aurelia",
    "oteryn:npc.aurita",
    "oteryn:npc.avriel",
    "oteryn:npc.baa_leal",
    "oteryn:npc.barazbaz",
    "oteryn:npc.battlemart",
    "oteryn:npc.beatrice",
    "oteryn:npc.benevola",
    "oteryn:npc.bertha",
    "oteryn:npc.bezil",
    "oteryn:npc.billy",
    "oteryn:npc.black_bert",
    "oteryn:npc.blind_orc",
    "oteryn:npc.bloodshade",
    "oteryn:npc.bloodshade_rotten",
    "oteryn:npc.bloodshade_sacrifice",
    "oteryn:npc.bo_ques",
    "oteryn:npc.boveas",
    "oteryn:npc.brewmaster_bhaan",
    "oteryn:npc.briasol",
    "oteryn:npc.budrik",
    "oteryn:npc.cael",
    "oteryn:npc.captain_corsarah",
    "oteryn:npc.captain_marie_denise_banner",
    "oteryn:npc.captain_max",
    "oteryn:npc.captain_tiberius",
    "oteryn:npc.caramellia",
    "oteryn:npc.carina",
    "oteryn:npc.carlos",
    "oteryn:npc.ceiron",
    "oteryn:npc.chantalle",
    "oteryn:npc.chartan",
    "oteryn:npc.chief_grarkharok",
    "oteryn:npc.chip",
    "oteryn:npc.chrak",
    "oteryn:npc.commander_stone",
    "oteryn:npc.costello",
    "oteryn:npc.cruleo",
    "oteryn:npc.curos",
    "oteryn:npc.dal_the_huntress_day",
    "oteryn:npc.dal_the_huntress_night",
    "oteryn:npc.dalbrect",
    "oteryn:npc.dancing_fairy",
    "oteryn:npc.demon_mother",
    "oteryn:npc.dixi",
    "oteryn:npc.doctor_marrow",
    "oteryn:npc.dorian",
    "oteryn:npc.dragon_ancestor_spirit",
    "oteryn:npc.dreadeye",
    "oteryn:npc.drunken_sailor",
    "oteryn:npc.dukosch",
    "oteryn:npc.eclesius",
    "oteryn:npc.edala",
    "oteryn:npc.eddy",
    "oteryn:npc.edowir",
    "oteryn:npc.edvard",
    "oteryn:npc.eighty",
    "oteryn:npc.eldoran_the_ambitious",
    "oteryn:npc.elliott",
    "oteryn:npc.elyen_ravenlock",
    "oteryn:npc.emael",
    "oteryn:npc.enpa_deia_pema",
    "oteryn:npc.enpa_rudra",
    "oteryn:npc.entry_test",
    "oteryn:npc.erayo",
    "oteryn:npc.eremo",
    "oteryn:npc.eustacios_spy_rat",
    "oteryn:npc.ezebeth",
    "oteryn:npc.falonzo",
    "oteryn:npc.farhilorn_of_the_winter_court",
    "oteryn:npc.feizuhl",
    "oteryn:npc.fenech",
    "oteryn:npc.fiona",
    "oteryn:npc.flickering_soul",
    "oteryn:npc.flickering_soul_fake",
    "oteryn:npc.frafnar",
    "oteryn:npc.fral_the_butcher_day",
    "oteryn:npc.fral_the_butcher_night",
    "oteryn:npc.frederik",
    "oteryn:npc.frodo",
    "oteryn:npc.frosty",
    "oteryn:npc.gabel",
    "oteryn:npc.galuna",
    "oteryn:npc.gate_guardian",
    "oteryn:npc.ghorza",
    "oteryn:npc.ghost_of_a_priest",
    "oteryn:npc.gnomad",
    "oteryn:npc.gnomadness",
    "oteryn:npc.gnomargery",
    "oteryn:npc.gnomaticus",
    "oteryn:npc.gnombold",
    "oteryn:npc.gnome_trooper",
    "oteryn:npc.gnomegica",
    "oteryn:npc.gnomelvis",
    "oteryn:npc.gnomeral",
    "oteryn:npc.gnomercy",
    "oteryn:npc.gnomerik",
    "oteryn:npc.gnomespector",
    "oteryn:npc.gnomewart",
    "oteryn:npc.gnomilly",
    "oteryn:npc.gnominer",
    "oteryn:npc.gnominus",
    "oteryn:npc.gnomish_operative_gt_m_01",
    "oteryn:npc.gnomish_operative_raiders",
    "oteryn:npc.gnomish_operative_resonating",
    "oteryn:npc.gnomish_operative_volcano",
    "oteryn:npc.gnomole",
    "oteryn:npc.gnomus",
    "oteryn:npc.gorn",
    "oteryn:npc.grizzly_adams",
    "oteryn:npc.grombur",
    "oteryn:npc.grumpy_stone",
    "oteryn:npc.guard_captain_hartford",
    "oteryn:npc.guardian_of_the_deep_seas",
    "oteryn:npc.guide_elena",
    "oteryn:npc.guide_kunibert",
    "oteryn:npc.hamish",
    "oteryn:npc.hardek",
    "oteryn:npc.harlow",
    "oteryn:npc.harlow_vengoth",
    "oteryn:npc.harog",
    "oteryn:npc.haroun",
    "oteryn:npc.hawkyr",
    "oteryn:npc.herbert",
    "oteryn:npc.hoggle",
    "oteryn:npc.hyacinth",
    "oteryn:npc.iwan",
    "oteryn:npc.iwar",
    "oteryn:npc.izsh",
    "oteryn:npc.jack_fate_goroma",
    "oteryn:npc.jack_springer",
    "oteryn:npc.jacob",
    "oteryn:npc.jakahr",
    "oteryn:npc.jehan_the_baker_day",
    "oteryn:npc.jehan_the_baker_night",
    "oteryn:npc.jerom",
    "oteryn:npc.jezzara",
    "oteryn:npc.kazzan",
    "oteryn:npc.kesar_the_younger_day",
    "oteryn:npc.kevin",
    "oteryn:npc.king_tibianus",
    "oteryn:npc.lailene",
    "oteryn:npc.lazaran",
    "oteryn:npc.leonora",
    "oteryn:npc.lieutenant_harlan",
    "oteryn:npc.lily",
    "oteryn:npc.lorbas",
    "oteryn:npc.loria",
    "oteryn:npc.lothar",
    "oteryn:npc.lubo",
    "oteryn:npc.luna",
    "oteryn:npc.lynda",
    "oteryn:npc.maealil",
    "oteryn:npc.maelyrra",
    "oteryn:npc.malor",
    "oteryn:npc.maryza",
    "oteryn:npc.maun",
    "oteryn:npc.mayor_pocaro",
    "oteryn:npc.mehkesh",
    "oteryn:npc.melchior",
    "oteryn:npc.memech",
    "oteryn:npc.minzy",
    "oteryn:npc.mira_sedge",
    "oteryn:npc.mirabell",
    "oteryn:npc.mordecai",
    "oteryn:npc.morla",
    "oteryn:npc.mortimer",
    "oteryn:npc.muhad",
    "oteryn:npc.nah_bob",
    "oteryn:npc.nelly",
    "oteryn:npc.nilsor",
    "oteryn:npc.nina",
    "oteryn:npc.nokmir",
    "oteryn:npc.noodles",
    "oteryn:npc.norman_the_foreman",
    "oteryn:npc.not_a_real_npc",
    "oteryn:npc.nydala",
    "oteryn:npc.obi",
    "oteryn:npc.oblivion",
    "oteryn:npc.oblivis",
    "oteryn:npc.ocelus",
    "oteryn:npc.oldrak",
    "oteryn:npc.omrabas",
    "oteryn:npc.one_eyed_joe",
    "oteryn:npc.onfroi_night",
    "oteryn:npc.orockle",
    "oteryn:npc.palimuth",
    "oteryn:npc.palomino",
    "oteryn:npc.pemaret",
    "oteryn:npc.perod",
    "oteryn:npc.petaloid",
    "oteryn:npc.planestrider_npc",
    "oteryn:npc.plunderpurse",
    "oteryn:npc.pukosch",
    "oteryn:npc.pythius_the_rotten",
    "oteryn:npc.quandons_ghost",
    "oteryn:npc.quero",
    "oteryn:npc.rafzan",
    "oteryn:npc.rapanaio",
    "oteryn:npc.rapanaio_boat",
    "oteryn:npc.rapanaio_fake",
    "oteryn:npc.rapanaio_isle_of_evil",
    "oteryn:npc.rascalio",
    "oteryn:npc.rata_mari",
    "oteryn:npc.red_lilly",
    "oteryn:npc.rehon",
    "oteryn:npc.richard",
    "oteryn:npc.romir",
    "oteryn:npc.roswitha",
    "oteryn:npc.rotem_valos",
    "oteryn:npc.rottin_wood",
    "oteryn:npc.rudolph",
    "oteryn:npc.s_zallar_m_andar",
    "oteryn:npc.sam",
    "oteryn:npc.sandomo",
    "oteryn:npc.sane_mage",
    "oteryn:npc.scott",
    "oteryn:npc.scrutinon",
    "oteryn:npc.scutty",
    "oteryn:npc.second_in_command_demeron",
    "oteryn:npc.seymour",
    "oteryn:npc.shirtalis_of_the_summer_court",
    "oteryn:npc.sholley",
    "oteryn:npc.sinatuki",
    "oteryn:npc.skjaar",
    "oteryn:npc.snake_eye",
    "oteryn:npc.spectulus",
    "oteryn:npc.sprout_sentinel",
    "oteryn:npc.stan",
    "oteryn:npc.steward_volkmar",
    "oteryn:npc.strange_pipe",
    "oteryn:npc.strange_pipe_1",
    "oteryn:npc.strange_pipe_2",
    "oteryn:npc.strange_pipe_3",
    "oteryn:npc.talila",
    "oteryn:npc.tandros",
    "oteryn:npc.tehlim",
    "oteryn:npc.telas_golem",
    "oteryn:npc.tereban",
    "oteryn:npc.terrence",
    "oteryn:npc.thanita",
    "oteryn:npc.the_beggar_king",
    "oteryn:npc.the_bone_master",
    "oteryn:npc.the_crone",
    "oteryn:npc.the_dream_master",
    "oteryn:npc.the_lootmonger",
    "oteryn:npc.the_silent_oarsman",
    "oteryn:npc.thorwulf",
    "oteryn:npc.timur",
    "oteryn:npc.tokel",
    "oteryn:npc.tomruk_the_ruddy",
    "oteryn:npc.tooth_fairy",
    "oteryn:npc.topsy",
    "oteryn:npc.torkada",
    "oteryn:npc.ubaid",
    "oteryn:npc.ukea",
    "oteryn:npc.ulala",
    "oteryn:npc.umar",
    "oteryn:npc.undal",
    "oteryn:npc.unqualified",
    "oteryn:npc.unregistered_merchant",
    "oteryn:npc.uzgod",
    "oteryn:npc.valentina",
    "oteryn:npc.vanys",
    "oteryn:npc.vascalir",
    "oteryn:npc.vera",
    "oteryn:npc.wayland_smythers",
    "oteryn:npc.wes_the_blacksmith_day",
    "oteryn:npc.wes_the_blacksmith_night",
    "oteryn:npc.willie",
    "oteryn:npc.wyda",
    "oteryn:npc.wyrdins_apprentice",
    "oteryn:npc.xodet",
    "oteryn:npc.xorlosh",
    "oteryn:npc.yaman",
    "oteryn:npc.yasir",
    "oteryn:npc.yeo",
    "oteryn:npc.yoem",
    "oteryn:npc.zella_fenwick",
    "oteryn:npc.zethra",
    "oteryn:npc.zizzle",
    "oteryn:npc.zoltan",
    "oteryn:npc.zora",
    "oteryn:npc.ztiss",
];

fn dump_entry(out: &mut String, entry: &NpcTalkEntry) -> std::fmt::Result {
    // Exhaustive, so that a new field cannot escape the capture.
    let NpcTalkEntry {
        name,
        bank,
        admitted_dialogue,
        dialogue_keywords,
        source_keyword_count,
        greetings,
        farewells,
        greeting_reply,
        greeting_continuation,
        farewell_reply,
        focus_greet,
        focus_farewell,
        source_name_templates,
        source_walkaway,
        send_trade,
        topic_reply,
        offers,
        travel_declines,
        travel_routes,
        premium_services,
    } = entry;
    writeln!(
        out,
        "name={name:?} bank={bank} admitted={admitted_dialogue}"
    )?;
    writeln!(out, "keywords={dialogue_keywords:?}")?;
    writeln!(out, "source_keyword_count={source_keyword_count}")?;
    writeln!(out, "greetings={greetings:?} farewells={farewells:?}")?;
    writeln!(
        out,
        "greet={greeting_reply:?} continuation={greeting_continuation:?}"
    )?;
    writeln!(out, "farewell={farewell_reply:?}")?;
    writeln!(out, "focus_greet={focus_greet:?}")?;
    writeln!(out, "focus_farewell={focus_farewell:?}")?;
    writeln!(out, "templates={source_name_templates}")?;
    writeln!(out, "walkaway={source_walkaway:?}")?;
    writeln!(out, "send_trade={send_trade:?}")?;
    writeln!(out, "topic={topic_reply:?}")?;
    writeln!(out, "offers={offers:?}")?;
    let declines: BTreeMap<_, _> = travel_declines.iter().collect();
    writeln!(out, "declines={declines:?}")?;
    writeln!(out, "routes={travel_routes:?}")?;
    writeln!(out, "premium={premium_services:?}")
}

fn dump_book(out: &mut String, label: &str, book: &NpcTalkBook) -> std::fmt::Result {
    writeln!(out, "== {label}")?;
    writeln!(out, "catalogue_revision={}", book.catalogue_revision())?;
    let display: BTreeMap<_, _> = book.display_names.iter().collect();
    writeln!(out, "display_names={display:?}")?;
    let mean: BTreeMap<_, _> = book.mean_buy_prices.iter().collect();
    writeln!(out, "mean_buy_prices={mean:?}")?;
    let lowest: BTreeMap<_, _> = book.lowest_sell_prices.iter().collect();
    writeln!(out, "lowest_sell_prices={lowest:?}")?;
    let npcs: BTreeMap<_, _> = book.npcs.iter().collect();
    for (key, entry) in npcs {
        writeln!(out, "-- {key}")?;
        dump_entry(out, entry)?;
    }
    Ok(())
}

fn dump_helpers(out: &mut String, key: &str, offers: &[ProjectV2ServiceOffer]) -> std::fmt::Result {
    writeln!(out, "-- {key}")?;
    for text in ["hi", "trade", "offers", "ariki", "buy", "news trade"] {
        write!(out, " trade[{text}]={}", asks_to_trade_for(key, text))?;
    }
    writeln!(out)?;
    let held: Vec<_> = offers
        .iter()
        .filter(|offer| held_rune_shop_offer(key, offer))
        .map(|offer| (&offer.item.key, offer.direction))
        .collect();
    writeln!(out, "held={held:?}")?;
    writeln!(out, "endgame={:?}", endgame_greeting(key))?;
    writeln!(
        out,
        "allows={} {}",
        caller_scope::allows(key, false),
        caller_scope::allows(key, true)
    )?;
    writeln!(
        out,
        "regional={} lore={} lore_greeting={:?}",
        literal_contacts::regional(key),
        literal_contacts::admitted(key),
        literal_contacts::greeting(key)
    )?;
    for topic in ["name", "job", "story", "favour"] {
        let keyword = crate::content::ProjectV2DialogueKeyword {
            key: topic.into(),
            triggers: vec![topic.into()],
            reply: vec![topic.into()],
            fallback: false,
            links: Vec::new(),
            only_focus: true,
            only_unfocus: false,
            reset: false,
            ungreet: false,
            move_up: None,
            children: Vec::new(),
        };
        write!(
            out,
            " topic[{topic}]={}",
            literal_contacts::keyword_allowed(key, &keyword)
        )?;
    }
    writeln!(out)?;
    writeln!(out, "dark={:?}", dark_trails::messages(key))?;
    let isle = isle_of_evil::messages(key)
        .map(|messages| (messages.greet, messages.farewell, messages.walkaway));
    writeln!(out, "isle={isle:?}")?;
    writeln!(
        out,
        "reward_callback={} merchant={}",
        reward_callback_npc(key),
        quest_merchant::contains(key)
    )
}

#[test]
fn capture_the_talk_book() -> Result<(), String> {
    let Some(path) = std::env::var_os("OTERYN_NPC_TALK_CAPTURE") else {
        return Ok(());
    };
    let catalogue = crate::content::NpcDataCatalogue::load(
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
        std::ffi::OsStr::new("world"),
        crate::content::npc_catalogue_preproduction_limits(),
    )
    .map_err(|error| format!("{error:?}"))?;
    let model = catalogue
        .service_model_for_project()
        .map_err(|error| format!("{error:?}"))?;
    let model_keys: Vec<&str> = model
        .npcs()
        .iter()
        .map(|(reference, _)| reference.key.as_str())
        .collect();
    let keys: BTreeSet<&str> = model_keys.iter().chain(NAMED).copied().collect();
    let offers: Vec<_> = model
        .services()
        .values()
        .flat_map(|service| &service.offers)
        .cloned()
        .collect();
    let mut out = String::new();
    let text = |error: std::fmt::Error| error.to_string();
    dump_book(&mut out, "from_model", &NpcTalkBook::from_model(&model)).map_err(text)?;
    // Each entry depends only on its own native membership, so none and all cover every list.
    let native: Vec<&str> = keys.iter().copied().collect();
    dump_book(
        &mut out,
        "from_model_with_native_quests",
        &NpcTalkBook::from_model_with_native_quests(&model, &native),
    )
    .map_err(text)?;
    writeln!(out, "== helpers").map_err(text)?;
    for key in keys {
        dump_helpers(&mut out, key, &offers).map_err(text)?;
    }
    std::fs::write(path, out).map_err(|error| error.to_string())
}
