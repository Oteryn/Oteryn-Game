//! Closed literal dialogue bindings for existing NPC contacts and services.
use std::collections::BTreeMap;
use std::sync::OnceLock;

use super::ordinary::{self, Role};

use crate::content::ProjectV2DialogueKeyword;
use crate::content::npc_catalogue::service::NpcBankDialogue;

pub(super) const REVISION_MATERIAL: &str = "literal-contacts:v5;chip:literal;mayor_pocaro:literal;wayland_smythers:literal;minzy:name,job,story;rascalio:name,job;rascalio-greet:Be greeted, |PLAYERNAME|!;regional:literal;rotem_valos:promotion,promotions,advancement,greet";
pub(super) const REGIONAL_SOURCE: &str =
    include_str!("../../../../../content/npcs/six-region-talk.json");

#[derive(serde::Deserialize)]
struct RegionalDocument {
    schema: String,
    source_revision: String,
    contacts: BTreeMap<String, RegionalContact>,
}

#[derive(serde::Deserialize)]
struct RegionalContact {
    greet: ReplySource,
    farewell: ReplySource,
    walkaway: Option<ReplySource>,
    keywords: Vec<String>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum ReplySource {
    Catalogue,
    HandlerDefault,
}

impl ReplySource {
    fn message(&self, lines: &[String], handler_default: &str) -> Option<String> {
        match self {
            Self::Catalogue => {
                let [line] = lines else { return None };
                Some(line.clone())
            }
            Self::HandlerDefault => Some(handler_default.to_owned()),
        }
    }
}

pub(super) struct RegionalMessages {
    pub(super) greet: String,
    pub(super) farewell: String,
    pub(super) walkaway: Option<String>,
    pub(super) keywords: Vec<ProjectV2DialogueKeyword>,
}

fn parse(text: &str) -> Option<RegionalDocument> {
    let document: RegionalDocument = serde_json::from_str(text).ok()?;
    (document.schema == "OTERYN_REGIONAL_NPC_TALK/v1"
        && document.source_revision == "201189f871d23597b82caf88fd611454a2ddefb8")
        .then_some(document)
}

fn document() -> Option<&'static RegionalDocument> {
    static REGIONAL: OnceLock<Option<RegionalDocument>> = OnceLock::new();
    REGIONAL.get_or_init(|| parse(REGIONAL_SOURCE)).as_ref()
}

pub(super) fn check() -> Result<(), &'static str> {
    document()
        .map(|_| ())
        .ok_or("six-region-talk.json is invalid")
}

pub(super) fn regional_messages(key: &str, dialogue: &NpcBankDialogue) -> Option<RegionalMessages> {
    let source = document()?.contacts.get(key)?;
    Some(RegionalMessages {
        greet: source
            .greet
            .message(&dialogue.greet, super::LINES.player_greeting)?,
        farewell: source
            .farewell
            .message(&dialogue.farewell, super::LINES.player_farewell)?,
        walkaway: source
            .walkaway
            .as_ref()
            .and_then(|reply| reply.message(&dialogue.walkaway, super::LINES.goodbye)),
        keywords: dialogue
            .keywords
            .iter()
            .filter(|keyword| {
                super::literal_keyword(keyword) && source.keywords.contains(&keyword.key)
            })
            .cloned()
            .collect(),
    })
}

/// Crystal focus messages and literal topics from the regional placement pass.
/// Stateful greeting predicates retain their existing owners.
pub(super) fn regional(key: &str) -> bool {
    ordinary::has(key, Role::Regional)
}

pub(super) fn admitted(key: &str) -> bool {
    ordinary::has(key, Role::LoreContact)
}

pub(super) fn keyword_allowed(
    key: &str,
    keyword: &crate::content::ProjectV2DialogueKeyword,
) -> bool {
    admitted(key)
        && super::literal_keyword(keyword)
        && ordinary::row(key)
            .and_then(|row| row.lore_topics.as_ref())
            .is_none_or(|topics| topics.contains(&keyword.key))
}

pub(super) fn add_promotion_alias(keywords: &mut Vec<ProjectV2DialogueKeyword>) {
    // TibiaWiki BR uses `promotion` in the purchase sequence and `promotions` in the transcript.
    if let Some(mut alias) = keywords.iter().find(|row| row.key == "promotions").cloned() {
        alias.key = "promotion".into();
        alias.triggers = vec!["promotion".into()];
        keywords.push(alias);
    }
}

