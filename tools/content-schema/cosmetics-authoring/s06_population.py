"""Generate the offline S06 acquisition audit from the captured category responses."""

import argparse
import json
import re
import sqlite3
import sys
import unicodedata
from collections import defaultdict
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
SNAPSHOT = HERE / "s06-wiki-catalogue.json"
OUTPUT = ROOT / "docs/reference/content-prep/s06-cosmetic-population.json"
AUTHORING = "content/cosmetics/outfits/authoring.json"
FANDOM = HERE / "s06-fandom-catalogue.json"
MONK_ADDONS = (
    "docs/reference/content-prep/outfits-content-1/source-correction-check.json"
)
TAMING = "content/cosmetics/taming-native.json"
STORE = "rulesets/economy/store/cosmetics.json"
ITEMS = "tools/content-schema/native-gameplay/item-cosmetic-actions-native.json"
REWARDS = "crates/gameplay/quests/src/quest/reward_callbacks.rs"
WORLD = "crates/gameplay/quests/src/quest/world_callbacks.rs"
TASK_BOARD_CATALOGUE = "content/quests/task-board-catalogue.json"
# The audit identifies the runtime binding, even when its offers come from JSON.
TASK_BOARD = "crates/gameplay/quests/src/quest/task_board_catalogue.rs"
CRYSTAL_MOUNTS = (
    "https://github.com/zimbadev/crystalserver/blob/"
    "201189f871d23597b82caf88fd611454a2ddefb8/data/XML/mounts.xml"
)
CATEGORIES = {
    cat: "https://tibiawiki.com.br/api.php?action=query&list=categorymembers"
    f"&cmtitle=Category%3A{cat}&cmtype=page&cmlimit=500&format=json"
    for cat in ("Outfits", "Montarias")
}
# Names that differ between the two independent indexes. Mount identity
# remains unresolved where these sources disagree about a look or version.
OUTFIT_ALIASES = {"Brotherhood of Bones Outfits": "Brotherhood Outfits"}
MOUNT_ALIASES = {
    "Alpha Demonosaur": "Ancient Demonosaur",
    "Benevolent Coral Rhea": "Coral Rhea",
    "Benevolent Eventide Nandu": "Eventide Nandu",
    "Benevolent Savanna Ostrich": "Savanna Ostrich",
    "Finished Bright Percht Sleigh": "Bright Percht Sleigh Final",
    "Finished Cold Percht Sleigh": "Cold Percht Sleigh Final",
    "Finished Dark Percht Sleigh": "Dark Percht Sleigh Final",
    "Hell Demonosaur": "Hellish Demonosaur",
    "Ripptor": "Noxious Ripptor",
}


def read(path):
    return json.loads((ROOT / path).read_text(encoding="utf-8"))


def name_key(name):
    name = re.sub(
        r"\s*\((?:mount|montaria)\)$|\s+outfits?$", "", name, flags=re.IGNORECASE
    )
    folded = unicodedata.normalize("NFKD", name.casefold())
    return re.sub(r"[^a-z0-9]", "", folded)


