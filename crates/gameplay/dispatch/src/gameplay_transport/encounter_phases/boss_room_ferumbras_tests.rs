//! The fight behind the seven seals (ferumbras_ascension).
use super::*;

const VORTEX: u16 = 20121;
const CRYSTALS: [(u16, u16); 8] = [
    (33390, 31468),
    (33394, 31468),
    (33397, 31471),
    (33397, 31475),
    (33394, 31478),
    (33390, 31478),
    (33387, 31475),
    (33387, 31471),
];

impl Fight {
    /// The invaders that came by themselves stand on no tile that the test needs.
    fn clear_invaders(&mut self) -> Result<(), CarrierError> {
        for invader in self.actors("rift_invader") {
            self.runtime.remove_encounter_actor(invader)?;
        }
        Ok(())
    }

    /// One invader dies on this tile; the fight sees it join and then fall.
    fn sacrifice(&mut self, at: Position, second: &mut u64) -> Result<(), CarrierError> {
        self.clear_invaders()?;
        let invader = spawn(&mut self.runtime, &key("rift_invader"), local(at))?;
        assert!(self.tick(*second)?);
        self.runtime.remove_encounter_actor(invader)?;
        assert!(
            !self
                .fight
                .projected_death(invader, local(at), *second * SECOND)
        );
        *second += 1;
        assert!(self.tick(*second)?);
        Ok(())
    }

    fn crystals(&self, look: u16) -> usize {
        let of = |&&(x, y): &&(u16, u16)| self.objects.contains(&(tile(x, y, 14), look));
        CRYSTALS.iter().filter(of).count()
    }
}

#[test]
fn ferumbras_falls_through_crystals_splinters_and_essences() -> Result<(), CarrierError> {
    // creaturescripts_rift_invader_death.lua, movements_vortex.lua and the splinter and shell
    // deaths.
    let mut fight = enter(
        "ferumbras",
        &[
            ("ascending_ferumbras", 440_000),
            ("enthralled_demon", 8_200),
            ("rift_invader", 1_000),
            ("ferumbras_soul_splinter", 10_000),
            ("ferumbras_essence", 10_000),
            ("destabilized_ferumbras", 200_000),
            ("rift_fragment", 1_000),
            ("ferumbras_mortal_shell", 100_000),
        ],
    )?;
    let crystals = CRYSTALS.map(|(x, y)| tile(x, y, 14));
    fight.objects.extend(crystals.map(|at| (at, 14955)));
    fight.objects.insert((tile(33392, 31485, 14), 1949));
    assert!(fight.tick(0)?);
    assert!(!fight.kill("enthralled_demon", 0));
    let mut second = 1;
    // An invader that dies away from the crystals gives them nothing, but another one comes.
    fight.sacrifice(tile(33384, 31482, 14), &mut second)?;
    assert_eq!(fight.actors("rift_invader").len(), 1);
    assert!(!fight.said("NOOOOOOOOOOO!"));
    assert!(!fight.cried(tile(33392, 31473, 14), "ARGH!"));
    for (charged, crystal) in crystals.into_iter().enumerate() {
        for _ in 0..9 {
            fight.sacrifice(crystal, &mut second)?;
        }
        assert_eq!(fight.crystals(14961), charged, "nine are not enough");
        assert_eq!(fight.actors("ascending_ferumbras").len(), 1);
        fight.sacrifice(crystal, &mut second)?;
        assert_eq!(fight.crystals(14961), charged + 1);
        if charged == 0 {
            // A full crystal takes no more.
            fight.sacrifice(crystal, &mut second)?;
            assert_eq!(fight.crystals(14961), 1);
        }
    }
    fight.clear_invaders()?;
    assert!(fight.cried(tile(33392, 31473, 14), "ARGH!"));
    assert!(fight.said("NOOOOOOOOOOO!"));
    assert!(fight.actors("ascending_ferumbras").is_empty());
    assert_eq!(fight.actors("ferumbras_soul_splinter").len(), 8);

    assert!(!fight.kill("ferumbras_soul_splinter", second));
    second += 1;
    assert!(fight.tick(second)?);
    let essences = fight.actors("ferumbras_essence");
    assert_eq!(essences.len(), 8);
    // The last invader left a vortex on the last crystal for ten seconds.
    let last = crystals[7];
    assert!(fight.fight.placed.contains(&(last, VORTEX)));
    for (eaten, essence) in essences.into_iter().take(7).enumerate() {
        assert_eq!(fight.actors("ferumbras_essence").len(), 8 - eaten);
        assert!(fight.actors("destabilized_ferumbras").is_empty());
        walk(&mut fight.runtime, essence, local(last))?;
        second += 1;
        assert!(fight.tick(second)?);
    }
    assert_eq!(fight.actors("ferumbras_essence").len(), 1);
    assert_eq!(fight.actors("destabilized_ferumbras").len(), 1);
    assert_eq!(fight.actors("rift_fragment").len(), 15);

    assert!(!fight.kill("destabilized_ferumbras", second), "not yet");
    second += 1;
    assert!(fight.tick(second)?);
    assert!(fight.said("AAAAAAAAAAAAAAAAAAHHHHHHHHHHHHHH!"));
    let shell = *fight
        .actors("ferumbras_mortal_shell")
        .first()
        .ok_or(CarrierError::PlanConflict)?;
    assert!(fight.kill("ferumbras_mortal_shell", second));
    second += 1;
    assert!(fight.tick(second)?);
    assert!(fight.told(
        "You have defeated ferumbras mortal shell. You can challenge this boss again in 13 days and 20 hours."
    ));
    assert!(fight.fight.cues.contains(&Cue::Item {
        at: local(tile(33392, 31485, 14)),
        appearance: 22761,
        remove: false
    }));
    // The kill replaces the twenty days of the entry, for whoever did damage.
    let share = RewardDamageShare {
        character: crate::foundation::CharacterId::decode(&[
            1, 1, 1, 1, 1, 1, 0x70, 1, 0x80, 1, 1, 1, 1, 1, 1, 1,
        ])
        .map_err(|_| CarrierError::PlanConflict)?,
        total: 10,
        summon: 0,
        lease_generation: None,
        session: Some(fight.party[1].1),
        last_damage_at_ms: None,
    };
    let owed: Vec<_> = fight
        .fight
        .kill_charges(shell, &[share], &fight.party)
        .into_iter()
        .map(|charge| (charge.session, charge.cooldown_s, charge.replaces))
        .collect();
    assert_eq!(owed, [(fight.party[1].1, 1_195_200, true)]);
    Ok(())
}
