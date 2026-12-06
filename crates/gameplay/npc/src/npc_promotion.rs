//! Bounded Premium-service dialogue over the existing NPC conversation owner.
use oteryn_gameplay_content::content::npc_catalogue::premium_services::PremiumNpcService;
use oteryn_gameplay_content::content::npc_catalogue::rotem_valos::PROMOTION_SERVICE;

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
        PremiumNpcService::PhoenixPreparation => "Do you want me to prepare you to receive the Spark of the Phoenix from Pydar?".into(),
        PremiumNpcService::Henricus => "Do you want all five regular blessings at your current level price plus 10%? You must have completed The Inquisition Quest and hold none of these blessings.".into(),
        PremiumNpcService::Promotion { service } if service == PROMOTION_SERVICE => {
            "Do you want to be promoted in your vocation for 20000 gold?".into()
        }
        PremiumNpcService::Promotion { .. } => {
            "Do you want to be promoted for 20000 gold coins?".into()
        }
        PremiumNpcService::Blessing(blessing) => format!(
            "Do you want to buy {} at the price for your current level?",
            blessing.name
        ),
    }
}

#[cfg(test)]
#[path = "npc_promotion_tests.rs"]
mod tests;
