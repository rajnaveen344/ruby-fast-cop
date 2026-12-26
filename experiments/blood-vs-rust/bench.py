"""bench.py DATA_DIR name=binary ...: interleaved timing; fails if any output differs."""
import json, os, statistics as st, subprocess, sys

data, bins = sys.argv[1], dict(a.split("=") for a in sys.argv[2:])
JOBS = [("scan", "ruby", 5, 1), ("bench", "small", 10, 1), ("bench", "typical", 20, 1), ("bench", "large", 5, 1)] + [
    ("parallel", "many", 20, n) for n in (1, 4, 10, 14)
]
results = []
for mode, name, runs, threads in JOBS:
    times, answers = {b: [] for b in bins}, set()
    for round_ in range(6):
        order = list(bins) if round_ % 2 == 0 else list(bins)[::-1]
        for b in order:
            env = dict(os.environ, THREADS=str(threads), BLOOD_THREADS=str(threads))
            out = subprocess.run([bins[b], mode, f"{data}/{name}.txt", str(runs)], env=env, capture_output=True, text=True, check=True).stdout
            rows = [line.split(" ", 1) for line in out.splitlines()]
            times[b] += [int(r[0]) / 1e6 for r in rows[1:]]  # first run warms up
            answers |= {r[1] for r in rows}
    assert len(answers) == 1, (name, answers)
    for b, t in times.items():
        t.sort()
        row = dict(job=mode, data=name, threads=threads, build=b, median_ms=round(st.median(t), 3), p95_ms=round(t[int(len(t) * 0.95)], 3), samples=len(t))
        results.append(row)
        print(f"{mode:9}{name:8}{threads:3}t {b:14} median {row['median_ms']:9.3f} ms  p95 {row['p95_ms']:9.3f}  n={len(t)}")
json.dump(results, open(f"{data}/results.json", "w"), indent=1)
