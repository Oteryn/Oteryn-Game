"""Read and change interface nodes of a running dev-remote client. See HUD_PREVIEW.md."""
import argparse
import json
import os
import re
import urllib.error
import urllib.request

PORT_ENV = "OTERYN_DEV_REMOTE_PORT"
# Short type names; the full paths come from the client.
SHOWN = ("Node", "ComputedNode", "Text", "TextFont", "TextColor",
         "BackgroundColor", "BorderColor", "Visibility", "ChildOf")
SIDES = ("left", "right", "top", "bottom")
ALIASES = {"background": ("BackgroundColor", [".0"]),
           "font_size": ("TextFont", [".font_size"]),
           "text": ("Text", [".0"]),
           "text_color": ("TextColor", [".0"]),
           "visibility": ("Visibility", [""]),
           "border_color": ("BorderColor", [f".{side}" for side in SIDES])}
UNITS = {"px": "Px", "%": "Percent", "vw": "Vw", "vh": "Vh",
         "vmin": "VMin", "vmax": "VMax"}


def field(name):
    """A field name to a component's short name and the paths inside it."""
    if name in ALIASES:
        return ALIASES[name]
    head, _, rest = name.partition(".")
    if head in ALIASES and rest:
        return ALIASES[head][0], [f".{rest}"]
    if head in ("margin", "padding", "border") and not rest:
        return "Node", [f".{head}.{side}" for side in SIDES]
    return "Node", [f".{name}"]


def value(text, component="Node"):
    """`12px`, `50%`, `auto`, `#rrggbb[aa]`, JSON or a plain word such as `Flex`."""
    if component == "Text":
        return text
    if match := re.fullmatch(r"#([0-9a-fA-F]{6})([0-9a-fA-F]{2})?", text):
        raw = bytes.fromhex(match[1] + (match[2] or "ff"))
        return {"Srgba": dict(zip(("red", "green", "blue", "alpha"),
                                  (part / 255 for part in raw)))}
    if match := re.fullmatch(r"(-?\d+(?:\.\d+)?)(px|%|vw|vh|vmin|vmax)", text):
        return {UNITS[match[2]]: float(match[1])}
    if text == "auto":
        return "Auto"
    try:
        return json.loads(text)
    except ValueError:
        return text


class Client:
    def __init__(self, port):
        self.url = f"http://127.0.0.1:{port}/"
        # A proxy from the environment must not see these requests.
        self.http = urllib.request.build_opener(urllib.request.ProxyHandler({}))
        self.types = {path.rsplit("::", 1)[-1]: path
                      for path in self.call("world.list_components")}

    def call(self, method, params=None):
        body = json.dumps({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})
        try:
            with self.http.open(self.url, body.encode(), timeout=10) as reply:
                answer = json.load(reply)
        except (OSError, urllib.error.URLError) as error:
            raise SystemExit(f"No client answers on {self.url}: {error}") from None
        if "error" in answer:
            raise SystemExit(f"{method}: {answer['error']['message']}")
        return answer["result"]

    def rows(self, required, optional=()):
        found = self.call("world.query", {"data": {
            "components": [self.types[name] for name in required],
            "option": [self.types[name] for name in optional]}})
        return [(row["entity"], {path.rsplit("::", 1)[-1]: data
                                 for path, data in row["components"].items()})
                for row in found]

    def pick(self, target):
        """Every node with this Name, or the entity with this number."""
        if target.isdigit():
            return [int(target)]
        found = [entity for entity, data in self.rows(["Name", "Node"])
                 if data["Name"] == target]
        if not found:
            raise SystemExit(f"No node is named {target}")
        return found

    def show(self, entity):
        found = self.call("world.get_components", {
            "entity": entity, "components": [self.types[name] for name in SHOWN]})
        data = {path.rsplit("::", 1)[-1]: data for path, data in found["components"].items()}
        if "ComputedNode" in data:
            data["ComputedNode"] = {"size": data["ComputedNode"]["size"]}
        return data

    def set(self, entity, name, text):
        component, paths = field(name)
        for path in paths:
            self.call("world.mutate_components", {
                "entity": entity, "component": self.types[component],
                "path": path, "value": value(text, component)})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=os.environ.get(PORT_ENV),
                        help=f"default: {PORT_ENV}")
    commands = parser.add_subparsers(dest="command", required=True)
    listing = commands.add_parser("list", help="nodes by Name")
    listing.add_argument("filter", nargs="?", default="", help="part of the name")
    show = commands.add_parser("show", help="one node, by Name or entity number")
    show.add_argument("target")
    change = commands.add_parser("set", help="set a field of every node with this Name")
    change.add_argument("target")
    change.add_argument("field")
    change.add_argument("value")
    args = parser.parse_args()
    if not args.port:
        parser.error(f"pass --port or set {PORT_ENV}")
    client = Client(args.port)
    if args.command == "list":
        rows = client.rows(["Name", "Node"], ["ComputedNode", "Text"])
        for entity, data in sorted(rows, key=lambda row: (row[1]["Name"], row[0])):
            if args.filter in data["Name"]:
                size = data.get("ComputedNode", {}).get("size")
                print(entity, data["Name"], size or "", json.dumps(data["Text"])
                      if "Text" in data else "")
    elif args.command == "show":
        for entity in client.pick(args.target):
            print(json.dumps({"entity": entity, **client.show(entity)}, indent=1))
    else:
        targets = client.pick(args.target)
        for entity in targets:
            client.set(entity, args.field, args.value)
        print(f"{args.field} set on {len(targets)} node(s)")


if __name__ == "__main__":
    main()
