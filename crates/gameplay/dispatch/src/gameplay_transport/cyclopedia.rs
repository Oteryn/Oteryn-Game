//! Basic Cyclopedia on the real admitted connection, owner option A.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
use super::guild_intent::GuildReply;
#[cfg(test)]
use crate::domain::cyclopedia::BasicArea;
use oteryn_protocol_oteryn::cyclopedia as wire;

#[path = "cyclopedia/atlas.rs"]
mod atlas;
#[path = "cyclopedia/content.rs"]
pub(super) mod content;
#[path = "cyclopedia/overview.rs"]
mod overview;
#[path = "cyclopedia/raid_warnings.rs"]
mod raid_warnings;
#[path = "cyclopedia/respawn.rs"]
mod respawn;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::cyclopedia::discoverable_subareas;
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::cyclopedia::{
    discovery_roster, offered,
};
pub(super) use respawn::RespawnInitRefusal;
#[path = "cyclopedia/speed.rs"]
mod speed;
#[path = "cyclopedia/step.rs"]
mod step;

// Crystal 201189f8 discovery_geometry.lua:7-34, discovery_system.lua:528-537.
// Gnome Deep Hub and Water are map roots but are outside the discovery roster.

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn cyclopedia_content(&self) -> Option<()> {
        self.progression().cyclopedia_content()
    }
    pub(super) async fn cyclopedia_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        kind: u32,
        payload: &[u8],
    ) -> GuildReply {
        if kind == wire::COMMAND_TYPE_CYCLOPEDIA_SPEED_QUERY {
            return self.cyclopedia_speed_wire(admitted, id, payload).await;
        }
        if kind == wire::COMMAND_TYPE_CYCLOPEDIA_QUERY && payload.first() == Some(&128) {
            return self.cyclopedia_atlas_wire(admitted, id, payload).await;
        }
        if kind == wire::COMMAND_TYPE_CYCLOPEDIA_QUERY
            && payload.first() == wire::raid_warnings::QUERY.first()
        {
            return raid_warnings::dispatch(self, admitted, id, payload).await;
        }
        self.cyclopedia_basic_wire(admitted, id, kind, payload)
            .await
    }
    pub(super) async fn cyclopedia_basic_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        kind: u32,
        payload: &[u8],
    ) -> GuildReply {
        self.progression()
            .cyclopedia_basic_wire(admitted, id, kind, payload)
            .await
    }
}
macro_rules! authority_methods {
    () => {
        fn cyclopedia_available(&self) -> bool {
            false
        }
        fn cyclopedia_command(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _id: u64,
            _kind: u32,
            _payload: &[u8],
        ) -> impl std::future::Future<Output = $crate::gameplay_transport::guild_intent::GuildReply>
        {
            async { $crate::gameplay_transport::guild_intent::GuildReply::Rejected }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        fn cyclopedia_available(&self) -> bool {
            self.cyclopedia_content().is_some()
        }
        async fn cyclopedia_command(
            &self,
            admitted: connection::AdmittedSession,
            id: u64,
            kind: u32,
            payload: &[u8],
        ) -> guild_intent::GuildReply {
            self.cyclopedia_wire(admitted, id, kind, payload).await
        }
    };
}
pub(super) use composed_methods;

#[cfg(test)]
mod milestone_tests {
    use super::*;
    use oteryn_world_bundle::subarea::{Area, Mask, Run, Table};

    #[test]
    fn discovery_milestone_roster_requires_playable_subareas()
    -> Result<(), Box<dyn std::error::Error>> {
        let areas = [
            (1, None),
            (3, None),
            (18, None),
            (51, Some(1)),
            (52, Some(1)),
            (53, Some(1)),
            (54, Some(3)),
            (55, Some(18)),
            (10, None),
            (441, Some(10)),
        ]
        .into_iter()
        .map(|(id, parent)| Area {
            id,
            key: format!("oteryn:content.area.fixture{id}"),
            name: format!("Area {id}"),
            parent,
            source_record_sha256: "a".repeat(64),
            town_id: None,
            hometown: false,
            temple: None,
        })
        .collect();
        let masks = [(51, 16), (53, 7), (54, 16), (55, 0), (441, 16)]
            .into_iter()
            .map(|(subarea, admitted_tiles)| Mask {
                subarea,
                admitted_tiles,
                source_tiles: 16,
                asset: String::new(),
                compressed_sha256: "a".repeat(64),
                bmp_sha256: "a".repeat(64),
                source_record_sha256: "a".repeat(64),
            })
            .collect();
        let runs = [(51, 16), (53, 7), (54, 16), (441, 16)]
            .into_iter()
            .enumerate()
            .map(|(y, (subarea, size))| Run {
                floor: -7,
                y: y as u16,
                begin: 0,
                end: size,
                subarea,
            })
            .collect();
        let table = Table {
            areas,
            masks,
            runs,
            ..Table::default()
        };
        let sampling = BasicArea::embedded().ok_or("discovery sampling catalogue")?;
        assert_eq!(
            discoverable_subareas(&table, &sampling, |_| false),
            [(1, 51), (3, 54)]
        );
        assert_eq!(
            discoverable_subareas(&table, &sampling, |pos| pos.x == 0 && pos.y == 0),
            [(3, 54)]
        );
        Ok(())
    }
}
