"""Compares the complete output of the two engines. Usage: compare.py GO.json RUST.json"""
import json, sys

go, rust = (json.load(open(path)) for path in sys.argv[1:3])
for side in (go, rust):
    side["facets"].pop("suppliers", None)  # filled outside the measured stages in Go
differences = []


def compare(a, b, path):
    if isinstance(a, dict) and isinstance(b, dict):
        for key in sorted(a.keys() | b.keys()):
            if key in a and key in b:
                compare(a[key], b[key], f"{path}.{key}")
            else:
                differences.append((f"{path}.{key}", a.get(key, "absent"), b.get(key, "absent")))
    elif isinstance(a, list) and isinstance(b, list) and len(a) == len(b):
        for i, (x, y) in enumerate(zip(a, b)):
            compare(x, y, f"{path}[{i}]")
    elif a != b:
        differences.append((path, a, b))


compare(go, rust, "")
rates = sum(len(room["rates"]) for hotel in go["properties"] for room in hotel["rooms"])
print(f"{len(go['properties'])} hotels, {rates} rates, {len(differences)} differences")
for difference in differences[:10]:
    print(*difference)
sys.exit(bool(differences))