def capture_fandom(database):
    """Extract identity and acquisition fields from the local wiki export."""
    boxes = re.compile(r"\{\{\s*infobox[ _]+(mount|outfit)\b", re.IGNORECASE)
    fields = re.compile(r"^\|\s*(\w+)\s*=[ \t]*([^\n]*)", re.MULTILINE)
    catalogue = {"mount": [], "outfit": []}
    with sqlite3.connect(database.resolve().as_uri() + "?mode=ro", uri=True) as archive:
        pages = archive.execute(
            "SELECT page_id,title,revised,wikitext FROM pages "
            "WHERE namespace=0 AND lower(wikitext) LIKE '%infobox%' ORDER BY page_id"
        )
        for page, title, revision, source in pages:
            source = re.sub(r"<!--.*?-->", "", source, flags=re.DOTALL)
            box = boxes.search(source)
            if not box:
                continue
            infobox = re.split(
                r"^}}", source[box.end() :], maxsplit=1, flags=re.MULTILINE
            )[0]
            values = {}
            for field, value in fields.findall(infobox):
                values.setdefault(field, value.strip())
            kind = box[1].lower()
            if kind == "mount":
                looks = [
                    int(look) for look in re.findall(r"\d+", values.get("mount_id", ""))
                ]
                acquisition = {
                    k: values[k]
                    for k in ("taming_method", "event", "price", "pricecurrency")
                    if values.get(k)
                }
            else:
                looks = [int(values[field]) for field in ("male_id", "female_id")]
                acquisition = {
                    k: values[k]
                    for k in (
                        "primarytype",
                        "outfit",
                        "addons",
                        "store",
                        "fulloutfitprice",
                        "status",
                    )
                    if values.get(k)
                }
                if values.get("currency") == "[[Tibiadrome|Drome Points]]":
                    acquisition["currency"] = values["currency"]
                notes = values.get("notes", "")
                if "Invite New Players" in notes and "[[Store]]" in notes:
                    acquisition["commerce"] = "invitee Store purchases"
            catalogue[kind].append(
                {
                    "page": page,
                    "title": title,
                    "revised": revision,
                    "looks": looks,
                    "acquisition": acquisition,
                }
            )
    FANDOM.write_text(render_rows({}, catalogue), encoding="utf-8")


def outfit_identity(row):
    return row["male"]["id"], row["female"]["id"]


def outfit_pair(identity):
    # Acquisition belongs to the outfit. Some archived sex labels differ from
    # native authoring, so compare the pair without asserting a sex correction.
    return (
        tuple(sorted(identity))
        if all(isinstance(look, int) for look in identity)
        else None
    )


def entry_documents(directory):
    """The r4_ entry files the build embeds; it refuses any other r4_ name, and so does this."""
    entries = sorted(directory.glob("r4_*"))
    for entry in entries:
        if (
            not re.fullmatch(r"r4_[a-z0-9_]+\.json", entry.name)
            or entry.is_symlink()
            or not entry.is_file()
        ):
            raise ValueError(f"invalid quest entry document: {entry}")
    return entries


def registered_quest_documents(path, *entry_directories):
    registrations = (ROOT / path).read_text(encoding="utf-8").split("mod tests {", 1)[0]
    listed = re.findall(
        r'include_str!\(\s*"\.\./\.\./\.\./\.\./\.\./(content/quests/[^"]+)"',
        registrations,
    )
    # The build also embeds every r4_ entry file of these directories.
    entries = [
        entry.relative_to(ROOT).as_posix()
        for directory in entry_directories
        for entry in entry_documents(ROOT / "content/quests" / directory)
    ]
    return sorted({*listed, *entries})


