"""Writes deterministic merge cases: gen.py small|typical|large COUNT SEED > FILE"""
import random, sys

kind, count, seed = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
r = random.Random(seed)
out = sys.stdout.buffer
WORDS = ["foo", "bar(1)", "  ", "x = 1", "\n", "end\n", "é", "😀", "do |a|", ", ", "return", "'s'"]


def case():
    size, ngroups, ncops, span = {
        "small": (r.randint(0, 12), r.randint(0, 8), 4, 6),
        "typical": (1200, 40, 15, 12),
        "large": (40000, 3000, 60, 12),
    }[kind]
    src = "".join(r.choice(WORDS) for _ in range(size)).encode()
    pool = b"zzyx()  \n[]" * 3
    bounds = [i for i in range(len(src) + 1) if i == len(src) or src[i] & 0xC0 != 0x80]
    bad = kind == "small" and r.random() < 0.05
    seen, groups, past = {}, [], []
    for idx in range(ngroups):
        edits = []
        for _ in range(r.choice([1, 1, 1, 2, 3])):
            if past and r.random() < 0.1:
                edits.append(r.choice(past))
                continue
            a = r.randrange(len(bounds))
            b = min(len(bounds) - 1, a + r.choice([0, 1, 2, r.randint(0, span)]))
            s, e = bounds[a], bounds[b]
            if bad and r.random() < 0.3:
                s, e = r.randint(0, len(src) + 2), r.randint(0, len(src) + 2)
            rs = r.randint(0, 20)
            re = rs if r.random() < 0.35 else rs + r.randint(0, 5)
            edits.append((s, e, rs, re))
            past.append(edits[-1])
        cop = r.randrange(ncops)
        # Number cops by first real use, as production does for unknown cops.
        if any(e[0] != e[1] or e[2] != e[3] for e in edits):
            cop = seen.setdefault(cop, len(seen))
        groups.append((cop, idx, edits))
    bans = [(r.randrange(ncops), r.randrange(ncops)) for _ in range(r.randint(0, 2))] if r.random() < 0.4 else []
    out.write(b"%d\n%s\n%d\n%s\n" % (len(src), src, len(pool), pool))
    out.write(("%d " % len(bans) + " ".join("%d %d" % b for b in bans) + "\n%d\n" % len(groups)).encode())
    for cop, idx, edits in groups:
        flat = " ".join("%d %d %d %d" % e for e in edits)
        out.write(("%d %d %d %s\n" % (cop, idx, len(edits), flat)).encode())


out.write(b"%d\n" % count)
for _ in range(count):
    case()
