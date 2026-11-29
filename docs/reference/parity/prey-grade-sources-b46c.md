# b46c Prey first bonus grade

1. **Tibia Global, 2026-11-15.** The capture records “Cyclopedia says Bonus XP +13%” and “Your current bonus (+13%) Bonus XP will not be affected.” The XP formula `3 * grade + 10` gives grade 1. Bonus rerolls increase the grade below 10, so grade 1 originates on a first draw. [Global client capture](evidence/2026-11-15-global-client/ct-static-prey.md#L2-L5)
2. **TibiaWiki, checked 2026-11-29.** The requested Prey page returned HTTP 404. The available Prey System page says “O valor do bônus pode variar entre 5% e 40%.” It gives an overall range. The Global capture supplies the grade-1 observation. [Requested Prey page](https://www.tibiawiki.com.br/wiki/Prey) · [TibiaWiki Prey System](https://www.tibiawiki.com.br/index.php?title=Prey_System&oldid=443297)
3. **Crystal `201189f8` and Canary `52550d5e`, fetched 2026-11-29.** Both initialize with `uint8_t bonusRarity = 1;` and run the following line in `PreySlot::reloadBonusValue` on first selection. This yields `[2, 10]`, a recorded difference. [Crystal source](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/src/io/ioprey.cpp#L49-L55) · [Crystal initializer](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/src/io/ioprey.hpp#L145) · [Canary source](https://github.com/opentibiabr/canary/blob/52550d5e3c0ffe565f4bd1014f4e5575abf1059b/src/io/ioprey.cpp#L41-L47) · [Canary initializer](https://github.com/opentibiabr/canary/blob/52550d5e3c0ffe565f4bd1014f4e5575abf1059b/src/io/ioprey.hpp#L137)

   ```cpp
   bonusRarity = static_cast<uint8_t>(uniform_random(bonusRarity + 1, 10));
   ```

4. **Oteryn assumption.** The first grade is uniform in `[1, 10]`. Global establishes that grade 1 occurs. The deployed grade formulas give XP and loot 13–40%, damage 7–25%, and reduction 12–30%.
