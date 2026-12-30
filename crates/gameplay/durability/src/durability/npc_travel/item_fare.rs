//! Voluntary payment for a guaranteed destination. See Crystal 201189f8
//! data-global/npc/buddel.lua:53-126 and https://tibia.fandom.com/wiki/Buddel.
use super::TravelRoute;

oteryn_gameplay_domain::content_profile!(
    include_str!("../../../../../../content/services/travel/item-fare.json"),
    service: Key,
    item: Key,
    recipe: Key,
    offer: Key,
    cash: Key,
);

pub(super) fn payment(route: &TravelRoute) -> Option<(&'static str, &'static str)> {
    (route.service == PROFILE.service).then_some((PROFILE.item, PROFILE.recipe))
}

impl super::PaidTravelRequest {
    pub fn item_offer(route: &TravelRoute) -> Option<&'static str> {
        payment(route).map(|_| PROFILE.offer)
    }

    pub fn cash_offer(route: &TravelRoute, fare: u64) -> String {
        PROFILE
            .cash
            .replace("{fare}", &fare.to_string())
            .replace("{destination}", &route.keyword)
    }
}
