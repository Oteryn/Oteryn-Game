"""Current Global coin weights in hundredths of an ounce."""

# TibiaWiki Gold Coin (15.12.c7d92c), Platinum Coin, and Crystal Coin.
WEIGHTS = {
    "oteryn:item.tibia.i3031": 1,
    "oteryn:item.tibia.i3035": 10,
    "oteryn:item.tibia.i3043": 10,
}


def apply_weight(item, key):
    if key in WEIGHTS:
        item["semantics"]["physical"]["value"]["weight"] = {
            "state": "KNOWN", "value": WEIGHTS[key],
        }
