"""Throwaway diagnosis: fold `perf script` output into inclusive and leaf shares."""
import collections
import re
import sys

HEAD = re.compile(r"^\S.*?\s(\d+)\s+(\d+\.\d+):")
samples = []
for line in sys.stdin:
    head = HEAD.match(line)
    if head:
        samples.append((head[1], float(head[2]), []))
    elif line.strip() and samples:
        parts = line.split(None, 1)
        if len(parts) == 2:
            name = re.sub(r"::h[0-9a-f]{16}|\+0x[0-9a-f]+| \(.*\)$", "", parts[1].strip())
            samples[-1][2].append(name.replace("::{{closure}}", "::{}"))
if not samples:
    print("NODE_PROFILE samples=0")
    sys.exit(0)
end = max(sample[1] for sample in samples)
for label, since in (("all", 0.0), ("last8s", end - 8)):
    window = [sample for sample in samples if sample[1] >= since]
    span = max(s[1] for s in window) - min(s[1] for s in window)
    threads = collections.Counter(s[0] for s in window)
    print(f"NODE_PROFILE window={label} span={span:.1f} samples={len(window)} threads={threads.most_common(6)}")
    for title, pick in (
        ("inclusive", lambda stack: {f for f in stack if "oteryn" in f}),
        ("owner", lambda stack: {next((f for f in stack if "oteryn" in f), "?")}),
        ("leaf", lambda stack: set(stack[:1])),
    ):
        count = collections.Counter()
        for _, _, stack in window:
            count.update(pick(stack))
        for name, hits in count.most_common(70 if title == "inclusive" else 30):
            print(f"NODE_PROFILE {label} {title} {100 * hits / len(window):.1f}% {name[:230]}")