pub(super) fn greeting(key: &str) -> Option<&'static str> {
    ordinary::row(key)?.lore_greeting.as_deref()
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "repository catalogue qualification")]
mod tests {
    use super::*;
    use crate::foundation::speech::ChatPosition;
    use crate::npc_talk::{NpcTalkBook, TalkNpc, talk};

    #[test]
    fn a_malformed_document_is_refused() {
        assert_eq!(check(), Ok(()));
        assert!(parse("{").is_none());
        assert!(parse("{}").is_none());
    }

    fn model() -> crate::content::NpcServiceModel {
        let root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content"));
        crate::content::NpcDataCatalogue::load(
            root,
            std::ffi::OsStr::new("world"),
            crate::content::npc_catalogue_preproduction_limits(),
        )
        .expect("catalogue")
        .service_model_for_project()
        .expect("model")
    }

    #[test]
    fn harlow_names_the_customer_and_leads_to_transportation() {
        let book = NpcTalkBook::from_model(&model());
        let entry = book.get("oteryn:npc.harlow").expect("Harlow");
        let at = ChatPosition {
            x: 1,
            y: 1,
            floor: 7,
        };
        let npcs = [TalkNpc {
            id: 1u8,
            position: at,
            entry,
        }];
        let mut engaged = None;
        for (word, expected) in [
            ("hi", "What do you want, Ada? I'm a {busy} man."),
            ("busy", "I have a {job}, you know?"),
            (
                "job",
                "Well, I'm kind of a delivery man I guess. I take on small {transportation} jobs with my boat.",
            ),
            ("bye", "Good bye."),
        ] {
            let reply = talk(at, word, &npcs, &mut engaged).expect("Harlow reply");
            assert_eq!(entry.render_source_text(&reply.text, "Ada"), expected);
        }
    }

    #[test]
    fn regional_contacts_use_their_catalogue_dialogue_and_offers() {
        let model = model();
        let book = NpcTalkBook::from_model(&model);
        let at = ChatPosition {
            x: 1,
            y: 1,
            floor: 7,
        };
        for (key, keyword, trade) in [
            ("oteryn:npc.doctor_marrow", "prison", false),
            ("oteryn:npc.eustacios_spy_rat", "disguise", false),
            ("oteryn:npc.harlow", "busy", false),
            ("oteryn:npc.harlow", "job", false),
            ("oteryn:npc.guide_elena", "temple", false),
            ("oteryn:npc.gorn", "job", true),
        ] {
            let source = model
                .npcs()
                .iter()
                .find(|(r, _)| r.key == key)
                .expect("source NPC")
                .1;
            let dialogue = source.bank_dialogue.as_ref().expect("source dialogue");
            let topic = dialogue
                .keywords
                .iter()
                .find(|k| k.key == keyword)
                .expect("source topic");
            let entry = book.get(key).expect("regional contact is admitted");
            let npcs = [TalkNpc {
                id: 1u8,
                position: at,
                entry,
            }];
            let mut engaged = None;
            assert_eq!(
                talk(at, "hi", &npcs, &mut engaged).expect("greet").text,
                dialogue.greet[0]
            );
            assert_eq!(
                talk(at, keyword, &npcs, &mut engaged).expect("topic").text,
                topic.reply[0]
            );
            let offers: Vec<_> = source
                .services
                .iter()
                .flat_map(|r| &model.services()[r].offers)
                .cloned()
                .collect();
            assert_eq!(entry.offers(), offers);
            assert_eq!(!entry.offers().is_empty(), trade);
        }
    }

    #[test]
    fn regional_merchants_charge_the_pinned_prices() {
        let model = model();
        let book = NpcTalkBook::from_model(&model);
        for (npc, item, price) in [
            // Bed halves: TibiaWiki item pages (`npcprice`). Machete: client capture
            // item-cyclopedia-capture-1.
            ("oteryn:npc.allen", "oteryn:item.tibia.i32477", 20),
            ("oteryn:npc.bezil", "oteryn:item.tibia.i3308", 35),
            ("oteryn:npc.iwar", "oteryn:item.tibia.i32481", 100),
            ("oteryn:npc.nydala", "oteryn:item.tibia.i32490", 100),
            ("oteryn:npc.ukea", "oteryn:item.tibia.i32486", 20),
        ] {
            let offer = book
                .get(npc)
                .expect("regional merchant")
                .offers()
                .iter()
                .find(|offer| {
                    offer.item.key == item
                        && offer.direction
                            == crate::content::ProjectV2ServiceOfferDirection::SellToPlayer
                })
                .expect("donor shop item");
            assert_eq!(offer.unit_price, price, "{npc} sells {item}");
        }
    }

