//! Bounded Premium-service dialogue over the existing NPC conversation owner.
use oteryn_gameplay_content::content::npc_catalogue::premium_services::PremiumNpcService;
use oteryn_gameplay_content::content::npc_catalogue::rotem_valos::PROMOTION_SERVICE;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Lines<'a> {
    phoenix: &'a str,
    henricus: &'a str,
    advancement: &'a str,
    promotion: &'a str,
    blessing: &'a str,
}

#[allow(
    clippy::expect_used,
    reason = "invalid embedded text is a build defect"
)]
static LINES: std::sync::LazyLock<Lines<'static>> = std::sync::LazyLock::new(|| {
    let source = include_str!("../../../../content/npcs/promotion-prompts.json");
    assert!(source.trim_start().starts_with('{'));
    let lines: Lines = serde_json::from_str(source).expect("invalid promotion-prompts text");
    assert!(lines.blessing.contains("{}"));
    assert_eq!(source.matches('{').count(), 2);
    assert_eq!(source.matches('}').count(), 2);
    lines
});

#[test]
fn embedded_promotion_prompts_loads() {
    std::sync::LazyLock::force(&LINES);
}

pub fn select<'a>(text: &str, services: &'a [PremiumNpcService]) -> Option<&'a PremiumNpcService> {
    let text = text.trim_matches(' ');
    services.iter().find(|service| match service {
        PremiumNpcService::PhoenixPreparation => {
            text.eq_ignore_ascii_case("blessing")
                || text.eq_ignore_ascii_case("phoenix")
                || text.eq_ignore_ascii_case("the spark of the phoenix")
        }
        PremiumNpcService::Henricus => {
            text.eq_ignore_ascii_case("bless")
                || text.eq_ignore_ascii_case("blessing")
                || text.eq_ignore_ascii_case("blessings")
        }
        PremiumNpcService::Promotion { service } if service == PROMOTION_SERVICE => {
            text.eq_ignore_ascii_case("advancement")
        }
        PremiumNpcService::Promotion { .. } => text.eq_ignore_ascii_case("promotion"),
        PremiumNpcService::Blessing(blessing) => {
            text.eq_ignore_ascii_case("blessing")
                || text.eq_ignore_ascii_case(&blessing.name)
                || (blessing.service == "oteryn:service.blessing.the_wisdom_of_solitude"
                    && (text.eq_ignore_ascii_case("wisdom")
                        || text.eq_ignore_ascii_case("solitude")))
        }
    })
}

pub fn prompt(service: &PremiumNpcService) -> String {
    match service {
        PremiumNpcService::PhoenixPreparation => LINES.phoenix.into(),
        PremiumNpcService::Henricus => LINES.henricus.into(),
        PremiumNpcService::Promotion { service } if service == PROMOTION_SERVICE => {
            LINES.advancement.into()
        }
        PremiumNpcService::Promotion { .. } => LINES.promotion.into(),
        PremiumNpcService::Blessing(blessing) => LINES.blessing.replace("{}", &blessing.name),
    }
}

#[cfg(test)]
#[path = "npc_promotion_tests.rs"]
mod tests;
