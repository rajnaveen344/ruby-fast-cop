"""compile_times.py WORK_DIR BLOOD_CMD [TASK...]: times clean, unchanged and one-line-edit runs on copies."""
import json, os, shutil, statistics as st, subprocess, sys, time
from pathlib import Path

here, work, blood = Path(__file__).parent, Path(sys.argv[1]), sys.argv[2]
shutil.rmtree(work, ignore_errors=True)
work.mkdir(parents=True)
ignore = shutil.ignore_patterns("target")
rs, bl = work / "rust", work / "blood"
shutil.copytree(here / "rust", rs, ignore=ignore)
shutil.copytree(here / "blood", bl, ignore=ignore)
SEED = "0xcbf29ce484222325"
counter = [0]


def edit(lang):
    """Changes the start value in `digest`."""
    counter[0] += 1
    path, orig = (rs / "src/lib.rs", here / "rust/src/lib.rs") if lang == "rust" else (bl / "scan.blood", here / "blood/scan.blood")
    text = orig.read_text()
    at = text.rindex(SEED)
    path.write_text(text[:at] + hex(int(SEED, 16) - counter[0]) + text[at + len(SEED):])


def run(lang, cmd, extra=None):
    env = dict(os.environ, CARGO_TARGET_DIR=str(work / "target"), **(extra or {}))
    t = time.perf_counter()
    p = subprocess.run(cmd, cwd=rs if lang == "rust" else bl, env=env, capture_output=True, text=True)
    took = time.perf_counter() - t
    assert p.returncode == 0, p.stdout + p.stderr
    return took


def clean(lang):
    if lang == "rust":
        shutil.rmtree(work / "target", ignore_errors=True)


KEEP = "fixed merging"
TASKS = {
    "check": (["cargo", "check", "--lib", "--bins"], [blood, "check"]),
    "dev build": (["cargo", "build"], [blood, "build", "merge.main", "--dev", "-o", str(work / "dev")]),
    "optimized build": (["cargo", "build", "--release"], [blood, "build", "merge.main", "--opt", "3", "--lto", "full", "-o", str(work / "opt")]),
    "tests": (["cargo", "test", "--test", "merging", "fixed"], [blood, "test", "-k", KEEP]),
}
results = {}
for task, cmds in TASKS.items():
    if len(sys.argv) > 3 and task not in sys.argv[3:]:
        continue
    for lang, cmd in zip(("rust", "blood"), cmds):
        if lang == "rust":
            first = []
            for _ in range(3):
                clean(lang)
                first.append(run(lang, cmd))
        else:
            first = []
            for i in range(3):
                edit(lang)
                first.append(run(lang, cmd + ["--db", str(work / f"db-{task[:3]}-{i}")], {"BLOOD_OBJ_CACHE": "0"}))
        run(lang, cmd)
        same = [run(lang, cmd) for _ in range(5)]
        edits = []
        for _ in range(7):
            edit(lang)
            edits.append(run(lang, cmd))
        row = [round(st.median(x), 3) for x in (first, same, edits)]
        results[f"{task}/{lang}"] = row
        print(f"{task:16}{lang:6} clean {row[0]:7.2f}s  unchanged {row[1]:6.2f}s  one-line edit {row[2]:6.2f}s", flush=True)
(work / "times.json").write_text(json.dumps(results, indent=1))
