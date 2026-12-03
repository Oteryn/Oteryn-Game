# NPC shop coverage for Tibia 15.30

Compared the Crystal `201189f871d23597b82caf88fd611454a2ddefb8` NPC shop tables against Oteryn main `c942431e12ecf46eda1b2dbd79df1d809b09b321`, including the linked services, regional and conditional shops, and restored subtype offers. Compared candidate gaps with Canary `47dfd51f45280a59a1d3e50ba7edd573d7234446` and pinned revisions from both wikis.

Four shops gained 20 offers. [Regional source rows](regional-additions.json) identify the Crystal path, digest and lines and cite the Canary and wiki witnesses for Captain Max (Calassa), Lyonel and Tanaro. [Domizian's source rows](../../tibiawiki/npc-trade-prices/quest-shops.json) cite each of his 17 prices and the An Ancient Feud unlock. Neither pinned donor ships a Domizian script. The generator resolves his offers against the native item profiles and derives the unlock from the existing Grimvale ritual's investigation access grant.

The comparison also covered these cases.

| NPCs | Disposition |
| --- | --- |
| Angus, Mortimer | Both wikis confirm the Crown Backpack sale after Explorer Society progress. The current conditional-shop owner would also gate or reject their existing ordinary offers if the backpack alone were added as a conditional shop. Crystal identifies Old Parchment as Lottery Ticket `5956`. Canary corrects Mortimer's row to `4831`, and the English wiki specifies asking by keyword. The pinned official item capture lacks a matching shop quote. |
| Alesar | The held Ice Rapier row needs its source trade access predicate. Alesar's existing conditional shop belongs to the shared quest-shop registry. |
| Black Bert, Captain Haba (open sea), George, Messenger of Santa, Valindara | Candidate items lack carried-inventory admission for the exact donor IDs. Valindara's Swan Feather sale also lacks wiki corroboration. |
| Cael | The wiki records the Dragon Throne Kit as a quest-gated Red Piece of Cloth exchange. The exact donor IDs lack carried-inventory admission. |
| Avriel, Gamon, Zora | Oteryn already applies item identity corrections. It retains the official Lightest Missile Rune and cup variants for Avriel and Zora and uses separate corrected kits for Gamon. No donor duplicate was added. |
| Elgar | The BR page is marked deprecated and the official capture supplies no parcel sale. [BR revision 356981](https://www.tibiawiki.com.br/index.php?curid=12330&oldid=356981) |
| Imbuement Assistant, The Lootmonger, Zuma Magehide | The remaining donor stock or delegated shop table lacks wiki corroboration for those NPCs. |
| Adolfo, Archery Rook, Dark Rodo, Dufi, Jimbim, Junior, Lara, Loot Buyer, Rashid of Island, Roger, Seller, Steven, Testserver Assistant | No matching Oteryn NPC declaration for the donor shop. |
| Cledwyn, Yana, Grizzly Adams | Main already represents the token prices and the Grizzly rank-gated offers. |
| Larry, Simon the Beggar, Squeekquek, The Forgemaster | Crystal has no priced literal rows in these ordinary shop tables. |