def acquisition_routes(document):
    outfits = {r["key"]: r for r in document["outfits"]}
    mounts = {r["key"]: r["look"]["id"] for r in document["mounts"]}
    routes = defaultdict(set)

    def add(identity, part, kind, path, key):
        routes[identity, part].add((kind, path, key))

    def outfit(key, part, kind, path, source):
        if key in outfits:
            add(outfit_pair(outfit_identity(outfits[key])), part, kind, path, source)

    for key, row in outfits.items():
        if row["starter_male"] or row["starter_female"]:
            outfit(key, 0, "starter", AUTHORING, key)
        for part in range(1, row["addon_count"] + 1):
            if (row["starter_addons_male"] | row["starter_addons_female"]) & (
                1 << (part - 1)
            ):
                outfit(key, part, "starter", AUTHORING, key)

    for row in read(TAMING):
        target = row.get("target_item_key") or row["creature_key"]
        required = row.get("required_items") or [row["item_key"]]
        kind = "construction" if len(required) > 1 else "taming"
        add(
            mounts[row["mount_key"]],
            0,
            kind,
            TAMING,
            f"{' + '.join(required)} on {target}",
        )

    store = read(STORE)
    for offer in store["offers"]:
        key = offer["unlock_key"]
        # The owner excluded these two donor offers. The server catalogue
        # is maintained independently of this acquisition report.
        if key in {"oteryn:outfit.dragon_slayer", "oteryn:outfit.lion_of_war"}:
            continue
        preview = offer["preview"]
        if preview["key"] != key or offer["price"] <= 0:
            continue
        if (
            preview["kind"] == 3
            and key in mounts
            and store["source"]["mount_looks"].get(key) == mounts[key]
        ):
            add(mounts[key], 0, "store", STORE, offer["key"])
        if (
            preview["kind"] == 2
            and key in outfits
            and tuple(store["source"]["outfit_looks"].get(key, ()))
            == outfit_identity(outfits[key])
        ):
            for part in range(outfits[key]["addon_count"] + 1):
                outfit(key, part, "store", STORE, offer["key"])

    grants = {r["grant_key"]: r for r in document["grant_mappings"]}
    admitted = {(r["item_key"], r["donor"]) for r in document["item_acquisitions"]}
    item_catalogue = read(ITEMS)
    for rule in item_catalogue["rules"]:
        item = f"oteryn:item.tibia.i{rule['item_id']}"
        if (
            rule["mode"].startswith("random_")
            or rule["donor"].startswith("data-crystal/scripts/special/")
        ) and (item, rule["donor"]) not in admitted:
            continue
        for choice in rule["choices"]:
            for grant in choice.get("grants", []) + choice.get("complete_grants", []):
                mapping = grants.get(grant)
                if (
                    not mapping
                    or item_catalogue["provenance"]
                    not in mapping["compatible_provenance"]
                ):
                    continue
                target = mapping["target"]
                if target["kind"] == "Mount":
                    add(mounts[target["mount_key"]], 0, "item_use", ITEMS, item)
                else:
                    outfit(
                        target["outfit_key"],
                        target.get("addon", 0),
                        "item_use",
                        ITEMS,
                        item,
                    )

    def outfit_reward(reward, include_base, kind, path, key):
        if not reward:
            return
        target = reward["outfit"]
        sex = f"{reward['sex']}/" if reward.get("sex") else ""
        for part in range(0 if include_base else 1, 3):
            if part and not reward["addons"] & (1 << (part - 1)):
                continue
            mapping = grants.get(f"{target}/quest-grant/{sex}{part}")
            if (
                mapping
                and "crystal-9f5a72c-quest-rewards-v1"
                in mapping["compatible_provenance"]
                and (
                    target == mapping["target"]["outfit_key"]
                    or target in mapping.get("outfit_aliases", [])
                )
            ):
                outfit(target, part, kind, path, key)

    for path in registered_quest_documents(
        REWARDS, "npc-callbacks", "native-reward-callbacks"
    ):
        for callback in read(path).get("callbacks", []):
            kind = (
                "quest"
                if callback.get("world_claim") or callback.get("carried_item")
                else "npc"
            )
            if mount := callback.get("mount"):
                add(mounts[mount], 0, kind, path, callback["key"])
            for reward in [callback.get("outfit"), *callback.get("outfits", [])]:
                outfit_reward(
                    reward, not callback.get("addon_only"), kind, path, callback["key"]
                )

    for path in registered_quest_documents(WORLD, "world-callbacks"):
        for callback in read(path).get("callbacks", []):
            effects = callback.get("effects", {})
            if not isinstance(effects, dict):
                continue
            outfit_reward(
                effects.get("outfit_reward"), True, "quest", path, callback["key"]
            )
            mount = effects.get("mount_reward")
            if mount and mount["mount"] in mounts:
                add(mounts[mount["mount"]], 0, "quest", path, callback["key"])

    # These source owners are implemented as native dispatch bindings.
    add(
        1417,
        0,
        "npc",
        "crates/gameplay/content/src/content/native_gameplay/cosmetics_view.rs",
        "Tibiadrome selector 17",
    )
    add(
        (1206, 1207),
        0,
        "npc",
        "crates/gameplay/content/src/content/native_gameplay/cosmetics_view.rs",
        "Tibiadrome selector 18",
    )
    outfit(
        "oteryn:outfit.newly_wed",
        0,
        "npc",
        "crates/gameplay/content/src/content/native_gameplay/cosmetics_view.rs",
        "Lynda marriage",
    )
    add(
        mounts["oteryn:content.mount.reliable_ram"],
        0,
        "quest",
        "crates/gameplay/quests/src/quest/targuna_ram.rs",
        "Targuna hungry ram use",
    )

    for offer in read(TASK_BOARD_CATALOGUE)["shop_offers"]:
        number = str(offer["id"])
        look = offer["appearance_or_item"]
        if offer["kind"] == "Mount":
            add(look, 0, "task_board", TASK_BOARD, number)
        elif offer["kind"] == "Outfit":
            for row in outfits.values():
                if look in outfit_identity(row):
                    outfit(row["key"], offer["addon"], "task_board", TASK_BOARD, number)

    return routes


