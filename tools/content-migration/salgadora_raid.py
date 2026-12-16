"""Author the recurring Salgadora defence from the published Make Believe route."""

REVISION = "201189f871d23597b82caf88fd611454a2ddefb8"
WIKI = "https://www.tibiawiki.com.br/index.php?curid=67437&oldid=440735"
KEY = "oteryn:raid.salgadora_moonspawn_invasion"
AREA = "oteryn:raid-area.salgadora_moonspawn_invasion.east_defences"


def entry(name: str, count: int, x: int, y: int, radius: int) -> dict:
    slug = name.lower().replace(" ", "_")
    return {
        "creature": f"oteryn:creature.{slug}",
        "source_name": name,
        "amount": {"min": count, "max": count},
        "area_anchor": f"{AREA}.{slug}",
        "area": {
            "from": {"x": x - radius, "y": y - radius, "floor": 7},
            "to": {"x": x + radius, "y": y + radius, "floor": 7},
        },
        "boss": False,
        "spawn_mode": "area",
        "source": {
            "source": f"crystal:{REVISION}:data-global/monster/summer_update_2026/{slug}.lua",
        },
    }


def record() -> dict:
    return {
        "key": KEY,
        "name": "Salgadora Moonspawn Invasion",
        "kind": "calendar",
        "wiki_area": "Salgadora",
        "boss_names": [],
        "wiki_records": [],
        "wiki_sources": ["wiki:67437:440735"],
        "sources": [
            {
                "source": WIKI,
                "evidence": "The city is invaded every thirty minutes; the Juggernaut appears in a later wave.",
            },
            {
                "source": "oteryn-authored:salgadora-invasion/quest-r1",
                "evidence": "Two waves on the east approach: four moonspawn followed by a single Juggernaut.",
            },
        ],
        "schedule": {
            "kind": "calendar",
            "window": {"start_month": 1, "start_day": 1, "end_month": 12, "end_day": 31},
            "interval_ms": 30 * 60 * 1000,
            "repeat": True,
            "source": {"source": WIKI},
        },
        "variants": [
            {
                "key": "oteryn:raid-variant.salgadora_moonspawn_invasion",
                "unresolved": [],
                "announcements": [
                    {
                        "kind": "warning",
                        "delay_ms": 0,
                        "text": "Moonspawn are approaching Salgadora from the east!",
                    },
                ],
                "waves": [
                    {
                        "delay_ms": 0,
                        "entries": [
                            entry("Moonspawn Blightspitter", 2, 34095, 32521, 2),
                            entry("Moonspawn Oozecrown", 2, 34100, 32523, 2),
                        ],
                    },
                    {"delay_ms": 25000, "entries": [entry("Moonspawn Juggernaut", 1, 34097, 32522, 1)]},
                ],
            },
        ],
        "variant_group": None,
        "end": {"kind": "despawn_after", "despawn_after_ms": 360000},
        "inactive_reasons": [],
    }
