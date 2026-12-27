"""Runs both engines one after the other and prints time and peak memory.

Usage: measure.py GO_BINARY RUST_BINARY DATA_DIR [REPEAT] [MODE:ARG,ARG ...]
Never run two of these at once: they would measure each other. macOS only (`/usr/bin/time -l`).
"""
import json, os, re, statistics, subprocess, sys

go, rust, data = sys.argv[1:4]
ENGINES = {
    "go": (go, {}),
    "go lean": (go, {"LEAN": "1"}),
    "rust": (rust, {}),
}
REPEAT = int(sys.argv[4]) if len(sys.argv) > 4 else 2
# load: WORKERS,SECONDS
CHOSEN = sys.argv[5:] or ["load:1,3", "load:8,4", "held:16", "registered:16"]
RUNS = [(run.split(":")[0], run.split(":")[1].split(",")) for run in CHOSEN]

for mode, args in RUNS:
    print(f"\n{mode} {' '.join(args)}")
    for name, (binary, env) in ENGINES.items():
        results = []
        for _ in range(REPEAT):
            done = subprocess.run(["/usr/bin/time", "-l", binary, mode, data, *args],
                                  env={**os.environ, **env}, capture_output=True, text=True, check=True)
            result = json.loads(done.stdout)
            result["peak_mb"] = int(re.search(r"(\d+)\s+peak memory footprint", done.stderr)[1]) / 1e6
            results.append(result)
        shown = {key: [round(result[key], 1) for result in results]
                 for key in results[0] if key not in ("mode", "held")}
        print(f"  {name:9}", "  ".join(f"{key} {'/'.join(map(str, values))}" for key, values in shown.items()))