    #[test]
    fn lumberjack_chip_can_explain_his_work_through_the_npc_book() {
        let book = NpcTalkBook::from_model(&model());
        let entry = book.get("oteryn:npc.chip").expect("Chip must open focus");
        let position = ChatPosition {
            x: 32418,
            y: 31702,
            floor: 7,
        };
        let npcs = [TalkNpc {
            id: 1u8,
            position,
            entry,
        }];
        let mut engaged = None;
        assert_eq!(
            talk(position, "hi", &npcs, &mut engaged)
                .expect("greeting")
                .text,
            "Please don't keep me from my work."
        );
        assert_eq!(
            talk(position, "story", &npcs, &mut engaged)
                .expect("story")
                .text,
            "Queen Eloise from Carlin likely wouldn't approve. Be so kind to keep this little secret to yourself."
        );
    }

    #[test]
    fn m38_minzy_literal_contact_reads_published_dialogue_without_enabling_exchanges() {
        let model = model();
        let book = NpcTalkBook::from_model(&model);
        let entry = book
            .get("oteryn:npc.minzy")
            .expect("Minzy literal contact is not admitted");
        assert!(entry.admitted_dialogue);
        assert!(!entry.bank);
        assert!(entry.offers.is_empty());
        assert!(entry.travel_routes.is_empty());
        assert_eq!(entry.dialogue_keywords.len(), 3);
        let at = ChatPosition {
            x: 32742,
            y: 31971,
            floor: 12,
        };
        let npcs = [TalkNpc {
            id: 1u8,
            position: ChatPosition {
                x: 32743,
                y: 31971,
                floor: 12,
            },
            entry,
        }];
        let mut engaged = None;
        assert_eq!(
            talk(at, "hi", &npcs, &mut engaged).expect("greeting").text,
            "Welcome. Good you're showing up"
        );
        assert_eq!(
            talk(at, "name", &npcs, &mut engaged).expect("name").text,
            "I am known as Minzy."
        );
    }

    #[test]
    fn m38_literal_contacts_hold_unknown_and_stateful_topics() {
        let model = model();
        let mut topic = model
            .npcs()
            .iter()
            .find(|(r, _)| r.key == "oteryn:npc.minzy")
            .expect("Minzy")
            .1
            .bank_dialogue
            .as_ref()
            .expect("source dialogue")
            .keywords[0]
            .clone();
        topic.key = "favour".into();
        topic.triggers = vec!["favour".into()];
        for key in ["oteryn:npc.minzy", "oteryn:npc.rascalio"] {
            assert!(!keyword_allowed(key, &topic));
        }
        topic.key = "name".into();
        topic.reset = true;
        for key in ["oteryn:npc.minzy", "oteryn:npc.rascalio"] {
            assert!(!keyword_allowed(key, &topic));
        }
    }

    #[test]
    fn nimmersatt_rascalio_keeps_literal_topics_and_exposes_event_passage() {
        let model = model();
        let book = NpcTalkBook::from_model(&model);
        let entry = book
            .get("oteryn:npc.rascalio")
            .expect("Rascalio event contact is admitted");
        assert!(entry.admitted_dialogue);
        assert!(!entry.bank);
        assert!(entry.offers.is_empty());
        assert_eq!(entry.travel_routes.len(), 1);
        let route = &entry.travel_routes[0];
        assert!(route.route.premium);
        assert_eq!(route.world_changes, ["nimmersatts_lair"]);
        assert!(route.matches_keyword("passage"));
        assert_eq!(
            entry.render_source_text(&entry.greeting_reply, "Quest witness"),
            "Be greeted, Quest witness!"
        );
        let at = ChatPosition {
            x: 32258,
            y: 31643,
            floor: 7,
        };
        let npcs = [TalkNpc {
            id: 1u8,
            position: ChatPosition {
                x: 32259,
                y: 31643,
                floor: 7,
            },
            entry,
        }];
        let mut engaged = None;
        assert_eq!(
            talk(at, "hi", &npcs, &mut engaged).expect("greeting").text,
            "Be greeted, |PLAYERNAME|!"
        );
        assert_eq!(
            talk(at, "name", &npcs, &mut engaged).expect("name").text,
            "I am known as Rascalio."
        );
        assert_eq!(
            talk(at, "job", &npcs, &mut engaged).expect("job").text,
            "My role here is Ferryman."
        );
        assert!(talk(at, "passage", &npcs, &mut engaged).is_none());
    }
}
