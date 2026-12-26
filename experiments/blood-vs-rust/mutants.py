"""mutants.py WORK_DIR BLOOD_CMD: plants bugs in copies and records which tests notice."""
import os, re, shutil, subprocess, sys
from pathlib import Path

here, work, blood = Path(__file__).parent, Path(sys.argv[1]), sys.argv[2]
shutil.rmtree(work, ignore_errors=True)
MUTANTS = {
    "none": (("", ""), ("", "")),
    "deletion conflicts ignored": (("if da { return !contains(b, a) }", "if da { return false }"), ("return !contains(b, a);", "return false;")),
    "joined deletion too short": (("if t.end > fused.end { fused.end = t.end }", ""), ("fused.end = fused.end.max(t.end);", "")),
    "containment ignores the end": (("&& outer.end >= inner.end", ""), ("&& outer.end >= inner.end", "")),
    "overlap check off by one": (("if a.end <= b.start || b.end <= a.start { return false }", "if a.end <= b.start + 1 || b.end <= a.start { return false }"), ("if a.end <= b.start || b.end <= a.start {", "if a.end <= b.start + 1 || b.end <= a.start {")),
}
for name, (bm, rm) in MUTANTS.items():
    seen = []
    for lang, (old, new), file in (("blood", bm, "blood/merge.blood"), ("rust", rm, "rust/src/lib.rs")):
        dst = work / lang
        shutil.rmtree(dst, ignore_errors=True)
        shutil.copytree(here / lang, dst, ignore=shutil.ignore_patterns("target"))
        path = work / file
        text = path.read_text()
        assert not old or text.count(old) == 1, (name, lang, text.count(old))
        path.write_text(text.replace(old, new) if old else text)
        for kind in ("model", "random"):
            if lang == "blood":
                cmd = [blood, "test", "-k", f"{kind}: fixed"]
            else:
                cmd = ["cargo", "test", "--release", "--test", "merging", f"{kind}_fixed"]
            p = subprocess.run(cmd, cwd=dst, env=dict(os.environ, CARGO_TARGET_DIR=str(work / "target")), capture_output=True, text=True)
            out = p.stdout + p.stderr
            ran = re.search(r"executed=[1-9]|cached=[1-9]|running 1 test", out)
            assert ran, out[-1500:]
            seen.append(f"{lang} {kind}: {'missed' if p.returncode == 0 else 'FOUND'}")
    print(f"{name:30}", " | ".join(seen), flush=True)
