# Blood vs Rust: correction merging

An experiment, not part of the linter. It ports the core of `src/correction.rs`
(which fixes win when they conflict) and the plain-text part of
`Layout/TrailingWhitespace` to Blood v0.0.23 and to matching Rust.

Measured on 2026-12-26: Apple M4 Pro, macOS 26.2, Rust 1.98.0 (LLVM 22.1.8).
Both builds use opt-level 3, full link-time optimization and overflow checks.

## Same behaviour

- Blood and Rust agree on all 54,203 generated cases.
- The Rust port agrees with the linter's real code on 36,779 cases. Cases that use
  the "incompatible cops" list were left out, as production has that list built in.

## Bug found in `src/correction.rs`

If one cop deletes `1..3` and a later cop deletes `0..2` and `2..4`, the later
deletions should join into `0..4`. `merge_cop_edits` joins the first with the
earlier deletion but doesn't join the second with that result, so the final loop
drops it. For `abcdef` the linter returns `def`; the parser gem's `TreeRewriter`,
which RuboCop uses, returns `ef`. All three corrections are still reported as applied.

I suspected this while porting. The model checkers then found it without being
told where to look. `merge_edits_fixed` is a candidate fix, not applied to the linter.

## Speed (median, lower is better)

| Work | Rust | Blood |
|---|---|---|
| Text scan, 302 MB of Ruby | 255.5 ms | 263.8 ms |
| 50,000 tiny merges | 33.8 ms | 24.3 ms |
| 200 typical merges | 2.23 ms | 1.80 ms |
| 3 large merges | 9.02 ms | 9.23 ms (7.0-7.3 ms with `--lto thin`) |
| 4,000 typical merges, 1 thread | 46.0 ms | 35.5 ms |
| same, 4 threads | 16.2 ms | 10.4 ms |
| same, 14 threads | 11.7 ms | 7.8 ms |

Peak memory was about equal for merging (4.6 vs 4.8 MB) but 303 vs 572 MB for the
text scan, where Blood's file reading used about twice the file size.
A large part of Rust's time on tiny merges is the system allocator.

Build settings matter: without link-time optimization the large case took 15 ms in
Rust and 17 ms in Blood.

## Compile times (median seconds: clean / unchanged / one-line edit)

| Task | Rust | Blood |
|---|---|---|
| Check | 0.22 / 0.03 / 0.11 | 0.84 / 0.02 / 0.05 |
| Debug build | 0.47 / 0.04 / 0.28 | 1.68 / 0.04 / 0.32 |
| Optimized build | 2.85 / 0.04 / 2.81 | 4.87 / 0.06 / 2.40 |
| Tests | 5.01 / 0.91 / 1.53 | 2.66 / 0.60 / 0.62 |

The Rust test row includes compiling `proptest`. The edit doesn't affect the tests;
Blood skipped them and Cargo reran them. This program is about 400 lines per
language, so it says little about a 207,000-line codebase.

## Verification

- Checking every state (13,050 with 3 cops and 4 characters) found the bug and passed
  the candidate fix in both languages. Blood has a library for this; the Rust search
  is hand-written.
- This is exhaustive only within those bounds. It is not a proof for all inputs.
- Random tests missed the bug at default settings in both (8 runs in Blood, 256 in
  Rust). With more runs, Blood found it after 3,026 cases and Rust after 2,336.
- Four planted bugs were caught by every test in both languages.

## Safety probes

Of 13 bad programs, Blood refused 10: use after move, double free, escaping view,
changing a list while reading it (2), aliased `mut`, unsafe thread sharing, undeclared
file reads (2) and an unhandled failure. Two more, integer overflow and an
out-of-bounds read, stopped at run time. One compiled and gave a wrong answer:
`f(v, g(mut v))` (anomalyco/blood#917). Rust's borrow rules reject that pattern.

## WebAssembly (text scan)

| | Rust | Blood |
|---|---|---|
| Size, gzipped | 6,420 B | 1,451 B |
| 50 MB scan in Node 24 | 70.2 ms | 65.5 ms |

## Rerun

```sh
python3 gen.py small 50000 1 > DATA/small.txt      # typical 200 2, large 3 3
python3 gen.py typical 4000 7 > DATA/many.txt      # DATA/ruby.txt: any Ruby source
(cd rust && cargo build --release)
(cd blood && blood build merge.main --opt 3 --lto full -o merge)
python3 bench.py DATA rust=RUST_BINARY blood=BLOOD_BINARY
python3 compile_times.py WORK_DIR BLOOD_COMMAND
python3 mutants.py WORK_DIR BLOOD_COMMAND
```

The tests named "today" fail on purpose: they show the bug.
