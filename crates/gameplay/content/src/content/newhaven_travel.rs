//! The two free tutorial departures. Anna follows Crystal 201189f8 anna.lua:67-107;
//! the seagull's destination and double confirmation follow pinned Crystal e5519f2e.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewhavenRoute {
    Anna,
    Seagull,
}

mod source {
    type Departure<'a> = (&'a str, &'a str, (i32, i32, i16), u32);
    oteryn_gameplay_domain::content_profile!(
        include_str!("../../../../../content/npcs/newhaven-routes.json"),
        departures: [(Key, Key, (i32, i32, i16), u32); 2],
    );
    pub const DEPARTURES: [Departure<'static>; 2] = PROFILE.departures;
}
use source::DEPARTURES;
impl NewhavenRoute {
    pub fn for_npc(npc: &str) -> Option<Self> {
        match npc {
            value if value == DEPARTURES[0].0 => Some(Self::Anna),
            value if value == DEPARTURES[1].0 => Some(Self::Seagull),
            _ => None,
        }
    }
    pub const fn key(self) -> &'static str {
        match self {
            Self::Anna => DEPARTURES[0].1,
            Self::Seagull => DEPARTURES[1].1,
        }
    }
    pub const fn destination(self) -> (i32, i32, i16) {
        match self {
            Self::Anna => DEPARTURES[0].2,
            Self::Seagull => DEPARTURES[1].2,
        }
    }
    pub const fn min_level(self) -> u32 {
        match self {
            Self::Anna => DEPARTURES[0].3,
            Self::Seagull => DEPARTURES[1].3,
        }
    }
}

#[test]
fn newhaven_routes_loads() {
    for (npc, key, destination, level) in DEPARTURES {
        assert_eq!(
            NewhavenRoute::for_npc(npc).map(|route| (
                route.key(),
                route.destination(),
                route.min_level()
            )),
            Some((key, destination, level))
        );
    }
}
