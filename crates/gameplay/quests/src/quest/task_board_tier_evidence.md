# Task Board difficulty thresholds

| Tier | Weekly Tasks | Bounty Tasks |
| --- | --- | --- |
| Beginner | No tier requirement (level 1) | No tier requirement (level 1) |
| Adept | Level 30 | Level 30 |
| Expert | Level 150 | Level 150 |
| Master | Level 400 | Level 400 |

- **TIBIAWIKI_STRUCTURED.** Each Weekly value comes from “Dificuldade Semanal” (page 66515, revision 450081). Each Bounty value comes from “Níveis de Dificuldade” (page 66487, revision 450784). Read via the MediaWiki API on 2026-11-30. [Weekly Tasks](https://www.tibiawiki.com.br/index.php?oldid=450081) · [Bounty Tasks](https://www.tibiawiki.com.br/index.php?oldid=450784)
- **OTS_HYPOTHESIS_ONLY.** Canary `main` at `47dfd51f45280a59a1d3e50ba7edd573d7234446` uses 1, 30, 150, 400 for both. Level 1 represents the absence of a tier requirement for a valid character. [Thresholds](https://github.com/opentibiabr/canary/blob/47dfd51f45280a59a1d3e50ba7edd573d7234446/data/modules/scripts/taskboard/settings.lua#L199-L243) · [Weekly and Bounty callers](https://github.com/opentibiabr/canary/blob/47dfd51f45280a59a1d3e50ba7edd573d7234446/data/modules/scripts/taskboard/rules.lua#L744-L766)
- **OTS_HYPOTHESIS_ONLY.** Crystal `main` at `201189f871d23597b82caf88fd611454a2ddefb8` uses 8, 30, 150, 300 for both. TibiaWiki BR supplies the Beginner and Master corrections. [Weekly thresholds](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/src/io/ioweeklytasks.cpp#L1031-L1044) · [Bounty caller](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/src/io/iobountytasks.cpp#L309-L324)
- **English TibiaWiki.** The retained MediaWiki export of “Task Board” (2026-05-26T22:45:44Z) describes both programmes. It gives no difficulty level requirements. The live MediaWiki API returned HTTP 402. [Task Board](https://tibia.fandom.com/wiki/Task_Board)