def generate():
    snapshot = read(SNAPSHOT)
    document = read(AUTHORING)["document"]
    routes = acquisition_routes(document)
    parts = []
    fandom = read(FANDOM)
    monk_addons = read(MONK_ADDONS)
    outfit_pages = {name_key(row["title"]): row for row in fandom["outfit"]}
    mount_pages = {name_key(row["title"]): row for row in fandom["mount"]}

    native_outfits = defaultdict(set)
    for row in document["outfits"]:
        native_outfits[name_key(row["key"].rsplit(".", 1)[-1].replace("_", " "))].add(
            outfit_identity(row)
        )
    native_mounts = defaultdict(set)
    for row in document["mounts"]:
        native_mounts[name_key(row["key"].rsplit(".", 1)[-1].replace("_", " "))].add(
            row["look"]["id"]
        )
    donor_mounts = defaultdict(set)
    for name, look in snapshot["crystal_mount_looks"].items():
        donor_mounts[name_key(name)].add(look)

    def append(family, name, refs, identity, part, archived):
        matching = routes.get((identity, part)) if identity is not None else None
        if (
            archived
            and part
            and archived["page"] == 108263
            and not archived["acquisition"].get("addons")
        ):
            availability = "UNAVAILABLE"
            refs = [*refs, monk_addons["source_url"], monk_addons["official_reference"]]
        elif (
            archived
            and part
            and "unavailable" in archived["acquisition"].get("addons", "").lower()
        ):
            availability = "UNAVAILABLE"
        elif archived and part and not archived["acquisition"].get("addons"):
            availability = "UNCONFIRMED"
        else:
            availability = None
        acquisition = archived["acquisition"] if archived else {}
        method = acquisition.get("taming_method", "")
        if availability == "UNAVAILABLE" or re.fullmatch(
            r"(?:This mount (?:is|was) )?[Nn]o longer (?:obtainable|available)[.!]?",
            method,
        ):
            status = "UNAVAILABLE"
        elif (
            acquisition.get("commerce")
            or acquisition.get("store", "").lower() == "yes"
            or method.lower().startswith(
                (
                    "buying it on tibia.com",
                    "buying it via the [[store]]",
                    "buying it in the [[store]]",
                    "buying it from the [[store]]",
                    "buy it from the [[store]]",
                )
            )
        ):
            status = "STORE"
        elif matching:
            status = (
                "GAME" if any(kind != "store" for kind, _, _ in matching) else "STORE"
            )
        elif (
            method
            or acquisition.get("currency") == "[[Tibiadrome|Drome Points]]"
            or acquisition.get("event")
            or acquisition.get("status") == "event"
            or "see [[" in acquisition.get("addons" if part else "outfit", "").lower()
        ):
            status = "UNIMPLEMENTED"
        else:
            status = "MISSING"
        parts.append(
            {
                "kind": "addon" if part else family,
                "name": name,
                **({"addon": part} if part else {}),
                "reference": refs,
                **({"look_match": identity} if identity is not None else {}),
                **({"archive_revision": archived["revised"]} if archived else {}),
                **(
                    {"archive_looks": archived["looks"]}
                    if archived and archived["looks"]
                    else {}
                ),
                **({"reference_availability": availability} if availability else {}),
                **(
                    {"global_acquisition": archived["acquisition"]}
                    if archived and archived["acquisition"]
                    else {}
                ),
                "status": status,
                "oteryn": (
                    [
                        {"kind": kind, "file": path, "key": key}
                        for kind, path, key in sorted(matching)
                    ]
                    if matching
                    else status
                ),
            }
        )

    def append_page(family, name, refs, archived):
        if archived:
            refs.append(f"https://tibia.fandom.com/?curid={archived['page']}")
        if family == "outfit":
            key = name_key(OUTFIT_ALIASES.get(name, name))
            candidates = native_outfits[key]
            identity = (
                tuple(archived["looks"])
                if archived
                else next(iter(candidates))
                if len(candidates) == 1
                else None
            )
            for part in range(3):
                append(
                    family,
                    name,
                    refs,
                    outfit_pair(identity) if identity else None,
                    part,
                    archived,
                )
        else:
            key = name_key(MOUNT_ALIASES.get(name, name))
            candidates = set(native_mounts[key])
            if key in donor_mounts:
                refs.append(CRYSTAL_MOUNTS)
                candidates.update(donor_mounts[key])
            if archived:
                identity = archived["looks"][0] if len(archived["looks"]) == 1 else None
            else:
                identity = next(iter(candidates)) if len(candidates) == 1 else None
            append(family, name, refs, identity, 0, archived)

    for family, category, pages, aliases in (
        ("outfit", "Outfits", outfit_pages, OUTFIT_ALIASES),
        ("mount", "Montarias", mount_pages, {}),
    ):
        for page, name in snapshot[category]:
            archived = pages.pop(name_key(aliases.get(name, name)), None)
            append_page(
                family, name, [f"https://tibiawiki.com.br/?curid={page}"], archived
            )
        for archived in pages.values():
            append_page(family, archived["title"], [], archived)

    counts = {}
    for kind in ("outfit", "addon", "mount"):
        rows = [row for row in parts if row["kind"] == kind]
        counts[kind] = {
            "rows": len(rows),
            "bindings_found": sum(isinstance(row["oteryn"], list) for row in rows),
            **{
                status.lower(): sum(row["status"] == status for row in rows)
                for status in ("STORE", "UNAVAILABLE", "UNIMPLEMENTED", "MISSING")
            },
        }
    return {
        "counts": counts,
        "wiki_categories_retrieved": snapshot["retrieved"],
        "category_queries": CATEGORIES,
        "scope": (
            "Captured TibiaWiki BR categories plus the retained English MediaWiki export. "
            "Addon rows audit slots 1 and 2, including slots whose availability is unverified. "
            "A listed route is an authored Oteryn acquisition binding. World access, upstream "
            "item supply and per-character eligibility require separate verification. "
            "MISSING means the source is unconfirmed. UNIMPLEMENTED means a source is known but has no verified binding."
        ),
        "rows": sorted(
            parts, key=lambda r: (r["kind"], r["name"].casefold(), r.get("addon", 0))
        ),
    }


def render_rows(metadata, groups):
    blocks = [
        f"  {json.dumps(k)}: {json.dumps(v, ensure_ascii=False)}"
        for k, v in metadata.items()
    ]
    for key, records in groups.items():
        rows = ",\n".join(
            "    " + json.dumps(row, ensure_ascii=False) for row in records
        )
        blocks.append(f'  "{key}": [\n{rows}\n  ]')
    return "{\n" + ",\n".join(blocks) + "\n}\n"


def render():
    data = generate()
    return render_rows(
        {k: v for k, v in data.items() if k != "rows"}, {"rows": data["rows"]}
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    parser.add_argument(
        "--archive", type=Path, help="refresh the retained Fandom infobox snapshot"
    )
    args = parser.parse_args()
    if args.archive:
        if args.check:
            parser.error("--archive cannot be combined with --check")
        capture_fandom(args.archive)
    rendered = render()
    if args.check:
        if not OUTPUT.exists() or OUTPUT.read_text(encoding="utf-8") != rendered:
            sys.exit(f"Stale S06 acquisition manifest: {OUTPUT}")
    else:
        OUTPUT.write_text(rendered, encoding="utf-8")


if __name__ == "__main__":
    main()
