"""Audit automatic OTUI geometry and event bindings in an import_otui.py output directory.

Run after import_otui.py with the same output directory as the sole argument.
This does not evaluate Lua or measure custom Bevy widgets, styles or manual handlers.
"""
import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path


def summarize(rows):
    counts = Counter()
    events = Counter()
    props = Counter()
    for row in rows:
        counts.update(row["counts"])
        events.update(row["unbound_event_types"])
        props.update(row["unbound_properties"])
    return dict(counts=dict(counts), unbound_event_types=dict(events.most_common()),
                unbound_properties=dict(props.most_common()))


def audit(catalog, report):
    # Attribute a source property to its declaring file, including shared style
    # definitions. One template size may originate from separate width and height.
    origins = defaultdict(set)
    for link in report["bindings"]:
        for file, line in link.get("origins", [(link["file"], link["source_line"])]):
            origins[file].add(line)
    bound = {(file, line) for file, line, *_ in report["native_clicks"]}
    files = {}
    groups = defaultdict(list)
    for file, module in sorted(catalog.items()):
        geometry = origins[file]
        events = Counter()
        properties = Counter()
        unbound = []
        untouched = []
        used_geometry = set()
        touched = 0
        native = 0
        for node in module["nodes"]:
            seen = False
            declarations = []
            if node["kind"].startswith("@"):
                declarations.append((node["line"], node["kind"]))
            for prop, line in node["lines"].items():
                if prop.startswith("@"):
                    declarations.append((line, prop))
                elif line in geometry:
                    used_geometry.add(line)
                    seen = True
                elif prop != "id":
                    properties[prop] += 1
            for line, event in declarations:
                if (file, line) in bound:
                    native += 1
                    seen = True
                else:
                    events[event] += 1
                    unbound.append(dict(line=line, event=event, path=node["path"]))
            if seen:
                touched += 1
            else:
                untouched.append(node["line"])
        counts = dict(files=1, nodes=len(module["nodes"]), nodes_with_bindings=touched,
                      nodes_without_bindings=len(untouched), geometry_fields=len(used_geometry),
                      files_with_geometry=int(bool(used_geometry)),
                      files_with_bindings=int(bool(touched)), native_events=native,
                      events=native + len(unbound), unbound_events=len(unbound),
                      warnings=len(module["warnings"]))
        files[file] = dict(counts=counts, unbound_event_types=dict(events.most_common()),
                           unbound_properties=dict(properties.most_common()),
                           unbound_events=sorted(unbound, key=lambda item: item["line"]),
                           unbound_node_lines=untouched,
                           warnings=[dict(line=line, reason=reason)
                                     for line, reason, _ in module["warnings"]])
        name = "data/styles" if file.startswith("data/styles/") else file.partition("/")[0]
        groups[name].append(files[file])
    total = summarize(files.values())
    for name, key in [("native_events", "clicks"), ("unbound_events", "events_to_review"),
                      ("nodes", "nodes"), ("files", "files"), ("warnings", "unresolved")]:
        if total["counts"][name] != report["summary"][key]:
            raise ValueError(f"{name} disagrees with report.json. Re-run the importer.")
    return dict(scope="Direct geometry origins and native click routes only. "
                      "Unbound declarations can have separate manual implementations. "
                      "Node counts include states and definitions. Shared sources count once.",
                total=total,
                modules={key: summarize(rows) for key, rows in groups.items()},
                files=files)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    directory = parser.parse_args().directory
    catalog, report = (json.loads((directory / f"{name}.json").read_text(encoding="utf8"))
                       for name in ("catalog", "report"))
    coverage = audit(catalog, report)
    (directory / "coverage.json").write_text(json.dumps(coverage, indent=2, ensure_ascii=False)
                                               + "\n", encoding="utf8")
    print("module                          files   nodes  linked  fields   events  native   unbound  warnings")
    modules = sorted(coverage["modules"].items(),
                     key=lambda item: (-item[1]["counts"]["unbound_events"], item[0]))
    for name, row in [("TOTAL", coverage["total"]), *modules]:
        c = row["counts"]
        print(f"{name:<31} {c['files']:5} {c['nodes']:7} {c['nodes_with_bindings']:7} "
              f"{c['geometry_fields']:7} {c['events']:8} {c['native_events']:7} "
              f"{c['unbound_events']:9} {c['warnings']:9}")


if __name__ == "__main__":
    main()
