# Server gaps, rounds 1 and 2: what the server reads now

Code: branch claude/happy-davinci-ijz3wy-s2mem, commit e5863c0a5e223d06aedbe290935c0e0f3366f172 (compiles; tests are running, not in staging yet).

- <lane>-SHAPES.md: new fields and row formats. <lane>-CONTENT.md: rows that make each point visible. <lane>-POINTS.md: verdict per point.
- "Patch request" notes in these files are done in the code: carried items on a step-in row (Demon Oak),
  a Task Board purchase as a quest step ("programme": {"purchase": {"offer": N}}),
  and the script check {"knows_spell": {"any_of": [spell key]}}. A misspelled spell key is not refused; it is never true.
- content/cosmetics/item-light.json (482 worn items that give light) is added by the server lane in #4194.
- Monsters have no light value in the content yet.
