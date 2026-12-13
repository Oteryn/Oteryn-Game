# Prey first bonus grade

- The November 15, 2026 Tibia Global client capture records an active XP bonus of +13%.
  The deployed XP formula is `3 * grade + 10`, so the observed bonus is grade 1.
  Ordinary bonus rerolls increase the grade below 10. [Global client capture](evidence/2026-11-15-global-client/ct-static-prey.md#L2-L5)
- The TibiaWiki Prey System page reports an overall range of 5% to 40%. [TibiaWiki](https://www.tibiawiki.com.br/index.php?title=Prey_System&oldid=443297)
- Crystal and Canary initialize the grade at 1 and draw from `[bonusRarity + 1, 10]` on first
  selection, yielding grades 2 through 10. [Crystal draw](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/src/io/ioprey.cpp#L49-L55) · [Crystal initializer](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/src/io/ioprey.hpp#L145) · [Canary draw](https://github.com/opentibiabr/canary/blob/52550d5e3c0ffe565f4bd1014f4e5575abf1059b/src/io/ioprey.cpp#L41-L47) · [Canary initializer](https://github.com/opentibiabr/canary/blob/52550d5e3c0ffe565f4bd1014f4e5575abf1059b/src/io/ioprey.hpp#L137)
- Oteryn assumes a uniform first draw across grades 1 through 10. The deployed formulas give XP
  and loot 13–40%, damage 7–25%, and reduction 12–30%. [Bonus grade formulas](../../../apps/game-server/migrations/0152_prey_slot_state.sql#L25-L30)
