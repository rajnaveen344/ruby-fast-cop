# Production Goal: ruby-fast-cop as a RuboCop Replacement

This file is the execution contract for taking `ruby-fast-cop` from a strong compatibility prototype to a production-ready RuboCop replacement.

Do not declare this goal complete because all core cops exist or imported fixtures pass. Completion requires real-project correctness, safe autocorrection, CLI/config compatibility, measured performance, operational reliability, distribution, and ecosystem integration.

## Outcome

Ship a binary that Ruby teams can substitute for `rubocop` with no source/config changes and receive:

- the same core offenses, locations, severities, messages, enablement, and exit status;
- byte-identical safe and unsafe corrections where RuboCop corrects;
- materially lower latency and resource use;
- stable editor and CI integration;
- predictable behavior for plugins and custom cops;
- signed, reproducible binaries on supported platforms.

Product naming can remain `ruby-fast-cop`, but true drop-in validation must also test invocation through a `rubocop`-compatible shim or alias.

## Rating gates

### 9/10: production-ready core replacement

All gates below must pass:

- Core RuboCop compatibility is exact on the pinned fixture suite and all required corpora.
- No panic, crash, silent skip, corrupt correction, or wrong success exit on malformed/unsupported input.
- Essential RuboCop CLI, formatter, config, stdin, cache, and parallel contracts work.
- Safe and unsafe autocorrection are distinct and parity-tested.
- Benchmarks prove the performance targets in this file on CI-controlled hardware.
- Editor/CI workflows, release artifacts, docs, and upgrade process work end to end.
- Officially supported scope is explicit: core RuboCop is drop-in; unsupported executable Ruby extensions either use a reliable fallback or cause a clear nonzero compatibility error.

At 9/10, marketing may say: “drop-in replacement for core RuboCop.” It must not claim universal RuboCop replacement.

### 10/10: unqualified RuboCop replacement

In addition to every 9/10 gate:

- Plugin/custom-cop workloads work through native ports, a stable plugin SDK, or a transparent RuboCop fallback bridge.
- Official RuboCop plugins used by target corpora are compatibility-tested.
- Full common CLI/formatter surface, LSP, server/daemon, and MCP entrypoints are compatible.
- A rolling RuboCop upgrade pipeline keeps supported versions current.
- Ten or more diverse production corpora are exact for supported cops and correction output.
- Public releases have multi-platform adoption evidence and no open P0/P1 correctness defects.

Do not claim 10/10 while arbitrary Ruby cops/formatters are silently ignored.

## Current verified baseline

Original goal baseline, updated as gates close:

- [x] 606/606 RuboCop v1.85.0 core cops registered.
- [x] 28,270 fixture/regression cases; 28,267 pass and 3 upstream-pending cases are skipped.
- [x] 11,262 non-pending correction cases pass.
- [x] Sidekiq, Forem, and all 12 pinned Rails framework `lib` trees have recorded exact supported-cop parity.
- [x] GitLab exact parity: pinned `c626ef7` `app,lib,config` scope is 0 false negatives / 0 false positives against RuboCop 1.81.7.
- [x] Sinatra library corpus: pinned `0c88089` `lib` scope has 49 exact supported-core matches and 0 false negatives / 0 false positives.
- [x] Mastodon production Rails app: pinned `9edbe47` `app,lib,config` has 0 implemented false negatives / 0 false positives; one plugin-derived directive diagnostic is explicitly separated.
- [x] `.rubocop.yml`, ERB, local/remote `inherit_from`, `inherit_gem`, scalar/array Include/Exclude, and important default provenance behavior exist.
- [x] `--only`, `--except`, emacs output, JSON output, iterative correction, and a Rust library API exist.
- [ ] No published reproducible benchmark proves the 50–100x aspiration.
- [x] Repository CI now runs core checks and pinned corpus parity; release automation remains absent.
- [ ] Cargo release metadata is not publishable (`repository` is still an example URL).
- [ ] Build emits hundreds of warnings.
- [ ] Runtime is serial; architecture documentation incorrectly claims Rayon parallelism.
- [ ] Lint-result cache is absent even though `AllCops/UseCache` is parsed.
- [x] `-a` and `-A` use distinct safe/all correction paths.
- [x] Forem `app,lib` correction parity: all 1,247 Ruby files are byte-exact in both safe and all modes after symmetric plugin exclusions.
- [x] GitLab `app,lib,config` correction parity: all 11,393 Ruby files are byte-exact in both safe and all modes.
- [x] Mastodon `app,lib,config` correction parity: all 1,387 Ruby files are byte-exact in both safe and all modes after symmetric exclusion of the unsupported Rails cop.
- [x] Bad CLI/config/path/UTF-8 input forces exit 2; Ruby parser diagnostics are fatal `Lint/Syntax` offenses with exit 1, and correction never runs on the recovery AST.
- [x] Project-owned unsafe Rust is eliminated and forbidden package-wide; `UNSAFE.md` records the audit.
- [x] JSON matches RuboCop’s public machine schema for the covered contract.
- [ ] Executable custom cops, plugin cops, and custom formatters are not executed.

## Non-negotiable acceptance principles

1. Exact offense-set parity beats count parity. Compare path, line, column, cop, severity, message, correctable/safe metadata, and correction.
2. Never hide a core mismatch by classifying the cop as unsupported or marking a fixture pending.
3. Never sacrifice correctness for benchmark numbers. Benchmark the exact same files/config/cops.
4. No silent fallback. Every fallback is visible in debug/metadata output and tested.
5. No unqualified “drop-in” claim until the corresponding rating gate passes.
6. Every fixed real-corpus bug gets a minimal regression fixture.
7. Production code must not rely on unchecked AST pointer copying or `unsafe` without a documented invariant and focused safety test.
8. Generated parity/benchmark results record tool versions, git SHAs, configs, corpus SHAs, commands, OS, CPU, and timestamps.

## P0 — correctness and safety

### P0.1 Core fixture and corpus parity

- [x] Keep all 606 fixture files green on every change.
- [x] Preserve exactly 3 skips, each demonstrably pending upstream; no local-defect skips.
- [x] Make Sidekiq exact on full pinned scope.
- [x] Make Forem exact for all implemented core cops; keep unsupported/plugin offenses separately reported.
- [x] Expand Rails beyond the original four-library scope: all 12 framework `lib` trees are exact.
- [x] Make GitLab exact: 0 supported-cop FP, 0 FN, exact locations/messages.
- [x] Add Discourse exact supported-cop parity.
- [x] Add at least five more diverse corpora: CLI gem, Rails app, library, monorepo, metaprogramming-heavy project. Jekyll, Mastodon, Sinatra, GitLab, Thor, and Liquid provide independent coverage across those shapes.
- [x] Compare files with syntax errors, invalid encodings, CRLF, no final newline, BOM, tabs, heredocs, embedded docs, and very large generated files.
- [x] Add corpus parity to CI: pinned Sidekiq exact smoke per PR/push; all nine non-heavy pinned exact targets nightly, with GitLab available by manual heavy opt-in.
- [x] Fail parity scripts when either tool fails, produces malformed records, or analyzes zero unexpected files.

Acceptance:

```text
required core corpora: false_negatives=0, false_positives=0
fixture suite: 28,267 pass, 3 upstream-pending skip
correction suite: 11,262/11,262
panic/crash count: 0
```

### P0.2 Autocorrection semantics

- [x] Model per-cop correction safety metadata.
- [x] Make `-a` apply only RuboCop-safe corrections.
- [x] Make `-A` apply safe and unsafe corrections.
- [x] Match RuboCop behavior for corrected offenses and exit status.
- [x] Match conflict ordering, overlapping edits, incompatible cops, multi-pass convergence, and cycle handling.
- [x] Verify repeated correction is idempotent.
- [ ] Preserve permissions, line endings, encoding, final newline, symlinks, and atomic replacement behavior. Permissions, CRLF, UTF-8 BOM, final-newline state, symlinks, atomic replacement, and byte-preserving stdin/files for supported legacy codecs are covered; uncommon Ruby-only legacy codecs remain open.
- [x] Never partially write a file after parse/check/correction failure.
- [x] Add crash recovery tests and property/fuzz tests around edit application. Existing no-write/error/cycle/pass-cap recovery tests plus 1,024 generated property cases and a 10,000-run ASan libFuzzer smoke cover the correction engine.
- [ ] Differential-test `-a` and `-A` over all correction fixtures and corpora. Pinned Sidekiq (69 files), Sinatra (7), Jekyll (89), Discourse (1,918), expanded Rails (1,433), Forem (1,247), GitLab (11,393), Mastodon (1,387), Thor (36), and Liquid (64) are byte/mode exact in both modes; all-fixture multi-cop differential remains open.
- [x] Implement and test `--disable-uncorrectable`: exact `[Todo]` reporting, line/range directive placement, literal/heredoc wrapping, `AutoCorrect` gating, and invalid-option exits now match RuboCop 1.85 across the covered differential matrix.
- [x] Implement `--fix-layout` / `-x`: it preserves normal cop enablement while selecting Layout cops and applies all corrections, matching RuboCop (unlike explicit `--only`, which can select disabled cops).

Acceptance:

```text
RuboCop corrected bytes == ruby-fast-cop corrected bytes
second correction pass changes 0 bytes
failed correction leaves original file unchanged
```

### P0.3 Errors, diagnostics, and exit codes

- [x] Centralize result/error handling; never merely print an error and continue to success.
- [x] Exit 0 only when no offense at/above fail level remains.
- [x] Exit 1 for qualifying offenses.
- [x] Exit 2 for bad CLI, invalid config, unreadable input, or failed correction; internal panic containment remains tracked separately below.
- [x] Distinguish Ruby syntax offenses from tool failures exactly like RuboCop.
- [x] Catch and report panics at file boundaries in release builds while preserving a debug backtrace mode.
- [x] Add `--raise-cop-error` equivalent for development/CI.
- [ ] Make all diagnostics deterministic across serial/parallel runs.
- [x] Validate UTF-8 byte offsets vs character/display columns, including emoji and combining characters.
- [ ] Define stdout/stderr contracts for every formatter and for `--stderr`.

### P0.4 Unsafe Rust audit

- [x] Inventory every `unsafe`, raw pointer read, transmute, and lifetime extension.
- [x] Remove avoidable unsafe AST duplication by restructuring ownership/visitors.
- [x] Document proof obligations for unavoidable unsafe code; none remain in project code.
- [ ] Add Miri-compatible focused tests where dependency support permits.
- [ ] Run sanitizers/fuzzers for parser-to-cop traversal and correction paths.
- [x] Forbid new unsafe code package-wide at compile time; every future CI build inherits this gate.

## P0 — configuration compatibility

### P0.5 Config loading and precedence

- [x] Differential-test bundled defaults, user config, department config, and per-cop config across every registered option.
- [x] Match config discovery from cwd, ancestors, explicit `-c`, stdin virtual path, and nested project roots.
- [x] Match `.rubocop` CLI option files and `RUBOCOP_OPTS` precedence.
- [x] Match `inherit_mode` merge/override behavior for all supported arrays/maps.
- [x] Match `inherit_from`, glob inheritance, `inherit_gem`, remote inheritance/cache/failure behavior, and path rebasing.
- [x] Match YAML tags, anchors, aliases, regex values, ERB cwd/environment behavior, and malformed YAML errors.
- [x] Match `TargetRubyVersion` detection from env/config, one-gemspec AST requirements, `.ruby-version`, `mise.toml`, `.tool-versions`, `Gemfile.lock`/`gems.locked`, and defaults, using active RuboCop's supported-version list.
- [x] Test all 15 supported target Ruby versions in `TARGET_RUBY.md`, including mainstream syntax introductions from 2.1 through 3.2 and Ruby 4.0 parser-context changes.
- [x] Match `NewCops`, `DisabledByDefault`, `EnabledByDefault`, pending/disabled defaults, renamed/obsolete cops, and department selection.
- [x] Match `Include`/`Exclude`, `--force-exclusion`, `--ignore-parent-exclusion`, and `--only-recognized-file-types`.
- [x] Match inline disable/todo/enable directives, department/all selectors, reasons, malformed directives, and redundant/missing directive cops.
- [x] Implement `--ignore-disable-comments`.
- [x] Implement `--ignore-unrecognized-cops` with clear strict default.
- [x] Make `--show-cops` output effective config and `--show-docs-url` work.
- [x] Generate/config-test core defaults from pinned RuboCop sources; eliminate hand-maintained drift.

## P1 — essential CLI drop-in surface

Use RuboCop v1.85 CLI behavior as initial contract, then maintain a documented compatibility matrix for newer versions.

### P1.1 Invocation and selection

- [x] Replace ad hoc argument parsing with a tested CLI parser and snapshot the help contract.
- [ ] Support aliases and option precedence used by RuboCop.
- [x] Implement `-l/--lint`, `--safe`, pending-cop enable/disable flags, and department/wildcard selection.
- [ ] Implement `-L/--list-target-files`.
- [ ] Implement `--init`.
- [x] Implement `--fail-level` and display-only fail-level filtering.
- [ ] Implement `-F/--fail-fast` with deterministic ordering.
- [ ] Implement `--display-time`, `-d/--debug`, `-V/--verbose-version`, color controls, cop-name controls, extra details, style-guide/docs URLs.
- [ ] Accept repeated formatter/output pairs and correct `-o/--out` association.
- [x] Accept default options from `.rubocop` and `RUBOCOP_OPTS`.
- [ ] Add a `rubocop` shim/package entrypoint and run compatibility tests through that name.

### P1.2 Stdin and editor mode

- [x] Implement `-s/--stdin PATH`; source comes from stdin while PATH controls config, Include/Exclude, and filename cops.
- [x] Implement `--stderr` behavior for autocorrected source pipelines.
- [ ] Implement `--editor-mode` behavior and latency budgets.
- [ ] Test unsaved/invalid source, partial syntax, cancellation, and rapid repeated runs.

### P1.3 Output formatters

Exact machine-readable formats are compatibility APIs.

- [x] Make JSON schema byte/field compatible: metadata, files including clean files, offense fields, corrected/correctable flags, location fields, and summary.
- [x] Make emacs output compatible, including 1-based columns and correctable markers.
- [ ] Add progress/default, clang, simple, quiet, files, offenses, and worst formatters.
- [ ] Add GitHub Actions annotations.
- [ ] Add JUnit XML.
- [ ] Add TAP.
- [ ] Add HTML and Markdown reports if targeting full CLI parity.
- [ ] Support multiple simultaneous formatters and `--out` targets.
- [ ] Add formatter golden tests against RuboCop.
- [ ] Define a native custom formatter API or route custom Ruby formatters through fallback.

### P1.4 Auto-generated configuration

- [ ] Implement `--auto-gen-config` and `.rubocop_todo.yml` generation.
- [ ] Implement exclude limits, no-exclude-limit, only-exclude, timestamp, offense counts, and regeneration.
- [ ] Match Max/Exclude/Enabled decisions and deterministic YAML formatting.
- [ ] Differential-test generated TODO files on all corpora.

## P1 — performance

### P1.5 Parallel execution

- [ ] Add file-level parallelism with bounded worker count.
- [ ] Honor `--parallel`, `--no-parallel`, and `PARALLEL_PROCESSOR_COUNT` compatibility.
- [ ] Keep output order deterministic independent of completion order.
- [ ] Prevent oversubscription and bound memory on huge repositories.
- [ ] Benchmark 1/2/4/8-core scaling; achieve at least 70% parallel efficiency through 8 cores on large corpora.
- [ ] Update `ARCHITECTURE.md` only after implementation; until then remove false Rayon claims.

### P1.6 Persistent lint cache

- [ ] Implement content/config/version-aware result caching.
- [ ] Honor `AllCops/UseCache`, `-C/--cache`, and explicit cache disable.
- [ ] Include binary version, cop/config digest, target Ruby, file content, plugin set, and relevant environment in keys.
- [ ] Use atomic, corruption-tolerant writes and bounded eviction.
- [ ] Ensure cache never changes offense/correction output.
- [ ] Add cache hit/miss/debug metrics and invalidation tests.
- [ ] Benchmark cold, warm, one-file-changed, config-changed, and binary-upgraded runs.

### P1.7 Benchmark contract

Create a committed benchmark harness; do not publish anecdotal timings.

- [ ] Pin corpora, SHAs, RuboCop versions, configs, Ruby versions, commands, and hardware metadata.
- [ ] Measure parse-only, lint-only, lint+safe-correct, lint+all-correct.
- [ ] Measure cold process, warm process, warm cache, single file, 100 files, full repo.
- [ ] Record wall time, CPU time, peak RSS, files/sec, lines/sec, and binary size.
- [ ] Validate exact output before accepting each timing sample.
- [ ] Use enough warmups/runs; publish median, p95, variance, and raw results.
- [ ] Add regression budgets to CI on stable benchmark hardware.

9/10 minimum targets against the pinned RuboCop baseline:

```text
whole-repo cold lint:       >=20x faster median
whole-repo warm/cache lint: >=50x faster median
single-file cold CLI:       >=10x faster median
editor/server request:      <=50 ms p95 for typical changed file
peak RSS:                   <=50% of RuboCop on full corpus
performance regression:     fail CI at >10% on stable benchmark jobs
correctness before timing:  exact supported-cop output required
```

Stretch/10/10 target: sustain 50–100x whole-repo wins without losing parity.

### P1.8 Hot-path engineering

- [ ] Profile before optimizing; retain flamegraphs for representative corpora.
- [ ] Avoid repeated source scans and per-offense allocation where measurable.
- [ ] Share token/comment/string-range indexes across cops.
- [ ] Reuse parsed config/cop instances safely across files.
- [ ] Investigate incremental parsing only after whole-file correctness is locked.
- [ ] Add large-file/large-repo memory stress tests.

## P1 — plugins and extension strategy

Choose and document one production strategy; silent ignore is forbidden.

### Required 9/10 behavior

- [ ] Detect configured plugin/custom cops and custom formatters before linting.
- [ ] In strict mode, fail with exit 2 and actionable names/install guidance when execution is impossible.
- [ ] Provide explicit core-only mode that reports skipped extension scope in machine-readable metadata.
- [ ] Load extension default configs accurately even when their cops are unsupported.
- [ ] Keep unsupported/plugin offenses separate in parity reports.

### Required 10/10 behavior

Implement at least one:

- [ ] Transparent hybrid bridge: run native core cops, invoke bundled RuboCop only for unsupported Ruby cops/formatters, merge deterministic output and corrections; or
- [ ] Stable native plugin ABI/SDK plus ports of official plugins and a documented migration tool.

Then:

- [ ] Support `plugins`, `--plugin`, `require`, and `--require` semantics.
- [ ] Cover official plugins: Rails, Performance, RSpec, Minitest, Rake, Capybara, FactoryBot, RSpecRails, Packaging, ThreadSafety, Sequel, I18n.
- [ ] Test plugin defaults, departments, directives, autocorrect conflicts, formatters, and version compatibility.
- [ ] Ensure hybrid fallback does not double-report core offenses or overwrite native corrections.
- [ ] Report native vs fallback time separately.

## P1 — robustness and quality

- [ ] Reduce compiler warnings to zero and enable `-D warnings` in CI.
- [ ] Run `cargo fmt --check`, Clippy with agreed denies, all tests, docs tests, and release build in CI. Format, generated-default drift, all-target tests, docs tests, and release binary build are gated; Clippy/denies remain open with warning cleanup.
- [ ] Add unit, integration, CLI golden, config differential, corpus differential, property, fuzz, and stress tests.
- [ ] Fuzz config parsing, directive parsing, source scanners, formatter escaping, and correction application.
- [ ] Test files concurrently modified/deleted during lint.
- [ ] Test permissions, symlinks, network-unavailable remote config, full disk, read-only FS, and interrupted correction.
- [ ] Make output/repro deterministic across OS, locale, timezone, paths, and thread count.
- [ ] Add structured debug logs without leaking source/secrets.
- [ ] Add a security policy and dependency/license audit.
- [ ] Automate dependency updates with compatibility CI.
- [ ] Remove stale architecture/docs claims as implementation evolves.

## P2 — editor, daemon, and protocol integration

### P2.1 LSP

- [ ] Implement `--lsp` or ship a first-party LSP adapter.
- [ ] Support diagnostics, formatting, code actions, safe/all correction commands, workspace config changes, cancellation, and document versions.
- [ ] Test VS Code, Neovim, Zed/Helix, Emacs, and Ruby LSP integration paths.
- [ ] Meet the <=50 ms p95 changed-file target after warmup.
- [ ] Never publish stale diagnostics after cancellation/new document version.

### P2.2 Server/daemon

- [ ] Decide whether native cold startup is sufficient; retain measurements.
- [ ] If useful, implement RuboCop-compatible `--server`, start/stop/restart/status, foreground mode, host/port, config/version invalidation, and project isolation.
- [ ] Test stale server cleanup, concurrent clients, crashes, upgrades, and config changes.

### P2.3 MCP

- [ ] For 10/10 compatibility, implement RuboCop-compatible MCP entrypoint/tools or document a supported adapter.
- [ ] Add protocol conformance and permission/sandbox tests.

## P2 — public library/API

- [ ] Define stable public types for config, diagnostics, corrections, run options, cancellation, and results.
- [ ] Separate public API from cop internals with `pub(crate)` boundaries.
- [ ] Guarantee semver and document thread-safety/ownership.
- [ ] Add API examples and rustdoc.
- [ ] Expose safe/all correction distinction and virtual-file checking.
- [ ] Provide deterministic batch API without CLI parsing.
- [ ] Add C ABI/WASM only if backed by a concrete integration need.

## P2 — packaging and release

- [ ] Replace placeholder repository/homepage metadata and complete Cargo package fields.
- [ ] Publish crate and binary with locked MSRV policy.
- [ ] Build/test release artifacts for macOS arm64/x86_64, Linux x86_64/arm64 (glibc and musl where practical), and Windows x86_64.
- [ ] Publish checksums, signatures/attestations, SBOM, provenance, and changelog.
- [ ] Make builds reproducible or document remaining variance.
- [ ] Add Homebrew formula/tap.
- [ ] Add npm wrapper/prebuilt binary packages if needed for editor distribution.
- [ ] Add GitHub Release automation and rollback/yank procedure.
- [ ] Add pre-commit hook metadata and CI examples.
- [ ] Test install/upgrade/uninstall on clean machines.
- [ ] Keep binary startup independent of Ruby for core-only workloads.

## P2 — documentation and adoption

- [ ] Rewrite README around verified current capability and measured benchmarks.
- [ ] Publish compatibility matrix: RuboCop versions, Ruby target versions, platforms, core cops, plugins, CLI flags, formatters.
- [ ] Publish migration guide using alias/shim, CI, editors, cache, and fallback behavior.
- [ ] Publish known differences; every difference has owner/status.
- [ ] Publish per-cop docs/config/default/safety data generated from source of truth.
- [ ] Add troubleshooting for config, Bundler, remote inheritance, plugins, encodings, and cache.
- [ ] Add benchmark methodology/raw artifacts.
- [ ] Add contributor guide for importing a new RuboCop release and resolving corpus drift.
- [ ] Add security disclosure, support policy, and deprecation policy.

## P2 — RuboCop upgrade pipeline

- [ ] Define supported RuboCop compatibility versions; start with 1.85 and current latest.
- [ ] Automate fetching default config, cop metadata, docs URLs, safety flags, and RSpec fixtures.
- [ ] Diff new/removed/renamed cops and config keys.
- [ ] Run full fixture/corpus differential matrix before version support is claimed.
- [ ] Version-gate intentional upstream behavior changes without breaking older configured corpora.
- [ ] Publish compatibility data per release.
- [ ] Set update SLA: assess new RuboCop release within 7 days; compatible release within 30 days.

## CI required before 9/10

Every PR:

- [x] format check;
- [ ] Clippy / zero warnings;
- [x] debug and release build;
- [x] unit + all-target tests;
- [x] 606-cop fixture suite;
- [x] CLI/config/formatter golden tests;
- [x] correction idempotence and safety split;
- [x] Sidekiq exact parity smoke;
- [ ] license/dependency/security checks.

Nightly:

- [x] full nine-target non-heavy corpus exact-parity matrix; GitLab is manual heavy opt-in;
- [ ] fuzz smoke suite; correction edit application now runs 10,000 ASan libFuzzer cases nightly, while parser/config/directive/scanner/formatter targets remain open;
- [ ] sanitizer/Miri-compatible suite;
- [ ] performance regression suite;
- [ ] cross-platform artifact smoke tests.

Release candidate:

- [ ] every required corpus exact;
- [ ] cold/warm benchmark targets met;
- [ ] installation matrix passed;
- [ ] signed artifacts verified;
- [ ] changelog/migration/known-differences reviewed;
- [ ] no open P0 defects and no unaccepted P1 correctness defects.

## Definition of done: 9/10

- [ ] All P0 items complete.
- [ ] Essential P1 CLI/config/formatter/cache/parallel items complete.
- [ ] Required core corpora exact and nightly-gated.
- [ ] Safe/all correction semantics exact and idempotent.
- [ ] Performance minimums met with published reproducible data.
- [ ] LSP/editor or documented low-latency stdin integration proven end to end.
- [ ] Multi-platform signed releases install cleanly.
- [ ] Plugin/custom-cop limitation fails clearly or uses explicit fallback; never silent.
- [ ] Zero compiler warnings, no unexplained unsafe, no known crash/corruption bug.
- [ ] Documentation truthfully says “core RuboCop replacement,” with known differences.

## Definition of done: 10/10

- [ ] Every 9/10 item complete.
- [ ] Plugin/custom-cop/custom-formatter strategy works end to end.
- [ ] Common RuboCop CLI, machine formatter, LSP, server, and MCP contracts compatible.
- [ ] Ten-plus corpora exact for supported/native+fallback combined output.
- [ ] Current RuboCop release supported through automated upgrade pipeline.
- [ ] 50–100x stretch performance demonstrated where workload permits, with no correctness exclusions.
- [ ] Stable public API, release channels, support/security policies, and real external adoption.
- [ ] No qualification needed when calling the binary a drop-in RuboCop replacement.

## Execution order

Work in this order; do not skip ahead for visible features while P0 remains:

1. Fix `-a` vs `-A`, exit/error semantics, JSON contract, and unsafe/correction safety.
2. Expand the pinned exact-parity matrix beyond Sidekiq, Rails, Forem, GitLab, and Discourse.
3. Lock config/CLI differential tests and stdin behavior.
4. Add deterministic parallel runner and content/config-aware cache.
5. Build/publish reproducible benchmark harness; meet 9/10 budgets.
6. Add essential formatters, TODO generation, CI, warnings cleanup, and robustness tests.
7. Ship LSP/editor integration and multi-platform signed releases.
8. Implement plugin/custom-cop fallback or SDK for 10/10.
9. Add server/MCP/full CLI parity and rolling RuboCop upgrade automation.

## Progress reporting format

For each completed tranche, update this file and report:

```text
Scope:
Behavior changed:
RuboCop reference/version:
Tests added:
Fixture result:
Corpus FP/FN:
Correction parity:
Benchmark delta:
Known residual:
Commit:
```

Numbers must come from commands/artifacts, never memory. Preserve detailed algorithmic insights in `AGENTS.md`; keep this file focused on outcomes and gates.

## Progress log

### Autocorrect safety, CLI exits, and machine output

```text
Scope: Execution-order item 1 foundation: safe/all correction selection, correction reporting, file replacement, abnormal exits, JSON/emacs machine contracts.
Behavior changed: -a withholds 53 RuboCop-unsafe correction families while retaining correctable offenses; -A applies them; accepted correction groups retain corrected status; residual offenses determine exit 1; CLI/config/I/O failures determine exit 2; corrections use permission-preserving atomic replacement without replacing symlinks; JSON now emits RuboCop 1.85 metadata/files/offense/location/summary shape including clean files; emacs columns are 1-based with corrected/correctable markers.
RuboCop reference/version: RuboCop 1.85.0 default.yml, JSONFormatter, EmacsStyleFormatter, and live CLI differential samples.
Tests added: 7 CLI integration cases plus correction-group index and effective SafeAutoCorrect unit coverage.
Fixture result: cargo test --all-targets -- --nocapture => 28,237/28,237 non-pending fixture cases passed; 3 upstream-pending skipped.
Correction parity: 11,255 corrections validated; representative safe, unsafe, corrected, disabled-directive, CRLF, symlink, permission, and failure-no-write cases passed.
Corpus FP/FN: fresh pinned Sidekiq a6782d6 with RuboCop 1.85.0 => 2,629 matched, 3 FN, 27 FP; residual is 25 Lint/Syntax FP plus Style/MutableConstant 3 FN/2 FP and is execution-order item 2.
Benchmark delta: Not measured; no performance claim for this correctness tranche.
Known residual: full all-fixture/corpus -a/-A byte differential, non-UTF-8 Ruby source support, fail-level/panic contracts, broader formatter suite, and Sidekiq exact-set drift remain open.
Commit: Recorded by the enclosing autocorrect-safety commit.
```

### Pinned Sidekiq exact-set restoration

```text
Scope: Execution-order item 2, pinned Sidekiq a6782d60200d45eb4b98a99016f6fa2c399b293c, lib, RuboCop 1.85.0.
Behavior changed: when no .rubocop.yml exists, CLI now loads config from cwd instead of constructing a bare default, preserving upward TargetRubyVersion discovery from .tool-versions, .ruby-version, Gemfile.lock, and gemspec.
RuboCop reference/version: RuboCop 1.85.0 analyzing Sidekiq as Ruby 3.2 from sidekiq.gemspec.
Tests added: configless CLI/gemspec target-version regression using Ruby 3.1 hash-value omission syntax.
Fixture result: cargo test --all-targets passed, including 28,237 non-pending imported cases and 3 upstream-pending skips.
Corpus FP/FN: 2,632 matched, 0 FN, 0 FP, 0 unsupported/custom; raw counts 2,632 vs 2,632.
Correction parity: No correction behavior changed in this tranche.
Benchmark delta: Not measured.
Known residual: remaining required corpora and wider target-version provenance differential matrix remain open.
Commit: Recorded by the enclosing Sidekiq exact-parity commit.
```

### Pinned Rails and Forem exact-set restoration

```text
Scope: Execution-order item 2, Rails 985e510 selected core-library scope and Forem 5ee6b7 app,lib, both against RuboCop 1.85.0.
Behavior changed: bundled-default raw settings retain values without pretending the project configured them; Rails ActiveSupport AllowedMethods extension applies correctly; inherit_mode merges arbitrary array settings such as AllowedPatterns; Ruby regexp YAML delimiters normalize for WordArray; DuplicateMethods tracks Prism Begin/Rescue/Ensure ownership structurally; LineLength evaluates code before inline directives without a GitLab-only shortcut.
RuboCop reference/version: RuboCop 1.85.0 default config and source for Layout/LineLength, Lint/DuplicateMethods, Lint/RedundantSafeNavigation, and Style/WordArray; parity bundles now resolve pinned registry gems instead of a machine-local /tmp checkout.
Tests added: config setting-provenance and generic custom-array inheritance unit tests; effective merged LineLength fixture updated to include its inherited directive pattern.
Fixture result: cargo test --all-targets => 60 library tests, 12 AST CLI tests, 8 CLI tests, and all 28,237 non-pending imported cases passed; 3 upstream-pending skipped.
Corpus FP/FN: Rails selected scope => 1 matched, 0 FN, 0 FP, 0 unsupported/custom. Forem app,lib => 1,915 matched, 0 FN, 0 FP, 414 unsupported/plugin offenses separated.
Correction parity: 11,255 corrections validated; no correction behavior changed in this tranche.
Benchmark delta: Not measured.
Known residual: Rails scope remains intentionally narrow; broader Rails, GitLab, Discourse, and additional corpora remain open.
Commit: Recorded by the enclosing pinned-corpus/config-parity commit.
```

### Pinned GitLab exact-set closure

```text
Scope: Execution-order item 2, GitLab c626ef78babc4ee0ae88de21eeaa48e39e84d1d9, app,lib,config, real gitlab-styles config, RuboCop 1.81.7.
Behavior changed: quote-only Prism StringNode regexp fragments no longer reach string-literal correction; block rescue alignment honors explicitly enabled BeginEndAlignment while accepting selector/dot alignment; RuboCop 1.81 nested logical-parentheses behavior is version-gated; UselessAccessModifier consumes global ActiveSupport state; Style/Next mirrors rubocop-ast's narrow enumerator predicate.
RuboCop reference/version: RuboCop 1.81.7 with rubocop-ast 1.49.1 and GitLab plugin bundle; RuboCop 1.85.0 fixture behavior retained through version/config boundaries.
Tests added: 6 focused fixture cases covering regexp fragments, block rescue alignment, real AllCops ActiveSupport propagation, 1.81 parent contexts, and positive/negative enumerator dispatch.
Fixture result: cargo test --test tester -- --nocapture => 28,243 non-pending cases passed; 3 upstream-pending skipped.
Corpus FP/FN: GitLab => 0 matched because effective config reports no offenses, 0 FN, 0 FP, 0 unsupported. Fresh regressions: Sidekiq => 2,632 matched, 0 FN/FP; Rails selected scope => 1 matched, 0 FN/FP; Forem => 1,915 matched, 0 FN/FP, 414 unsupported/plugin offenses separated.
Correction parity: 11,256 corrections validated (+1 regression correction).
Benchmark delta: Not measured; no performance claim for this correctness tranche.
Known residual: broader Rails, Discourse, five additional diverse corpora, correction-byte corpus differential, and remaining production gates stay open.
Commit: Recorded by the enclosing GitLab exact-parity commit.
```

### Pinned Discourse exact-set closure

```text
Scope: Execution-order item 2, Discourse 87f9d907abbb395159da6e1a780b200b03d8e6aa, app,lib, real stree-compatible rubocop-discourse config, RuboCop 1.85.0.
Behavior changed: RedundantParentheses now follows RuboCop's parent-sensitive offense-message cascade and resolves nested unary sends before deciding whether parentheses are redundant; InvertibleUnlessCondition excludes Prism calls carrying blocks because rubocop-ast dispatches those as block nodes; RedundantBegin recognizes explicit begin nodes used directly as call receiver/arguments. The corpus manifest now pins each target's parity bundle, and crash sweeps pass that bundle into fast-cop config loading.
RuboCop reference/version: RuboCop 1.85.0, rubocop-ast 1.50.0, rubocop-discourse 3.18.0, and upstream Style/RedundantParentheses, Style/InvertibleUnlessCondition, and Style/RedundantBegin sources.
Tests added: 3 focused fixture cases covering parent-sensitive comparison/assignment/logical/unary/begin-rescue parentheses, block-bearing invertible calls, and explicit begin operator arguments.
Fixture result: cargo test --test tester -- --nocapture => 28,246 non-pending cases passed; 3 upstream-pending skipped.
Corpus FP/FN: Discourse app,lib => effective config reports 0 offenses for both tools, 0 FN, 0 FP, 0 unsupported/custom. Bundle-aware crash sweep exits 0 with no panic/error. Fresh regressions remain exact: Sidekiq 2,632 matched; Rails selected scope 1 matched; Forem 1,915 matched plus 414 unsupported/plugin offenses separated; GitLab effective config 0 offenses. Every implemented-cop gate has 0 FN/FP.
Correction parity: 11,256 corrections validated; no correction behavior changed in this tranche.
Benchmark delta: Not measured; no performance claim for this correctness tranche.
Known residual: broader Rails, four additional diverse corpora, correction-byte corpus differential, and remaining production gates stay open.
Commit: Recorded by the enclosing Discourse exact-parity commit.
```

### Pinned Sinatra exact-set closure

```text
Scope: Execution-order item 2, Sinatra 0c88089be7668326ec5ed52671732f8565a16353, lib, real project config, RuboCop 1.85.0.
Behavior changed: shared guard-clause detection no longer treats `throw` as a rubocop-ast guard terminator; Lint/UselessRuby2Keywords resolves direct method definitions through nested StatementsNode ancestry, including singleton-class bodies, and no longer stores Prism wrappers through unsafe ptr::read lifetime extensions. Sinatra is pinned with its own locked RuboCop bundle and crash-sweep target.
RuboCop reference/version: RuboCop 1.85.0, rubocop-ast 1.50.0, and upstream Layout/EmptyLineAfterGuardClause plus Lint/UselessRuby2Keywords sources.
Tests added: 2 focused fixture cases covering a `throw` modifier and conditional ruby2_keywords for an allowed singleton-class splat method.
Fixture result: cargo test --test tester -- --nocapture => 28,248 non-pending cases passed; 3 upstream-pending skipped.
Corpus FP/FN: Sinatra lib => 49 matched, 0 FN, 0 FP, 0 unsupported/custom; bundle-aware crash sweep exits 1 only for those expected offenses with no panic/error. Fresh regressions remain exact: Sidekiq 2,632 matched; Rails selected scope 1 matched; Forem 1,915 matched plus 414 unsupported/plugin offenses separated; Discourse effective config 0 offenses; GitLab effective config 0 offenses.
Correction parity: 11,256 corrections validated; no correction behavior changed in this tranche.
Benchmark delta: Not measured; no performance claim for this correctness tranche.
Known residual: broader Rails, four additional diverse corpora, correction-byte corpus differential, and remaining production gates stay open.
Commit: Recorded by the enclosing Sinatra exact-parity commit.
```

### Pinned Jekyll exact-set closure

```text
Scope: Execution-order item 2, Jekyll 7697d249793d6c48c66a7293310a718aec01f660, lib, real project/plugin config, declared RuboCop 1.57.2 contract.
Behavior changed: pre-1.76 Naming/PredicateName directives suppress canonical Naming/PredicatePrefix while post-rename stale directives remain ineffective; exact upstream release gates preserve pre-1.58 RedundantParentheses, pre-1.67 SafeNavigation, pre-1.70 RedundantLineContinuation, and pre-1.76.2 AmbiguousRange semantics; raw concatenation scans ignore parsed string/heredoc fragments; double-quote conversion honors overlapping backslash escapes.
RuboCop reference/version: RuboCop 1.57.2 with rubocop-ast 1.50.0, rubocop-minitest 0.34.5, rubocop-performance 1.23.1, rubocop-rake 0.6.0, and rubocop-rspec 3.0.0; behavior thresholds traced to upstream commits/tags.
Tests added: 2 fixture cases, 1 end-to-end post-rename directive regression, 1 direct alias-boundary unit test, and 1 four-cop old-vs-modern version-boundary integration test.
Fixture result: cargo test --test tester -- --nocapture => 28,250 non-pending cases passed; 3 upstream-pending skipped.
Corpus FP/FN: Jekyll lib => effective config reports 0 offenses for both tools, 0 FN, 0 FP, 0 unsupported/custom. Fresh final-source regressions remain exact: Sidekiq 2,632 matched; Rails selected scope 1 matched; Forem 1,915 matched plus 414 unsupported/plugin offenses separated; Discourse effective config 0 offenses; Sinatra 49 matched; GitLab effective config 0 offenses. Bundle-aware crash sweep passes every non-heavy pinned target, including the canonical fetched Jekyll checkout.
Correction parity: 11,256 corrections validated; no correction behavior changed in this tranche.
Benchmark delta: Not measured; no performance claim for this correctness tranche.
Known residual: expanded Rails and three additional diverse corpora, correction-byte corpus differential, and remaining production gates stay open.
Commit: Recorded by the enclosing Jekyll exact-parity commit.
```

### Parity cache hygiene

```text
Scope: Corpus-parity and crash-sweep tooling.
Behavior changed: both corpus entrypoints automatically prune RuboCop cache directories stale for seven days; the standalone cleanup command supports age overrides, dry runs, and quiet automation.
Safety boundary: only directories named rubocop_cache below parity results and /tmp/ruby-fast-cop-* are eligible. Corpus checkouts, exact-diff artifacts, Cargo outputs, and gem caches are preserved.
Validation: shell syntax checks passed; a live cleanup removed 6 stale cache directories (4 KiB), and the immediate follow-up dry run found 0 eligible directories.
Known residual: this maintenance cache is separate from the still-unimplemented production lint-result cache in P1.6.
Commit: Recorded by the enclosing cache-hygiene commit.
```

### Expanded pinned Rails exact-set closure

```text
Scope: Execution-order item 2, Rails 985e510db4331798e5bf43b892cef9ede7dca43f, expanded from four selected libraries to all 12 framework lib trees.
Behavior changed: Lint/InterpolationCheck treats an unmatched single-quoted `#{` marker as ordinary content instead of constructing an inverted slice and panicking; Layout/IndentationWidth and Layout/ElseAlignment now mirror RuboCop CheckAssignment#on_send by checking the last argument of every call, including operator calls such as `@buffer << if ... end`, while suppressing duplicate ordinary IfNode dispatch.
RuboCop reference/version: RuboCop 1.85.0 with rubocop-ast 1.49.1; upstream Lint/InterpolationCheck, Layout/IndentationWidth, Layout/ElseAlignment, CheckAssignment, and EndKeywordAlignment sources.
Tests added: 3 focused fixture cases covering the unmatched interpolation marker crash and variable-style body/else alignment for a conditional operator-call argument.
Fixture result: cargo test --all-targets => 61 library tests, 12 AST CLI tests, 9 CLI tests, 1 version-boundary integration test, and 28,253 non-pending fixture/regression cases passed; 3 upstream-pending skipped.
Corpus FP/FN: Expanded Rails => 1 matched, 0 FN, 0 FP, 0 unsupported/custom. Fresh final-source regressions remain exact: Sidekiq 2,632 matched; Forem 1,915 matched plus 414 unsupported/plugin offenses separated; Discourse 0; Sinatra 49; Jekyll 0; GitLab 0. Bundle-aware crash sweep passes every non-heavy pinned target with the expanded Rails scope.
Correction parity: 11,256 corrections validated; no correction output changed in this tranche.
Benchmark delta: Not measured; no performance claim for this correctness tranche.
Known residual: three additional diverse corpora, correction-byte corpus differential, and remaining production gates stay open.
Commit: Recorded by the enclosing expanded-Rails parity commit.
```

### Pinned Mastodon exact-set closure

```text
Scope: Execution-order item 2, Mastodon 9edbe4706a94daa2ad63ee3ec6f1241cc4dd0456, app,lib,config, real project/plugin config, RuboCop 1.88.2.
Behavior changed: official plugin default configs merge with bundled-default provenance without leaking a target Ruby version inferred from the plugin gem directory; attached Prism blocks participate in pre-3.4 ArgumentsForwarding safety; postfix if/unless operator alignment distinguishes modifier keywords from ternary tokens; FileOpen return values, ENV comparisons, direct OR ancestry, memoization statement identity, and singleton-class method_missing scopes match RuboCop. Exact diff accounting separates directive diagnostics whose truth depends on an unimplemented plugin cop.
RuboCop reference/version: RuboCop 1.88.2, rubocop-ast 1.50.0, rubocop-capybara 3.0.0, rubocop-i18n 3.3.0, rubocop-performance 1.26.1, rubocop-rails 2.36.0, rubocop-rspec 3.10.2, and rubocop-rspec_rails 2.32.0.
Tests added: 9 focused fixture/regression cases plus extension-loader normalization coverage.
Fixture result: cargo test --test tester -- --nocapture => 28,262 non-pending fixture/regression cases passed; 3 upstream-pending skipped.
Corpus FP/FN: Mastodon app,lib,config => 0 implemented FN, 0 FP; one plugin-derived RedundantCopDisableDirective diagnostic separated. Bundle-aware crash sweep exits 0 with no panic/error.
Correction parity: 11,256 corrections validated; no correction output changed in this tranche.
Benchmark delta: Not measured; no performance claim for this correctness tranche.
Known residual: two additional diverse corpora, correction-byte corpus differential, and remaining production gates stay open.
Commit: Recorded by the enclosing Mastodon exact-parity commit.
```

### Pinned Thor and Liquid exact-set closure

```text
Scope: Execution-order item 2, Thor cb11e8e87b3cfe6bc9f6d4b092897f0dfda2476d lib,bin,Thorfile and Liquid 807d45a6b3d4568e64e86b375e3702df2c7c860c lib, using each project's real config.
Behavior changed: inherited-gem ERB now runs with Bundler and RuboCop activated, and errors from an existing inherited-gem config propagate instead of silently dropping the profile. Style/MethodCallWithArgsParentheses applies AllowedMethods to Prism YieldNode. RescueEnsureAlignment distinguishes an effective peer config from a low-level fixture where that peer is absent.
RuboCop reference/version: Thor uses RuboCop 1.88.2 analyzing as Ruby 2.6. Liquid uses RuboCop 1.82.1, rubocop-shopify 2.18.0, and rubocop-performance 1.26.1 with target Ruby 4.0.
Tests added: Bundler/RuboCop-visible ERB regression, allowed-yield regression, and lambda-rescue start-of-line alignment regression.
Fixture result: 28,266 runnable fixture/regression cases passed, 3 upstream-pending skipped, 11,261 corrections validated.
Corpus FP/FN: Thor => 0 FN, 0 FP, 0 unsupported/custom. Liquid => 0 FN, 0 FP, 0 unsupported/custom.
Correction parity: Existing 11,261 correction cases remain exact. Thor's 36 files and Liquid's 64 files are byte/mode exact in both safe and all modes.
Benchmark delta: Not measured.
Known residual: Edge-file matrix, parity CI, all-fixture multi-cop correction differential, and remaining production gates stay open.
Commit: Pending enclosing exact-corpus commit.
```

### Mandatory Ruby syntax diagnostics and exit boundary

```text
Scope: Execution-order item 1, P0.3 syntax-vs-tool failures and correction safety.
Behavior changed: Prism parse failures become mandatory fatal Lint/Syntax offenses even when --only selects another cop; malformed Ruby exits 1, --except Lint/Syntax exits 2, and -a/-A never edit a parser recovery AST. Prism recovery-only diagnostics and ranges are normalized to RuboCop 1.85 parser output. The gate lives at file lint/correction boundaries so low-level imported cop-spec fragments remain testable.
RuboCop reference/version: RuboCop 1.85.0 with parser 3.3 and ruby-prism 1.9.0 diagnostics; differential goldens cover missing end, open call/array, unmatched closer/hash tokens, bare instance-variable marker, and unterminated string.
Tests added: CLI tool-failure coverage extended for disabling Lint/Syntax; mandatory syntax/autocorrect, four-case recovery-diagnostic golden, and top-level template-yield semantic-context regressions.
Fixture result: cargo test --test tester => all 28,262 non-pending fixture/regression cases passed; 3 upstream-pending skipped. cargo test --test cli => 12/12 passed.
Corpus FP/FN: Full release crash sweep, including heavy GitLab, passed all eight pinned targets. Exact differentials remain clean: Sidekiq 2,632 matched / 0 FN / 0 FP; GitLab 0 FN / 0 FP. GitLab's real Builder template proved top-level yield must remain accepted.
Correction parity: 11,256 prior correction cases retained; malformed-source test proves zero file mutation.
Benchmark delta: Not measured; syntax-error paths are exceptional, and valid-source traversal remains single-pass.
Known residual: target-version syntax emulation beyond existing Ruby 3.1 hash omission remains incomplete; invalid encoding/BOM/CRLF/huge-file matrix and internal/cop panic containment remain open.
Commit: Recorded by the enclosing syntax/error-boundary commit.
```

### Zero project-owned unsafe Rust

```text
Scope: Execution-order item 1, P0.4 project-owned unsafe inventory and ownership restructuring.
Behavior changed: all 11 unsafe operations were removed. UselessOr carries source ranges instead of copying Node wrappers; NumberConversion recursively borrows receiver nodes; DuplicateBranch uses method-local Prism lifetimes and accessor-owned rescue wrappers; MinMaxComparison returns slices tied to source lifetime. Cargo now forbids unsafe code across every package target.
RuboCop/Prism reference: ruby-prism 1.9.0 ownership contract (Node wrappers are pointer-backed, non-Clone/non-Copy) and RuboCop 1.85.0 UselessOr, NumberConversion, DuplicateBranch, and MinMaxComparison control flow. UNSAFE.md records the before/after inventory and zero residual project proof obligations.
Tests added: no fixture semantics changed; existing imported suites exhaustively cover OR chains, ignored receiver chains, if/unless/case/case-match/rescue branches, and min/max corrections. Package-wide forbid is a compile-time regression gate.
Fixture result: 606/606 fixture files; 28,262 runnable cases passed, 3 upstream-pending skipped, 11,256 corrections validated. cargo check --all-targets passed with unsafe forbidden.
Corpus FP/FN: Sidekiq exact differential remains 2,632 matched / 0 FN / 0 FP. Full eight-target release crash sweep, including heavy GitLab, passed with baseline offense counts.
Correction parity: 11,256/11,256 retained; changed corrections remain byte-validated by imported fixtures.
Benchmark delta: Not measured; changed files lost net code and wrapper/string copies, but no performance claim is made.
Known residual: installed stable-aarch64 toolchain has no Miri component; dependency-level Miri-compatible testing, sanitizers, and parser/correction fuzzers remain open.
Commit: Recorded by the enclosing unsafe-elimination commit.
```

### Checked correction failure boundary

```text
Scope: Execution-order item 1, P0.2/P0.3 malformed-edit safety, cycle handling, and repeat-run regression coverage.
Behavior changed: production correction validates start/end ordering, source bounds, and UTF-8 character boundaries before applying any group; invalid cop edits, repeated source checksums, and the RuboCop-compatible 200-pass cap return typed tool errors before file replacement. New checked source APIs expose failures without breaking legacy tuple APIs, which preserve the original source on failure. Same-cop intra-group overlap ordering remains compatible with imported HeredocArgumentClosingParenthesis and SoleNestedConditional corrections.
RuboCop reference/version: RuboCop 1.85.0 Runner::InfiniteCorrectionLoop, MAX_ITERATIONS = 200, Team corrector merge behavior, and Parser::TreeRewriter clobber handling.
Tests added: focused malformed-range, UTF-8-boundary, equal-offset insertion, checked-API input-preservation, toggling-cycle, 200-pass-cap, and failed-file-write tests; CLI repeat-run idempotence regression for a stable correction.
Fixture result: cargo test --test tester -- --nocapture => 28,262 runnable fixture/regression cases passed, 3 upstream-pending skipped.
Correction parity: 11,256/11,256 corrections retained. Fixture-wide fresh-invocation idempotence is intentionally not asserted: RuboCop cops such as Style/UnlessElse defer nested corrections to a later invocation.
Corpus FP/FN: Fresh pinned Sidekiq exact differential => 2,632 matched, 0 FN, 0 FP, 0 unsupported/custom.
Benchmark delta: Cycle detection retains at most 201 fixed-size source hashes; no hot-path benchmark claim made.
Known residual: cross-cop conflict priority, incompatible-cop behavior, all-fixture/corpus -a/-A byte differential, correction fuzzing, and panic containment remain open.
Commit: Recorded by the enclosing correction-hardening commit.
```

### RuboCop-compatible cross-cop correction collation

```text
Scope: Execution-order item 1, P0.2 conflict priority, overlapping edits, incompatible cops, and transactional cop merge.
Behavior changed: correction candidates now collate by RuboCop 1.85 runtime registry order instead of source offset. Each cop retains the port's established flattened/source-ordered edit semantics; its effective corrector then merges atomically against prior cops. A cross-cop clobber rejects every edit from the later cop, crossing deletions fuse, an outer replacement swallows nested deletions, and an accepted cop directionally suppresses its declared incompatible later cops. Configured file runs select pinned RuboCop 1.57, 1.85, or 1.88 incompatibility behavior.
RuboCop reference/version: RuboCop 1.85.0 Cop::Team#each_corrector/#collate_corrections, Commissioner::InvestigationReport, Cop::Base.autocorrect_incompatible_with, RuboCop::Cop::Corrector policies, and parser 3.3.12 TreeRewriter::Action; incompatibility deltas compared against RuboCop 1.57.2, 1.81.7, and 1.88.2.
Tests added: registry-order winner, cop-atomic clobber rejection, directional incompatibility, crossing-deletion fusion, nested-deletion swallowing in both merge orders, metadata completeness/reproducibility, first-seen custom-cop ordering, 1.57/1.85/1.88 boundary, and real CLI IfUnlessModifier/SoleNestedConditional golden.
Fixture result: cargo test --test tester -- --nocapture => 28,262 runnable fixture/regression cases passed, 3 upstream-pending skipped.
Correction parity: 11,256/11,256 corrections retained. Style/Next nested correction specifically guards the cop-local flattened-vs-cross-cop TreeRewriter boundary.
Corpus FP/FN: Fresh pinned Sidekiq exact differential => 2,632 matched, 0 FN, 0 FP, 0 unsupported/custom.
Benchmark delta: Generated match dispatch avoids runtime registry lookup/allocation; no benchmark claim made.
Known residual: all-fixture/corpus multi-cop -a/-A byte differential and correction fuzz/property testing remain open under their dedicated checklist items.
Commit: Recorded by the enclosing correction-collation commit.
```

### Corrected-offense exit status

```text
Scope: Execution-order item 1, P0.2 corrected-offense reporting and process status.
Behavior changed: The existing post-correction residual set already determines process status while corrected offenses remain visible. File reports now sort the combined cross-pass corrected/residual set by RuboCop's line, column, cop name, message, and severity order instead of correction encounter order.
RuboCop reference/version: RuboCop 1.85.0 Runner#considered_failure?, Runner#do_inspection_loop, ExecuteRunner, and live JSON CLI output.
Tests added: mixed safe-corrected Style/RedundantReturn plus residual Metrics/MethodLength regression proves corrected=true remains reported, residual corrected=false remains reported, corrected bytes persist, and the process exits 1.
Fixture result: cargo test --all-targets passed; imported suite totals 28,265 cases with 28,262 runnable passes and 3 upstream-pending skips. CLI integration suite is 15/15.
Corpus FP/FN: No cop detection behavior changed.
Correction parity: 11,256/11,256 corrections retained; safe-only and all-correction tests retain the fully corrected exit-0 and withheld-unsafe exit-1 cases.
Benchmark delta: One final in-file offense sort was added; no benchmark claim made.
Known residual: --fail-level and display-only fail-level behavior remain open; correction-byte corpus differential remains open.
Commit: Recorded by the enclosing corrected-offense exit-status commit.
```

### Sidekiq safe/all autocorrect byte parity

```text
Scope: Execution-order item 1, P0.2 real-project safe/all autocorrect differential and filesystem semantics.
Behavior changed: Generated RuboCop defaults now model both Safe and SafeAutoCorrect; configured correction iterations replay the full file lint pipeline; correction rejects newly introduced parser errors without rejecting context-invalid imported snippets; ScriptPermission performs RuboCop's executable-bit correction; persistent ignored-node state is scoped to the RuboCop cops that use it. Layout, block delimiter, accessor grouping, argument, rescue-variable, modifier, and regexp-scope corrections were aligned from exact byte diffs.
RuboCop reference/version: RuboCop 1.85.0 safe correction over pinned Sidekiq a6782d60200d45eb4b98a99016f6fa2c399b293c, lib.
Tests added: Sidekiq detached-worktree correction differential; ScriptPermission mode/symlink regression; introduced-syntax failure regression; imported AccessorGrouping correction update. The harness records metadata/JSON/stderr/changed files, rejects unsupported correction contamination, and cleans only stale RuboCop caches.
Fixture result: cargo test --test tester -- --nocapture => 28,262 runnable fixture/regression cases passed, 3 upstream-pending skipped, 11,256 corrections validated. cargo test --test cli => 16/16 passed. correction_failure_tests => 5/5 passed.
Correction parity: Sidekiq safe and all modes => 69 Ruby files byte-identical with identical modes in each mode.
Corpus FP/FN: Detection unchanged; pinned Sidekiq offense-set gate remains 2,632 matched, 0 FN, 0 FP.
Benchmark delta: Not measured; detached-worktree harness builds once per run. No performance claim.
Known residual: Remaining pinned corpora, all-fixture multi-cop differential, and correction fuzz/property testing remain open.
Commit: Recorded by the enclosing Sidekiq safe-autocorrect parity commit.
```

### Sinatra safe/all autocorrect byte parity

```text
Scope: P0.2 second independent real-project correction differential, pinned Sinatra 0c88089be7668326ec5ed52671732f8565a16353 lib.
Behavior changed: WhileUntilModifier stops lexical parent inference at a newline, matching a standalone loop in a block body; shared alignment tokenization skips balanced percent literals so trailing comments remain visible after RegexpLiteral correction.
RuboCop reference/version: RuboCop 1.85.0, StatementModifier#parenthesize?, Layout/ExtraSpacing, and PrecedingFollowingAlignment; analyzing as Ruby 2.7.
Tests added: Exact detached-worktree safe/all correction differential over Sinatra lib.
Fixture result: 28,262 runnable fixture/regression cases passed, 3 upstream-pending skipped, 11,256 corrections validated.
Correction parity: Safe and all modes => 7 Ruby files byte-identical with identical modes in each mode.
Corpus FP/FN: Detection gate remains 49 matched, 0 FN, 0 FP.
Benchmark delta: Not measured.
Known residual: Remaining pinned corpora, all-fixture multi-cop differential, and correction fuzz/property testing remain open.
Commit: Recorded by the enclosing Sinatra autocorrect parity commit.
```

### Jekyll safe/all autocorrect no-op parity

```text
Scope: P0.2 old-version/config correction gate, pinned Jekyll 7697d249793d6c48c66a7293310a718aec01f660 lib.
RuboCop reference/version: Declared RuboCop 1.57.2 contract, analyzing as Ruby 2.7, with project plugins/defaults.
Fixture result: Existing 11,256 correction fixture gate retained by the preceding code tranche.
Correction parity: Safe and all modes => 89 Ruby files byte-identical with identical modes; both tools changed zero files.
Corpus FP/FN: Existing effective-config detection gate remains 0 FN / 0 FP.
Benchmark delta: Not measured.
Known residual: Remaining pinned corpora, all-fixture multi-cop differential, and correction fuzz/property testing remain open.
Commit: Documentation-only acceptance record.
```

### Discourse safe/all autocorrect no-op parity

```text
Scope: P0.2 plugin-heavy correction isolation gate, pinned Discourse 87f9d907abbb395159da6e1a780b200b03d8e6aa app,lib.
RuboCop reference/version: RuboCop 1.85.0 plus rubocop-discourse 3.18.0, analyzing as Ruby 3.3.
Correction parity: Safe and all modes => 1,918 Ruby files byte-identical with identical modes; both tools changed zero files and no unsupported/plugin cop was corrected.
Corpus FP/FN: Existing effective-config detection gate remains 0 FN / 0 FP.
Benchmark delta: Not measured.
Known residual: Remaining pinned corpora, all-fixture multi-cop differential, and correction fuzz/property testing remain open.
Commit: Documentation-only acceptance record.
```

### Expanded Rails safe/all autocorrect parity

```text
Scope: P0.2 broad framework correction gate, pinned Rails 985e510db4331798e5bf43b892cef9ede7dca43f across all 12 framework lib trees.
RuboCop reference/version: Project bundle/config, analyzing as Ruby 3.3.
Correction parity: Safe and all modes => 1,433 Ruby files byte-identical with identical modes.
Corpus FP/FN: Existing detection gate remains 1 matched, 0 FN, 0 FP.
Benchmark delta: Not measured.
Known residual: Remaining pinned corpora, all-fixture multi-cop differential, and correction fuzz/property testing remain open.
Commit: Documentation-only acceptance record.
```

### Forem safe/all autocorrect parity

```text
Scope: P0.2 plugin-heavy production Rails correction gate, pinned Forem 5ee6b7bd31b25d536213bb3f6a3f5f583716eaf9 app,lib.
Behavior changed: Rescue/implicit-begin alignment, multiline indentation, comment-preserving condition rewrites, block-aware string-concatenation safety, exact ClassStructure nearest-sibling moves, recursive-literal classification, TreeRewriter boundary collation, and CLI-excluded plugin directive handling now match RuboCop. The correction harness passes equivalent plugin exclusions to both binaries and records both argument sets.
RuboCop reference/version: RuboCop 1.85.0 plus Forem's project plugins/config, analyzing as Ruby 3.3.
Tests added: BeginEndAlignment same-line correction, CaseLikeIf inline-comment preservation, CLI external-cop --except directive correction, and ClassStructure correction-collation regression.
Fixture result: 28,264 runnable fixture/regression cases passed, 3 upstream-pending skipped, 11,261 corrections validated. CLI integration suite is 17/17; correction-engine suite is 21/21.
Correction parity: Safe and all modes => 1,247 Ruby files byte-identical after symmetric exclusion of plugin cops corrected by RuboCop but not implemented natively.
Corpus FP/FN: Existing Forem detection gate remains 1,915 implemented matches, 0 FN, 0 FP; unsupported/custom cops remain separated.
Benchmark delta: Not measured.
Known residual: All-fixture multi-cop differential and correction fuzz/property testing remain open.
Commit: Recorded by the enclosing Forem autocorrect parity commit.
```

### GitLab safe/all autocorrect parity

```text
Scope: P0.2 very-large monorepo correction gate, pinned GitLab c626ef78babc4ee0ae88de21eeaa48e39e84d1d9 app,lib,config.
Behavior changed: No product code changed; the existing correction engine and GitLab RuboCop 1.81 compatibility paths passed the complete effective-config differential.
RuboCop reference/version: RuboCop 1.81.7 through gitlab-styles, analyzing as Ruby 3.2.
Tests added: Exact detached-worktree safe/all correction differential over GitLab app,lib,config.
Correction parity: Safe and all modes => 11,393 Ruby files byte-identical with file modes preserved.
Corpus FP/FN: Existing GitLab detection gate remains 0 FN / 0 FP under its effective config.
Benchmark delta: Not measured.
Known residual: All-fixture multi-cop differential and correction fuzz/property testing remain open.
Commit: Pending enclosing correction-corpus acceptance commit.
```

### Mastodon safe/all autocorrect parity

```text
Scope: P0.2 plugin-heavy production Rails correction gate, pinned Mastodon 9edbe4706a94daa2ad63ee3ec6f1241cc4dd0456 app,lib,config.
Behavior changed: No product code changed. Both tools receive `--except Rails/UniqueValidationWithoutIndex`, symmetrically excluding the unsupported plugin cop and making its inline disable provably redundant to each tool.
RuboCop reference/version: RuboCop 1.88.2 plus Mastodon's six official plugins/config, analyzing as Ruby 3.3.
Tests added: Exact detached-worktree safe/all correction differential over Mastodon app,lib,config.
Correction parity: Safe and all modes => 1,387 Ruby files byte-identical with file modes preserved.
Corpus FP/FN: Existing Mastodon detection gate remains 0 implemented FN / 0 FP; the one plugin-derived directive diagnostic remains explicitly separated when the Rails cop is not excluded.
Benchmark delta: Not measured.
Known residual: All-fixture multi-cop differential and correction fuzz/property testing remain open.
Commit: Pending enclosing correction-corpus acceptance commit.
```

### Stdin, stderr, severity, and fail-level compatibility

```text
Scope: Execution-order item 3; P0.3 diagnostics/exit status, P0.5 stdin-path config scope, P1.1 fail levels, and P1.2 stdin/editor pipelines.
Behavior changed: -s/--stdin uses its virtual path for config discovery, per-cop Include/Exclude, filename cops, and diagnostics without exposing a fake physical path to filesystem cops. --stderr isolates corrected emacs source on stdout and places the RuboCop separator on the diagnostic stream; JSON suppresses corrected source as an integration formatter. Per-cop Severity overrides now apply centrally with distinct info/refactor/convention/warning/error/fatal levels. --fail-level accepts RuboCop names/codes including A, and display-only filtering does not alter independent exit qualification.
RuboCop reference/version: RuboCop 1.85.0 Options, Runner#considered_failure?, Runner#offense_displayed?, ExecuteRunner#maybe_print_corrected_source, and live emacs/JSON stdin probes.
Tests added: stdin config discovery, virtual-path per-cop exclusion, physical-metadata isolation, emacs corrected-source stdout/stderr contracts, JSON integration suppression, invalid stdin/path combinations, severity override/default info exit, explicit fail-level display filtering, and autocorrect fail level after successful correction.
Fixture result: cargo test --all-targets passed; CLI integration suite is 23/23.
Correction parity: Existing 11,261 correction gate retained; stdin correction uses the same configured iterative pipeline as file correction.
Corpus FP/FN: No default cop detection changed; configured Severity changes presentation/exit qualification only.
Benchmark delta: Not measured. Stdin remains in-memory and performs no cache/filesystem write.
Known residual: Replace the remaining ad hoc parser, implement exact editor-mode latency/cancellation, panic containment/raise-cop-error, nested per-file config stores, option-file/env precedence, and broader formatter suite.
Commit: Pending enclosing CLI/stdin compatibility commit.
```

### Default options and selection aliases

```text
Scope: Execution-order item 3; P0.5/P1.1 CLI option-source precedence and essential selection modes.
Behavior changed: cwd-local .rubocop, RUBOCOP_OPTS, and explicit argv are shell-split/concatenated in RuboCop order; later formatter/cop selection wins and malformed quoting exits 2. --lint, --fix-layout, --safe, pending-cop enable/disable, and parallel/no-parallel compatibility flags are accepted. Safe inspection uses effective cop Safe independently from SafeAutoCorrect.
RuboCop reference/version: RuboCop 1.85.0 ArgumentsFile, ArgumentsEnv, Options#parse, and add_check_options.
Tests added: Three-layer file/env/CLI precedence, malformed file/env shell syntax, lint department selection, unsafe-cop filtering, layout-only safe correction, and pending-cop CLI override.
Fixture result: cargo test --all-targets passed; CLI integration suite is 27/27.
Correction parity: 11,261/11,261 correction fixtures retained. Historical `--fix-layout` safe-only behavior was superseded by the correction-CLI parity tranche below; `-x` now matches RuboCop's all-correction Layout contract.
Corpus FP/FN: Default invocation unchanged when neither .rubocop nor RUBOCOP_OPTS exists.
Benchmark delta: shell tokenization occurs once per invocation; no benchmark claim made.
Known residual: Replace remaining manual argv dispatch with tested parser, complete aliases/help snapshot, implement output pairs, fail-fast/list-target/init, and nested per-file config stores.
Commit: Pending enclosing default-option compatibility commit.
```

### Structured CLI parser

```text
Scope: Execution-order item 3; P1.1 parser replacement and help contract.
Behavior changed: Manual argv indexing was replaced by lexopt's structured short/long/value parser. Attached long values, option termination before dash-prefixed paths, clustered short parsing, non-UTF-8 paths, and deterministic unknown/missing-option failures now have one parser path; .rubocop/env/argv still feed the same ordered token stream.
RuboCop reference/version: RuboCop 1.85.0 OptionParser surface for supported options.
Tests added: Full help snapshot plus --config=, --format=, --only=, spaces in config paths, and -- termination before a dash-prefixed Ruby path.
Fixture result: cargo test --all-targets passed; CLI integration suite is 29/29.
Correction parity: No correction behavior changed.
Corpus FP/FN: No cop/config behavior changed.
Benchmark delta: Argument parsing remains once per process; no benchmark claim made.
Known residual: Implement remaining RuboCop aliases/options and repeated formatter/output associations; snapshot currently covers the supported subset.
Commit: Pending enclosing structured-parser commit.
```

### Cached per-file config resolution

```text
Scope: Execution-order item 3; P0.5 cwd/ancestor/explicit/stdin/nested config discovery.
Behavior changed: Runner now mirrors RuboCop ConfigStore shape: each target directory resolves its nearest .rubocop.yml, directory lookups are cached, and all paths resolving to one config reuse one effective Config plus selected cop vector. CLI pending/safe/only/except overrides apply to every context; explicit -c maps every target to one context. Config selection happens before Include/Exclude filtering. Recursive file order is sorted.
RuboCop reference/version: RuboCop 1.85.0 ConfigStore#for_file/#for_dir and ConfigLoader.configuration_file_for.
Tests added: One invocation spanning root and nested configs with different enabled cops; direct nested-file discovery; explicit config overriding nested config; malformed nested config exits 2.
Fixture result: `cargo test --all-targets` passed; CLI integration suite is 31/31. Full fixture gate is 28,267/28,267 runnable cases with 3 upstream-pending skipped and 11,262 corrections validated.
Correction parity: Sidekiq safe/all correction reruns are byte/mode exact across all 69 Ruby files.
Corpus FP/FN: Pinned Sidekiq rerun is exact: 2,632 matched, 0 false negatives, 0 false positives, 0 unsupported/custom.
Benchmark delta: Config path lookup cached per directory; parsed/effective configs and cop vectors cached per config path. No benchmark claim made.
Known residual: Broader config-option differential remains under dedicated config gates.
Commit: d949e87.
```

### Project-root and user config discovery

```text
Scope: Execution-order item 3; remaining P0.5 config discovery precedence.
Behavior changed: Upward per-file `.rubocop.yml` search now stops at RuboCop's cwd-derived outermost Gemfile/gems.rb project root. When no project dotfile applies, resolution checks project `.config/.rubocop.yml`, project `.config/rubocop/config.yml`, `$HOME/.rubocop.yml`, XDG `rubocop/config.yml`, then bundled defaults in upstream order.
RuboCop reference/version: RuboCop 1.85.0 ConfigFinder, FileFinder, ConfigLoader, and ConfigStore.
Tests added: Conflicting parent config proves Gemfile/gems.rb project-root stop; project dot-config precedence, project XDG config, HOME-over-XDG, explicit XDG, and default `$HOME/.config` fallback are covered in one isolated CLI integration test.
Fixture result: `cargo test --all-targets` passed; CLI integration suite is 32/32. Fixture/correction totals remain 28,267 runnable + 3 upstream-pending and 11,262 validated corrections.
Correction parity: Sidekiq safe/all correction reruns are byte/mode exact across all 69 Ruby files.
Corpus FP/FN: Pinned Sidekiq rerun is exact: 2,632 matched, 0 false negatives, 0 false positives, 0 unsupported/custom.
Benchmark delta: Project root and fallback paths are computed once per invocation; per-directory and per-config caches remain unchanged.
Known residual: Broader config-option differential remains open.
Commit: dd345b8.
```

### Parent exclusions and forced defaults

```text
Scope: Execution-order item 3; P0.5 nested config exclusions and config-store control flags.
Behavior changed: Discovered nested configs inherit only rootmost parent `AllCops/Exclude`, with relative patterns rebased to the parent config directory. Explicit `-c` bypasses parent exclusion inheritance. `--ignore-parent-exclusion` disables it, while `--force-default-config` ignores discovered/explicit configs and wins when combined with `-c`.
RuboCop reference/version: RuboCop 1.85.0 ConfigLoader#add_excludes_from_files, Config#add_excludes_from_higher_level, ConfigStore#apply_options!, and Options config flags.
Tests added: Nested/root configs use conflicting MethodLength values to prove only exclusions merge; rebased excluded/kept files, explicit-config bypass, ignore-parent mode, forced-default mode, and help snapshot are covered.
Fixture result: `cargo test --all-targets` passed; CLI integration suite is 33/33. Fixture/correction totals remain 28,267 runnable + 3 upstream-pending and 11,262 validated corrections.
Correction parity: Sidekiq safe/all correction reruns are byte/mode exact across all 69 Ruby files.
Corpus FP/FN: Pinned Sidekiq rerun is exact: 2,632 matched, 0 false negatives, 0 false positives, 0 unsupported/custom.
Benchmark delta: One root parent config load per unique nested runtime context; context cache amortizes it across files.
Known residual: Per-cop Include/Exclude differential and broader config-option matrix remain open.
Commit: 142e578.
```

### Explicit target and recognized-file selection

```text
Scope: Execution-order item 3; remaining P0.5 target discovery flags and explicit-file scope.
Behavior changed: Explicit files now bypass AllCops/Include and AllCops/Exclude by default for both lint and autocorrect while retaining per-cop Include/Exclude. --only-recognized-file-types applies recognition without global exclusion; --force-exclusion applies both recognition and global exclusion, matching TargetFinder's coupled mode. Directory discovery recognizes effective AllCops/Include plus extensionless Ruby shebang files using configurable RubyInterpreters. Explicit hidden Include patterns are honored, unconfigured hidden files stay out, hard-coded vendor/hidden skips are removed, and canonical-directory tracking prevents symlink recursion.
RuboCop reference/version: RuboCop 1.85.0 Runner#find_target_files, TargetFinder#process_explicit_path/#to_inspect?/#ruby_file?, and Config#file_to_include?.
Tests added: Explicit excluded and unknown file defaults; recognized-only vs force-exclusion; per-cop Exclude preservation; explicit autocorrection; configured/default shebang interpreters; configured and unconfigured hidden trees; symlink-cycle traversal; target/inspected/offense counts; help snapshot.
Fixture result: `cargo test --all-targets` passed; CLI integration suite is 34/34. Fixture/correction totals remain 28,267 runnable + 3 upstream-pending and 11,262 validated corrections.
Correction parity: Sidekiq safe/all correction reruns are byte/mode exact across all 69 Ruby files.
Corpus FP/FN: Pinned Sidekiq rerun is exact: 2,632 matched, 0 false negatives, 0 false positives, 0 unsupported/custom.
Benchmark delta: Not measured. Recursive discovery now follows configured hidden/vendor paths and guards symlink cycles; config-aware directory-pruning optimization remains open.
Known residual: Explicit glob arguments, full per-cop Include/Exclude differential, config-aware excluded-directory pruning, and broader config-option matrix remain open.
Commit: afc90e7.
```

### Explicit globs and cop path scope

```text
Scope: Execution-order item 3; final named P0.5 Include/Exclude and explicit-target selection gate.
Behavior changed: Explicit arguments containing `*` now expand like RuboCop, discard directory matches, produce zero targets when unmatched/invalid, sort matches, and de-duplicate final absolute paths. Recognition and ordinary force exclusion use the cwd config; ignore-parent force exclusion uses each target config; target-config RubyInterpreters still recognizes extensionless scripts. Department Include/Exclude now shallow-merges with cop config, with an explicit cop key—including []—replacing the department value. Relative patterns match only supplied/config-relative paths, including canonical config-relative paths for platform aliases; arbitrary absolute suffixes such as OS /tmp no longer trigger project-relative tmp/**/*.
RuboCop reference/version: RuboCop 1.85.0 TargetFinder#process_explicit_path/#without_excluded, Config#for_badge/#path_relative_to_config, and Cop::Base#relevant_file?.
Tests added: Quoted explicit glob expansion, overlap de-duplication, unmatched glob, cwd vs target forced exclusion, recognized-only behavior, department inheritance, cop empty-array overrides, scoped autocorrection, configless project under /tmp, root-level **/*.rb, and canonical config-relative paths.
Fixture result: `cargo test --all-targets` passed: 81 unit, 12 AST CLI, 36 CLI integration, RuboCop-version compatibility, and the full imported tester corpus. Fixture/correction totals remain 28,267 runnable + 3 upstream-pending and 11,262 validated corrections.
Correction parity: Pinned Sidekiq safe and aggressive correction reruns are byte-identical across all 69 Ruby files; aggressive mode changed the same 67 files and emitted an empty corrected-bytes diff.
Corpus FP/FN: Pinned Sidekiq rerun is exact: 2,632 matched, 0 false negatives, 0 false positives, 0 unsupported/custom.
Benchmark delta: Explicit glob expansion occurs once before config resolution; each glob result list is sorted once and final de-duplication is linear. No end-to-end benchmark was required for this selection-only tranche.
Known residual: Config-aware excluded-directory pruning and the broader config-option differential matrix remain open.
Commit: b3f14a6.
```

### Inherited config failure and remote-cache boundaries

```text
Scope: Execution-order item 3; P0.5 inherit_from/inherit_gem/remote failure compatibility and P0.3 config error integrity.
Behavior changed: Config::load is now checked and never replaces a failed discovered config with defaults. A missing literal inherit_from, missing inherit_gem, missing gem config path, and forbidden inherit_gem: rubocop now fail; an unmatched inherit_from glob remains an empty inheritance set. inherit_gem preserves YAML mapping order. Expired remote caches now send If-Modified-Since, accept 304 without rewriting, atomically replace successful downloads, reuse stale bytes only for RuboCop's SocketError boundary, and reject HTTP errors or connection refusal even when stale bytes exist. Remote URL credentials are redacted from errors.
RuboCop reference/version: RuboCop 1.85.0 ConfigLoader.read_file, ConfigLoaderResolver#base_configs/#resolve_inheritance_from_gems/#gem_config_path, and RemoteConfig#file/#request/#handle_response.
Tests added: Public checked-load missing literal; CLI exit-2 cases for missing literal/gem/gem-file and rubocop self-inheritance; unmatched inherited glob success; conditional remote request/304; stale-cache HTTP 500 and connection-refusal rejection; credential redaction.
Fixture result: `cargo test --all-targets` passed: 83 unit, 12 AST CLI, 37 CLI integration, RuboCop-version compatibility, and the full imported tester corpus. Fixture/correction totals remain 28,267 runnable + 3 upstream-pending and 11,262 validated corrections.
Correction parity: Pinned Sidekiq safe and aggressive correction reruns remain byte-identical across all 69 Ruby files.
Corpus FP/FN: Pinned Sidekiq rerun remains exact: 2,632 matched, 0 false negatives, 0 false positives, 0 unsupported/custom.
Benchmark delta: Fresh remote caches avoid network/process work for 24 hours; expired caches perform one conditional request and do not rewrite on 304. No lint hot-path change.
Known residual: Successful multi-gem inheritance differential, remote cache-root parity, malformed YAML/tag/alias matrix, and broader config-option differential remain open.
Commit: 8180e7d.
```

### Ordered gem inheritance and interoperable remote cache

```text
Scope: Execution-order item 3; closes the named P0.5 inherit_from/inherit_gem/remote cache/path-rebasing gate.
Behavior changed: inherit_gem now preserves YAML mapping order, later gems override earlier gems, and local cop config overrides every inherited gem. Remote configs select RuboCop's early cache root: RUBOCOP_CACHE_ROOT, then top-level AllCops/CacheRootDirectory, then XDG/HOME defaults; nested local/gem/remote inheritance retains that root. Remote filenames now match RuboCop's URI basename, case-insensitive YAML suffix removal, 217-byte limit, and full-URL MD5, so both tools can reuse cache entries. CacheRootDirectory remains available in effective AllCops config for the future lint-result cache.
RuboCop reference/version: RuboCop 1.85.0 ConfigLoaderResolver#resolve_inheritance_from_gems, CacheConfig.root_dir/#root_dir_from_toplevel_config, and RemoteConfig#cache_name_from_uri.
Tests added: Two isolated fake gems prove YAML order reversal changes effective LineLength and local config wins; configured cache root owns direct+nested remote entries; a fixed URL proves byte-exact RuboCop cache filename.
Fixture result: `cargo test --all-targets` passed: 84 unit, 12 AST CLI, 38 CLI integration, RuboCop-version compatibility, and the full imported tester corpus. Fixture/correction totals remain 28,267 runnable + 3 upstream-pending and 11,262 validated corrections.
Correction parity: Pinned Sidekiq safe and aggressive correction reruns remain byte-identical across all 69 Ruby files.
Corpus FP/FN: Pinned Sidekiq rerun remains exact: 2,632 matched, 0 false negatives, 0 false positives, 0 unsupported/custom.
Benchmark delta: Local configs pay no network cost; remote root/hash work occurs only during config loading, and fresh remote entries keep the existing zero-refresh 24-hour fast path. No lint hot-path change.
Known residual: YAML tag/anchor/alias/error differential, inherit_mode across remaining arrays/maps, and the broader config-option matrix remain open.
Commit: 8d1b4e4.
```

### Psych-compatible YAML configuration

```text
Scope: Execution-order item 3; closes the named P0.5 YAML tag/anchor/alias/regexp/ERB/error compatibility gate.
Behavior changed: Config ERB executes in the owning config directory with the inherited process environment. The YAML loader validates every stream document while using the first, applies anchors/aliases and << merge keys, converts Ruby Regexp and Symbol values, rejects unpermitted Ruby classes, treats empty/null input as an empty config, rejects non-map roots, and reports malformed YAML as an exit-2 config error. Duplicate keys warn with RuboCop line numbers and the later value wins. A structured Value pass is mandatory because direct deserialization into flattened RawConfig silently accepted duplicate top-level keys; only duplicate-key input invokes the Ruby/Psych compatibility converter.
RuboCop reference/version: RuboCop 1.85.0/1.88.2 ConfigLoader.load_yaml_configuration, ConfigLoader#check_duplication, YAMLDuplicationChecker, and restricted Psych ToRuby conversion.
Tests added: Three config units cover alias merge plus Regexp/Symbol values, unpermitted classes, first-document/null/non-map/malformed-stream behavior; the ERB unit proves cwd and inherited environment; three CLI integrations prove duplicate warning/last-win, YAML error exit 2, and alias+regexp cop behavior.
Fixture result: cargo test --all-targets passed: 87 unit, 12 AST CLI, 41 CLI integration, RuboCop-version compatibility, and the full imported tester corpus. Baseline remains 28,267 runnable fixture/regression cases + 3 upstream-pending skips; cargo test --test tester -- --nocapture reports 11,262 corrections validated.
Corpus FP/FN: Pinned Sidekiq rerun is exact: 2,632 matched, 0 false negatives, 0 false positives, 0 unsupported/custom.
Correction parity: Pinned Sidekiq safe and aggressive correction reruns are byte/mode exact across all 69 Ruby files.
Benchmark delta: Seven measured release runs after two warmups on pinned Sidekiq lib with caches disabled and JSON output: current fast-cop median 1.748s (1.737–1.776s), parent 8d1b4e4 median 1.827s (1.818–1.841s), and RuboCop median 2.546s (2.483–2.640s). No YAML-tranche regression was observed (~4.3% faster than parent in this sample), but fast-cop is only 1.46x faster than RuboCop. Ordinary config parsing adds one structured YAML Value conversion during config load; duplicate-key configs exceptionally spawn Ruby/Psych. This remains far below the 50–100x goal and is not production-performance evidence.
Known residual: The broader config-option differential matrix and large measured performance gap remain open.
Commit: 53072ed.
```

### Inheritance-mode merge semantics

```text
Scope: Execution-order item 3; closes the named P0.5 inherit_mode merge/override gate.
Behavior changed: Config resolution now follows RuboCop's derived-first, reverse-base fold. Arbitrary array settings union with Ruby-style de-duplication, including scalar/array pairs; nested maps merge recursively; explicit empty AllCops Include/Exclude/RubyInterpreters arrays remain distinct from absent settings. Per-cop and AllCops inherit_mode mappings shadow the root mode, merge/override keys inherit independently, and base root modes take effect in YAML insertion order, so a mode declared after a cop does not retroactively change that cop.
RuboCop reference/version: RuboCop 1.88.2 ConfigLoaderResolver#resolve_inheritance, #merge, #determine_inherit_mode, and #should_union?, plus live resolver differentials for section shadowing and insertion order.
Tests added: Six config units cover arbitrary arrays, scalar/array union and de-duplication, recursive maps, per-setting merge/override precedence, reverse multi-base resolution, section-local root shadowing, YAML mapping order, and explicit-empty AllCops arrays.
Fixture result: cargo test --all-targets passed: 93 unit, 12 AST CLI, 41 CLI integration, RuboCop-version compatibility, and the full imported tester corpus. Baseline remains 28,267 runnable fixture/regression cases + 3 upstream-pending skips and 11,262 validated corrections.
Corpus FP/FN: Fresh pinned Sidekiq checkout at a6782d6 remains exact: 2,632 matched, 0 false negatives, 0 false positives, 0 unsupported/custom.
Correction parity: Pinned Sidekiq safe and aggressive correction reruns are byte/mode exact across all 69 Ruby files.
Benchmark delta: Seven release runs after two warmups on pinned Sidekiq lib with JSON output: final current median 1.854s (1.836–1.876s); the same-turn interleaved parent 53072ed sample was 1.767s (1.761–1.775s), and RuboCop was 2.499s (2.471–2.518s). The conservative ~4.9% parent delta remains below the 10% regression budget, but fast-cop is only 1.35x faster than RuboCop. This remains far below the 50–100x goal and is not production-performance evidence.
Known residual: The broader every-option config differential matrix and large measured performance gap remain open.
Commit: This enclosing inheritance-mode commit.
```

### Every-option effective config and inspection CLI

```text
Scope: Execution-order item 3; closes the P0.5 every-registered-option differential and --show-cops/--show-docs-url gate.
Behavior changed: Configless runs load RuboCop's bundled config/default.yml instead of exposing only hand-written factory defaults. Effective per-cop config resolves AllCops, department, explicit cop, pending, DisabledByDefault/EnabledByDefault, mandatory Lint/Syntax, and absolute Exclude display semantics. --show-cops supports exact and RuboCop-style wildcard selectors; --show-docs-url emits the RuboCop base or exact cop URLs. Plain on/off/yes/no YAML scalars now retain Psych string semantics through parse and display without changing actual booleans, quoted text, comments, flow URLs, or block scalars. Compiled Include/Exclude matchers are cached per invocation so canonical bundled defaults do not regress lint performance.
RuboCop reference/version: Installed RuboCop 1.88.2 effective --show-cops output over the 606 supported cops, plus live --show-docs-url behavior; pinned Sidekiq bundle retains RuboCop 1.85.0 production behavior.
Tests added: Config scalar regression covers block/flow/quoted/comment/URL forms. Three CLI integrations cover bundled+local effective settings, mandatory Lint/Syntax under DisabledByDefault, wildcard selection, base/exact/unknown docs URLs, and help output. scripts/config_differential.sh semantically normalizes Regexp/Symbol values, restricts comparison to the 606 supported cops, records provenance, and fails on every missing/different option.
Fixture result: cargo test --all-targets passed: 94 unit, 12 AST CLI, 44 CLI integration, RuboCop-version compatibility, and the imported tester. Final tester totals: 606 files, 28,270 cases, 28,267 ran, 3 upstream-pending, 11,262 corrections validated.
Config differential: Bundled defaults, inherited department/per-cop fixture, and pinned Sidekiq real bundle each compare all 606 supported cops with 0 missing from either tool and 0 cops with any different option.
Corpus FP/FN: Fresh pinned Sidekiq a6782d6 remains exact: 2,632 matched, 0 false negatives, 0 false positives, 0 unsupported/custom.
Correction parity: Pinned Sidekiq safe and aggressive correction reruns remain byte/mode exact across all 69 Ruby files.
Benchmark delta: Initial canonical-default integration exposed a 2.013s current median versus 1.772s parent (+13.6%). Caching compiled path patterns removed the regression: seven final-source current runs after two warmups median 1.740s (1.724–1.747s), versus same-turn parent 31cc9c0 median 1.772s (1.749–1.798s) and RuboCop median 2.565s (2.545–2.616s). Current is ~1.8% faster than parent in this sample but only 1.47x faster than RuboCop; 50–100x and reproducible benchmark gates remain open.
Known residual: TargetRubyVersion matrix, NewCops/renamed/department/directive matrix, ignore-disable/unrecognized flags, generated core-default drift elimination, and large measured performance gap remain open.
Commit: Recorded by the enclosing effective-config commit.
```

### Target Ruby discovery parity

```text
Scope: Execution-order item 3; closes the P0.5 TargetRubyVersion discovery gate while leaving the syntax-version matrix open.
Behavior changed: Final target selection now follows RuboCop source precedence: RUBOCOP_TARGET_RUBY_VERSION, effective AllCops config, the first upward directory containing exactly one gemspec, .ruby-version, mise.toml, .tool-versions, Gemfile.lock before gems.locked, then 2.7. Gemspecs are parsed with Prism instead of line scanning; the first required_ruby_version= value accepts RuboCop's direct string/array and Gem::Requirement.new string/frozen-string/array shapes, evaluates RubyGems comparison operators, and selects the first known target satisfying version. Supported targets come from the active RuboCop gem's TargetRuby::KNOWN_RUBIES, preserving 1.57/1.82/1.85 bundle differences. Unknown configured/env targets fail at the CLI config boundary.
RuboCop reference/version: Installed primary sources for RuboCop 1.57.2, 1.82.1, 1.85.0, and 1.88.2 TargetRuby plus Config#bundler_lock_file_path; active known-version sets were confirmed as ending at 3.3, 4.0, 4.1, and 4.1 respectively.
Tests added: Five config units cover full source precedence, ambiguous nested gemspec directories, every supported static gemspec shape including frozen/prerelease requirements, exact version-file/lockfile patterns, Ruby-like env parsing, and active-bundle supported targets. Two CLI integrations prove env-over-config precedence through a target-sensitive syntax diagnostic and exit-2 rejection of unknown targets. Existing configless gemspec integration remains green.
Fixture result: cargo test --all-targets passed: 99 unit, 12 AST CLI, 46 CLI integration, RuboCop-version compatibility, and the imported tester. Final tester totals remain 606 files, 28,270 cases, 28,267 ran, 3 upstream-pending, and 11,262 corrections validated.
Corpus FP/FN: Fresh pinned Sidekiq a6782d6 remains exact under RuboCop 1.85.0: 2,632 matched, 0 false negatives, 0 false positives, 0 unsupported/custom.
Correction parity: Pinned Sidekiq safe and aggressive correction reruns remain byte/mode exact across all 69 Ruby files.
Review: cop-review found no changed cop files. Direct TargetRuby source comparison tightened bundle-version binding, structural Gem::Requirement matching, homogeneous frozen/direct argument handling, prerelease requirements, and Ruby String#to_f-compatible env parsing. Package-wide clippy -D warnings is not currently a usable tranche gate because the pre-existing tree emits about 2,200 warnings/errors under Rust 1.92; no unrelated cleanup was folded into this commit.
Benchmark delta: Seven release runs after two warmups on pinned Sidekiq lib with JSON output: current median 1.738s (1.731–1.749s), parent 4d6c061 median 1.751s (1.727–1.803s), RuboCop median 2.720s (2.583–3.249s). No discovery-tranche regression was observed (~0.7% faster than parent in this sample), but fast-cop is only 1.56x faster than RuboCop; the reproducible 50–100x performance gate remains open.
Cache hygiene: manual stale-cache cleanup removed 0 directories; temporary parent build artifacts were removed after benchmarking.
Known residual: The documented TargetRubyVersion syntax matrix remains open; current Prism-latest parsing has only targeted pre-3.1 hash-value-omission compatibility logic. NewCops/renamed/department/directive matrices, ignore-disable/unrecognized flags, generated core-default drift elimination, and the large measured performance gap also remain open.
Commit: Recorded by the enclosing Target Ruby discovery commit.
```

### Target Ruby syntax matrix

```text
Scope: Execution-order item 3; closes the remaining P0.5 documented TargetRubyVersion syntax matrix.
Behavior changed: The mandatory file syntax boundary now layers target-version checks over newest-Prism parsing. AST-backed compatibility covers required keyword arguments and rational/imaginary literals (2.1), quoted labels (2.2), safe navigation and squiggly heredocs (2.3), rescue directly in blocks/lambdas (2.5/2.6), endless/beginless ranges (2.6/2.7), argument forwarding and pattern matching (2.7), endless methods/rightward assignment/find patterns (3.0), hash omission/anonymous block forwarding/pin expressions (3.1), anonymous rest forwarding (3.2), and Ruby 4.0 leading-line logical continuation plus command calls in composed endless methods. Prism's class/module-body return diagnostic is suppressed because live RuboCop does not expose it as Lint/Syntax.
RuboCop reference/version: Installed whitequark/parser 3.3.12 primary parser classes for Ruby 2.0–3.4; installed RuboCop 1.88.2 live CLI differentials for Ruby 2.0–4.0; vendored Prism 1.9 parser version branches for Ruby 3.4/4.0; active RuboCop known-version lists through Ruby 4.1.
Tests added: One executable CLI matrix rejects each syntax form under its immediately preceding target and accepts it at introduction, runs baseline source under all 15 supported versions, and verifies Prism-only class-body return diagnostics stay suppressed. The matrix includes Ruby 4.0 logical and composed-endless-command parser-context changes.
Fixture result: cargo test --all-targets passed: 99 unit, 12 AST CLI, 47 CLI integration, RuboCop-version compatibility, and the full imported tester corpus. Final totals remain 606 files, 28,270 cases, 28,267 ran, 3 upstream-pending, and 11,262 corrections validated.
Corpus FP/FN: Fresh pinned Sidekiq a6782d6 remains exact under RuboCop 1.85.0: 2,632 matched, 0 false negatives, 0 false positives, 0 unsupported/custom.
Review: cop-review compared the 621-line Rust syntax boundary against RuboCop's 54-line Lint/Syntax wrapper. The raw ratio is intentionally not meaningful: upstream delegates version parsing and diagnostics to parser/Prism, while this port must emulate parser-version behavior over one newest-Prism AST. Review found the flat version-ordered AST match readable, no shared-helper opportunity, and no correction path.
Benchmark delta: Not remeasured. Valid files add one AST compatibility walk before ordinary cops; the established production benchmark remains only about 1.5x faster than RuboCop, far below the 50–100x gate.
Cache hygiene: Manual stale-cache cleanup removed 0 directories.
Known residual: NewCops/renamed/department/directive matrices, ignore-disable/unrecognized flags, generated core-default drift elimination, malformed-input/encoding corpus matrix, and the large measured performance gap remain open.
Commit: Recorded by the enclosing Target Ruby syntax-matrix commit.
```

### Directive scope and ignore-disable mode

```text
Scope: Execution-order item 3; closes P0.5 inline disable/todo/enable scope, directive-diagnostic, and --ignore-disable-comments gates.
Behavior changed: Non-inline directives now replay as an offense-specific chronological toggle. Broad and narrow scopes correctly reopen each other: disable all then enable one cop, disable a department then enable one cop, and disable one cop then enable its department all leave that cop enabled. Inline disable/todo remains same-line only; -- reason text remains outside selectors. --ignore-disable-comments bypasses final suppression while leaving CopDirectiveSyntax, MissingCopEnableDirective, and RedundantCopDisableDirective active.
RuboCop reference/version: Live RuboCop 1.88.2 differentials for all/department/cop scope transitions, inline todo, reason syntax, malformed separators, missing enable, redundant disable, and --ignore-disable-comments; pinned RuboCop 1.85.0 Sidekiq corpus remains the production gate.
Tests added: Two CLI integrations cover three overlapping broad/narrow scope transitions, reason-bearing disable, inline department todo, ignore-disable behavior, malformed directive text/message, unmatched disable, and redundant disable.
Fixture result: cargo test --all-targets passed: 99 unit, 12 AST CLI, 49 CLI integration, RuboCop-version compatibility, and the full imported tester corpus. Totals remain 606 files, 28,270 cases, 28,267 ran, 3 upstream-pending, and 11,262 corrections validated.
Corpus FP/FN: Fresh pinned Sidekiq a6782d6 remains exact under RuboCop 1.85.0: 2,632 matched, 0 false negatives, 0 false positives, 0 unsupported/custom.
Correction parity: Pinned Sidekiq safe and aggressive correction reruns are byte/mode exact across all 69 Ruby files.
Benchmark delta: Nine release runs per binary on pinned Sidekiq lib, first two treated as warmups and caches disabled for RuboCop. Current final-seven median 1.60s, parent dda2fb7 median 1.59s (~0.6% slower, below the 10% regression budget), RuboCop median 2.52s. Current remains only about 1.58x faster than RuboCop, far below the 50–100x gate.
Cache hygiene: Manual stale-cache cleanup removed 0 directories; temporary parent worktree/build removed after measurement.
Known residual: NewCops/renamed/obsolete/department enablement matrix, ignore-unrecognized handling, generated core-default drift elimination, malformed-input/encoding corpus matrix, and the large measured performance gap remain open.
Commit: Recorded by the enclosing directive-scope commit.
```

### Cop enablement and obsoletion

```text
Scope: Execution-order item 3; closes P0.5 NewCops/default/department selection and renamed/obsolete cop compatibility.
Behavior changed: NewCops accepts only enable, disable, or pending; DisabledByDefault and EnabledByDefault cannot both be true. Explicit per-cop settings override department and AllCops defaults, department settings override broad defaults, and --only remains explicit selection. Unknown configured core cop names are checked against the active RuboCop bundle's config/obsoletion.yml: warning aliases canonicalize and continue, while hard renames, removals, splits, and plugin extractions without the required loader entry fail as config errors.
RuboCop reference/version: Live RuboCop 1.88.2 differentials for NewCops/default/department precedence, conflicting defaults, invalid NewCops values, warning rename Style/PredicateName, hard rename Layout/AlignArguments, removed Lint/UselessComparison, split Style/MethodMissing, and extracted Performance cops. Pinned RuboCop 1.85.0 Sidekiq remains the production corpus contract.
Tests added: Two CLI integrations cover default-enabled, pending, disabled, EnabledByDefault, DisabledByDefault, NewCops enable/disable, explicit pending overrides, department/per-cop precedence, --only/--except, validation failures, warning aliases, hard renames, removals, splits, and extractions.
Fixture result: cargo test --all-targets passed: 99 unit, 12 AST CLI, 51 CLI integration, RuboCop-version compatibility, and the full imported tester corpus. Totals remain 606 files, 28,270 cases, 28,267 ran, 3 upstream-pending, and 11,262 corrections validated.
Corpus FP/FN: Fresh pinned Sidekiq a6782d6 remains exact under RuboCop 1.85.0: 2,632 matched, 0 false negatives, 0 false positives, 0 unsupported/custom.
Correction parity: Pinned Sidekiq safe and aggressive correction reruns are byte/mode exact across all 69 Ruby files.
Review: cop-review found no changed cop implementation to size-compare. Comparing the config path against RuboCop ConfigObsoletion exposed the missing extracted-cop rule; the final implementation now covers all upstream cop-rule categories relevant to configured names (renamed, removed, split, extracted), caches the active bundle's YAML once, and leaves parameter-obsoletion work outside this checkbox.
Benchmark delta: Nine release runs per binary on pinned Sidekiq lib, first two treated as warmups and caches disabled for RuboCop. Current final-seven median 1.595s, parent 945783e median 1.599s (~0.3% faster), RuboCop median 2.746s. Current is about 1.72x faster than RuboCop, still far below the 50–100x gate.
Cache hygiene: Manual stale-cache cleanup removed 0 directories; temporary parent worktree/build removed after measurement.
Known residual: --ignore-unrecognized-cops, generated core-default drift elimination, malformed-input/encoding corpus matrix, and the large measured performance gap remain open.
Commit: Recorded by the enclosing cop-enablement/obsoletion commit.
```

### Strict unrecognized-cop handling

```text
Scope: Execution-order item 3; closes P0.5 strict unknown cop/department validation and --ignore-unrecognized-cops.
Behavior changed: Effective configs now reject names absent from both the 606-cop core registry and loaded plugin/custom registries. --ignore-unrecognized-cops prints RuboCop's warning header plus per-name diagnostics, removes only unknown sections, and continues. Suggestions reproduce DidYouMean's Jaro-Winkler gate and Levenshtein filter. Unique bare cop keys qualify with a warning; ambiguous bare names fail with qualified choices. Valid external cops remain supported-as-external rather than being mislabeled unknown.
RuboCop reference/version: Live RuboCop 1.85.0/1.88.2 CLI differentials plus ConfigValidator#alert_about_unrecognized_cops, Registry#qualified_cop_name, NameSimilarity, and Ruby DidYouMean::SpellChecker/JaroWinkler.
Tests added: Two CLI integrations cover strict exit 2, multiple unknown names, typo suggestions, explicit and RUBOCOP_OPTS ignore mode, warning/output separation, removal from effective config, unique bare qualification, and ambiguous bare failure. The pre-existing YAML-anchor test now uses a valid cop-key anchor because live RuboCop correctly rejects a top-level shared pseudo-section.
Fixture result: cargo test --all-targets passed: 99 unit, 12 AST CLI, 53 CLI integration, RuboCop-version compatibility, and the full imported tester corpus. Totals remain 606 files, 28,270 cases, 28,267 ran, 3 upstream-pending, and 11,262 corrections validated.
Corpus FP/FN: Fresh pinned Sidekiq a6782d6 remains exact under RuboCop 1.85.0: 2,632 matched, 0 false negatives, 0 false positives, 0 unsupported/custom. The local Forem checkout lacked its worktree files, so no fresh Forem result is claimed; plugin registry validity remains executable-test covered.
Correction parity: Pinned Sidekiq safe and aggressive correction reruns are byte/mode exact across all 69 Ruby files.
Review: cop-review found no changed cop implementation. The configuration path follows upstream's validate-after-registry structure; the suggestion port reuses the existing Levenshtein helper and implements only DidYouMean's small Jaro-Winkler layer. Review caught bare-name qualification before commit.
Benchmark delta: Nine release runs per binary on pinned Sidekiq lib, first two treated as warmups and caches disabled for RuboCop. Current final-seven median 1.613s, parent 77a9805 median 1.601s (~0.75% slower, below the 10% budget), RuboCop median 2.530s. Current remains about 1.57x faster than RuboCop, far below the 50–100x gate.
Cache hygiene: Manual stale-cache cleanup removed 0 directories; temporary parent worktree/build removed after measurement.
Known residual: generated core-default drift elimination, malformed-input/encoding corpus matrix, and the large measured performance gap remain open.
Commit: Recorded by the enclosing strict-unrecognized-config commit.
```

### Pinned core-default generation

```text
Scope: Execution-order item 3; closes P0.5 generated core-default drift elimination.
Behavior changed: Default enablement and safety tables now come from structural YAML parsing of the exact locked RuboCop 1.85.0 gem. The source config is SHA-256 guarded; regeneration and --check produce formatter-stable Rust. This corrected three silently omitted pending cops containing digits or previously unmatched name shapes: Lint/UselessRuby2Keywords, Style/ArrayIntersect, and Style/ArrayIntersectWithSingleElement. Baseline counts are now 394 enabled, 158 pending, and 54 disabled; safety tables contain 53 SafeAutoCorrect:false and 80 Safe:false cops.
RuboCop reference/version: RuboCop 1.85.0 config/default.yml from scripts/parity_bundles/sidekiq.gemfile.lock, SHA-256 5db130815d99800b16b125dfc3b661faacf05a3b5d5c6fbbbe5ec776a79d9d7e.
Tests added: One integration test proves exact category counts, strict sort/uniqueness, registration of every generated name, disabled/pending disjointness, and full 606-cop enabled-count coverage. scripts/regenerate_cop_defaults.sh --check proves committed output equals the pinned source.
Fixture result: cargo test --all-targets passed: 99 unit, 12 AST CLI, 53 CLI integration, 1 generated-default integration, RuboCop-version compatibility, and the full imported tester corpus. Totals remain 606 files, 28,270 cases, 28,267 ran, 3 upstream-pending, and 11,262 corrections validated.
Corpus FP/FN: Fresh pinned Sidekiq a6782d6 remains exact under RuboCop 1.85.0: 2,632 matched, 0 false negatives, 0 false positives, 0 unsupported/custom.
Correction parity: Pinned Sidekiq safe and aggressive correction reruns are byte/mode exact across all 69 Ruby files.
Review: cop-review found no changed cop implementation. Source comparison found the old text regex accepted only alphabetic cop names; exact gem resolution, digest verification, YAML alias handling, registry coverage, and formatter-stable drift checking replace that fragile extraction.
Benchmark delta: Nine release runs per binary on pinned Sidekiq lib, first two treated as warmups and RuboCop cache disabled. Current final-seven median 1.71s, parent 80c579f median 1.70s (~0.6% slower, within noise and below the 10% budget), RuboCop median 2.55s. Current remains only about 1.49x faster than RuboCop, far below the 50–100x gate.
Cache hygiene: Manual stale-cache cleanup removed 0 directories; temporary parent worktree and 353.5 MiB build output were removed after measurement.
Known residual: P0.5 config loading is closed. The next execution-order correctness work is the malformed-input/encoding corpus matrix and remaining correction-safety gates; deterministic parallelism, caching, CI, warning cleanup, and the large performance gap remain open.
Commit: Recorded by the enclosing pinned-default generation commit.
```

### Malformed input and source-shape matrix

```text
Scope: Execution-order items 1-2; closes the remaining P0.1 malformed/source-shape corpus matrix and advances P0.2 byte-preserving correction.
Behavior changed: File ingestion reads bytes before the string-based cop boundary. Invalid UTF-8 and unknown magic encodings are fatal zero-width Lint/Syntax offenses with exit 1, not exit-2 I/O failures; autocorrect leaves those bytes untouched. UTF-8/BOM remains direct. ASCII/ASCII-8BIT, Windows-31J/Shift_JIS, and encoding_rs legacy labels decode for cops, parse through an equal-byte-length UTF-8 magic-comment shadow, map formatter byte ranges back to original source positions, and re-encode before atomic replacement. Parser encoding recognition now follows Parser::Source::Buffer exactly for BOM precedence, column-zero first/second line, shebang, and Emacs suffixes.
RuboCop reference/version: Live RuboCop 1.85.0 JSON differentials; rubocop-ast 1.50.0 ProcessedSource.from_file; parser 3.3.12 Parser::Source::Buffer encoding recognition/re-encoding.
Tests added: Two source-codec unit tests cover standard, Emacs, shebang, suffix, Vim non-parser, BOM, invalid, and unknown forms. Two CLI integrations cover exact invalid/unknown diagnostics and locations; ASCII-8BIT and Windows-31J offense byte lengths plus correction round trips; BOM, CRLF, missing final newline, tabs, heredoc, embedded document, and 2 MiB generated-file correction bytes. Existing syntax golden matrix and atomic permission/symlink test complete the required source-shape set.
Fixture result: cargo test --all-targets passed: 101 unit, 12 AST CLI, 55 CLI integration, generated-default and RuboCop-version compatibility tests, and the full imported tester corpus. Totals remain 606 files, 28,270 cases, 28,267 ran, 3 upstream-pending, and 11,262 corrections validated.
Corpus FP/FN: Fresh pinned Sidekiq a6782d6 remains exact under RuboCop 1.85.0: 2,632 matched, 0 false negatives, 0 false positives, 0 unsupported/custom.
Correction parity: Pinned Sidekiq safe and aggressive correction reruns remain byte/mode exact across all 69 Ruby files.
Review: cop-review found no changed cop algorithm. Comparison with RuboCop AST/Parser source caught and fixed over-broad magic detection: BOM overrides comments, the comment must start at column zero, only coding/encoding controls parser bytes, and -unix/-dos/-mac suffixes are stripped. The Rust boundary is longer because Ruby delegates codec discovery/transcoding/character positions to Encoding and Parser::Source::Buffer; responsibilities remain isolated in one module.
Benchmark delta: Nine release runs per binary on pinned Sidekiq lib, first two treated as warmups and RuboCop cache disabled. Current final-seven median 1.70s, parent 54b3e33 median 1.70s (no measured regression), RuboCop median 2.47s. Current remains only about 1.45x faster than RuboCop, far below the 50–100x gate.
Cache hygiene: Manual stale-cache cleanup removed 0 directories; temporary parent worktree and 353.5 MiB build output were removed after measurement.
Known residual: The broad P0.2 encoding-preservation checkbox remains open for uncommon Ruby-only ASCII-compatible codecs. P0.1 CI/parity-script hardening, correction property/fuzz coverage, parallelism, caching, warnings, and the large performance gap also remain open.
Commit: Recorded by the enclosing source-boundary commit.
```

### Byte-preserving legacy-encoded stdin

```text
Scope: P0.2 source-encoding preservation and P1.2 stdin/editor byte boundary.
Behavior changed: --stdin now reads raw bytes, uses the same declared-encoding decode/parser-shadow/offset-map pipeline as physical files, and writes corrected bytes with write_all instead of requiring UTF-8 input. ASCII-8BIT, Windows-31J, Big5, ISO-8859-1, CP949, macRoman, and macCyrillic inputs round-trip without transcoding; invalid undeclared bytes remain fatal Lint/Syntax offenses and autocorrect returns the original bytes. Parser shadows mask one byte of coding/encoding instead of replacing a short label with Prism's unsupported utf8 alias, preserving every decoded AST offset. ISO-8859-1 has an exact byte mapping instead of WHATWG Windows-1252 semantics.
RuboCop reference/version: RuboCop 1.85.0 stdin behavior and Ruby Encoding aliases. ruby-fast-cop deliberately preserves the declared bytes where RuboCop 1.85 emits UTF-8 while retaining the legacy magic label, because that upstream output can fail or change meaning on a second parse.
Tests added: Three source-codec unit regressions cover parser-shadow offsets, ISO-8859-1 C1 bytes, and exact CP949/macRoman/macCyrillic round trips. One CLI integration covers lint/correction for six legacy stdin encodings plus invalid-byte status, Lint/Syntax JSON, and no-mutation correction output.
Fixture result: cargo test --all-targets passed, including 105 library tests, 12 AST CLI tests, 57 CLI tests, and all auxiliary integration targets. Imported tester totals remain 606 files, 28,270 cases, 28,267 ran, 3 upstream-pending, and 11,262 corrections validated.
Corpus FP/FN: No cop algorithm, enablement, or corpus selection changed; existing exact corpus gates remain the acceptance baseline.
Correction parity: File correction behavior is unchanged. Supported legacy stdin correction preserves original encoded bytes; invalid input returns the input bytes unchanged.
Benchmark delta: Not measured; byte-oriented stdin adds one decode/encode boundary and no persistent I/O or cache work.
Known residual: Ruby exposes additional ASCII-compatible legacy codecs not implemented by encoding_rs; the broad P0.2 encoding checkbox remains open until those codecs are supported or rejected under a documented compatibility boundary. RuboCop's corrupting legacy-stdin transcode remains an intentional known difference.
Commit: Pending enclosing legacy-stdin boundary commit.
```

### File-boundary panic containment

```text
Scope: Remaining P0.3 internal-panic and --raise-cop-error gates.
Behavior changed: Each physical-file or stdin inspection/correction work unit now runs behind one unwind boundary. A panic becomes a concise file-scoped tool error, later files continue, and the CLI exits 2 instead of silently succeeding or terminating with Rust's panic status. A thread-local hook suppresses the default panic dump only while the panic is expected to be caught; -d forces a complete backtrace before unwind, and --raise-cop-error bypasses containment so CI/development sees the original panic. Panics outside file work retain Rust's default hook and behavior.
RuboCop reference/version: RuboCop 1.88.2 Runner, Commissioner#with_cop_error_handling, Team#handle_error, -d, and --raise-cop-error. ruby-fast-cop catches one file work unit instead of every node/cop callback to avoid adding catch_unwind to the traversal hot path.
Tests added: Two binary unit tests run a real panicking Cop through normal Prism traversal. Default policy verifies the payload/file/advice report and proves a later file operation succeeds; raise policy verifies the panic propagates. The help golden includes -d and --raise-cop-error.
Fixture result: cargo test --all-targets passed: 105 library tests, 2 binary panic-policy tests, 12 AST CLI tests, 57 CLI integrations, and all auxiliary integration targets. The same panic-policy tests also pass under cargo test --release --bin ruby-fast-cop. Imported fixture totals remain 606 files, 28,270 cases, 28,267 ran, 3 upstream-pending, and 11,262 corrections validated.
Corpus FP/FN: No cop algorithm, selection, config, or formatter output changed; existing exact corpus gates remain the acceptance baseline.
Correction parity: No correction semantics changed. A panic during correction returns a tool failure before a successful report; existing correction APIs retain their no-partial-write boundary.
Benchmark delta: Not measured. Default execution adds one catch_unwind boundary per file/stdin work unit, not per AST node or cop callback.
Known residual: Deterministic serial/parallel diagnostics and formatter-wide stdout/stderr contracts remain open in P0.3. The CLI reports the file and panic payload but cannot always identify the active cop because cops share one AST traversal.
Commit: Pending enclosing P0 diagnostics commit.
```

### Unicode formatter locations

```text
Scope: Remaining P0.3 UTF-8 byte-offset versus character/display-column gate.
Behavior changed: Location now stores RuboCop's decoded-character range length independently from edit/containment byte offsets. JSON no longer reports UTF-8 or legacy-source byte spans as location.length. Columns and lengths count Unicode scalar values, so an emoji occupies one column while a decomposed base-plus-combining-mark occupies two; legacy-encoding byte-offset remapping leaves character length unchanged.
RuboCop reference/version: Live RuboCop 1.85.0 JSON and Emacs differentials for same-line Style/StringLiterals offenses after emoji and decomposed combining text, plus Windows-31J source. Exact reference locations are emoji string 5..7/length 3, later string column 14; decomposed string 5..8/length 4, later string column 15; Windows-31J quoted character length 3.
Tests added: One CLI integration asserts all four emoji/combining JSON locations and all four Emacs columns. Existing ASCII-8BIT/Windows-31J source and byte-preserving stdin tests now assert decoded-character lengths while continuing to verify exact corrected bytes.
Fixture result: cargo test --all-targets passed: 105 library tests, 2 binary tests, 12 AST CLI tests, 58 CLI integrations, and all auxiliary integration targets. Imported fixture totals remain 606 files, 28,270 cases, 28,267 ran, 3 upstream-pending, and 11,262 corrections validated.
Corpus FP/FN: No offense selection/message/severity changed. Start/last columns were already character-based; only machine-readable range length changed from bytes to RuboCop characters.
Correction parity: Byte offsets remain separate and unchanged, so edit application and existing corpus correction parity are unaffected.
Benchmark delta: Not measured. Character length is computed once when constructing a source-backed Location; formatter rendering now reads the stored value.
Known residual: P0.3 formatter-wide stdout/stderr contracts and deterministic serial/parallel diagnostics remain open.
Commit: Pending enclosing P0 diagnostics commit.
```

### Strict corpus-parity artifact validation

```text
Scope: P0.1 parity-harness false-green boundary.
Behavior changed: Lint and correction corpus harnesses now request JSON from both tools, reject tool exit statuses above the normal offense status, parse every file/offense record strictly, verify summary offense counts, require positive target and inspected-file counts, and require files.length to equal inspected_file_count. Validated JSON is converted to the existing Emacs artifact format before count/set diffing. Empty offense sets remain valid when files were actually inspected. Count summaries now include refactor severity.
Tests added: Two parity-harness integration tests cover a valid multi-file report, an inspected zero-offense report, info severity, multiline messages, zero-file summaries, truncated JSON, malformed records, and mismatched offense totals.
Fixture result: cargo test --all-targets passed: 101 unit, 12 AST CLI, 55 CLI integration, 2 parity-harness, generated-default and RuboCop-version compatibility tests, and the full imported tester corpus. Totals remain 606 files, 28,270 cases, 28,267 ran, 3 upstream-pending, and 11,262 corrections validated.
Corpus FP/FN: Fresh pinned Sidekiq remains exact through the strict validator: 69 files inspected, 2,632 matched, 0 false negatives, 0 false positives, and 0 unsupported/custom.
Correction parity: Pinned Sidekiq safe and aggressive runs both pass strict JSON validation and remain byte/mode exact across all 69 Ruby files.
Review: cop-review found no cop/runtime change. Validation is isolated in one standard-library Ruby helper shared by lint and correction harnesses; switching the single corpus run from Emacs to JSON avoids a second expensive analysis pass while retaining established artifacts.
Benchmark delta: No product binary code changed, so runtime benchmark was not repeated. Harness performs one analysis per tool as before; JSON validation is post-run tooling only.
Cache hygiene: Parity/crash entrypoints retain seven-day stale RuboCop-cache cleanup; manual cleanup removed 0 directories during this tranche.
Known residual: P0.1 CI scheduling remains open. Product warnings, parallelism, incremental caching, correction fuzzing, uncommon encodings/stdin, and the 50–100x performance target remain open.
Commit: Recorded by the enclosing strict-parity-harness commit.
```

### Pinned corpus CI scheduling

```text
Scope: Final P0.1 CI scheduling gate plus core repository CI bootstrap.
Behavior changed: Every push/PR now gates rustfmt, generated-default drift, all-target tests, docs tests, release binary build, and exact Sidekiq parity. A nightly/manual matrix is derived from the pinned manifest and runs all nine non-heavy exact corpora in parallel; manual input adds GitLab. The shared target runner fetches the exact SHA, refuses dirty managed checkouts, installs each committed lockfile's Bundler and gem set, preserves per-target RuboCop plugin args, requires strict validated artifacts, and fails on any implemented-cop FP/FN. Artifacts upload even when a parity job fails.
Tests added: Parity-harness integration now asserts the exact regular/heavy CI matrices and proves FAIL_ON_DIFF rejects a supported-cop false negative. Manifest generation validates ten-column shape, unique names, HTTPS URLs, 40-byte SHAs, tiers, bundle/lock presence, and nonempty argument markers.
Fixture result: Full cargo test --all-targets remains green with 101 unit, 12 AST CLI, 55 CLI, 4 parity-harness, generated-default/version tests, and the 28,270-case imported tester corpus; 11,262 corrections remain validated.
Corpus FP/FN: The same run_corpus_target.sh command used by CI reproduced pinned Sidekiq exact locally: 69 files inspected, 2,632 matched, 0 false negatives, 0 false positives, 0 unsupported/custom.
Correction parity: No correction product/harness behavior changed; strict Sidekiq safe/all byte parity from the immediately preceding tranche remains the correction gate.
Review: Workflow YAML parsed successfully and actionlint 1.7.12 reported no semantic/shell-expression errors. Current official action guidance was checked: checkout v6, upload-artifact v7, and ruby/setup-ruby v1. CI permissions are read-only and jobs have timeouts.
Benchmark delta: No product binary code changed, so runtime benchmark was not repeated. Corpus jobs still execute each tool once; nightly parallelizes independent targets.
Cache hygiene: Corpus entrypoints retain seven-day stale RuboCop-cache cleanup; the managed target runner reuses pinned checkouts and locked installed gems without modifying source checkouts.
Known residual: CI has not yet accumulated hosted-run history. Clippy/zero warnings, dependency/license/security checks, fuzz/Miri/sanitizer/performance/cross-platform nightly jobs, release automation, and immutable action-SHA pinning remain open.
Commit: Recorded by the enclosing corpus-CI commit.
```

### Correction edit property and fuzz safety

```text
Scope: P0.2 correction crash/property/fuzz boundary plus the first nightly fuzz-smoke target.
Behavior changed: Product correction behavior is unchanged. The test surface now proves arbitrary valid Unicode replacements against a simple reference model, exercises malformed/out-of-bounds/non-character-boundary edit groups without panic or compatibility-wrapper corruption, and checks successful fuzz results for bounded edit accounting and offense indices. Nightly CI runs the same production correction modules under ASan for 10,000 libFuzzer executions.
RuboCop reference/version: Existing RuboCop 1.85.0 correction collation and TreeRewriter semantics remain the product contract; this tranche validates the Rust edit engine's safety invariants rather than changing parity behavior.
Tests added: Two proptest properties execute 512 cases each. The focused correction_edits libFuzzer target completed 10,000 ASan runs with 357 coverage edges, 78 retained inputs, zero crashes, and 61 MiB peak RSS. actionlint 1.7.12 accepts the nightly workflow.
Fixture result: cargo test --all-targets and cargo test --doc passed. The imported tester reports 606 files, 28,270 total cases, 28,267 run, 3 upstream-pending, and 11,262 corrections validated. Release binary build passed.
Corpus FP/FN: The CI target runner reproduced pinned Sidekiq exactness across 69 files: 2,632 matched, 0 false negatives, 0 false positives, 0 unsupported/custom.
Correction parity: Pinned Sidekiq safe and aggressive runs remain byte/mode exact across all 69 Ruby files.
Benchmark delta: Not remeasured because no product source or release dependency changed; proptest is dev-only and the fuzz package is standalone. The last measured production gap remains open.
Cache hygiene: Seven-day RuboCop-cache cleanup removed 0 stale directories. Failed whole-registry Darwin ASan builds and generated local fuzz corpus were removed, reducing target artifacts from 5.4 GiB to 2.8 GiB.
Known residual: Parser-to-cop, config, directive, scanner, and formatter fuzz targets remain open; P0.4 sanitizer/fuzzer coverage therefore remains incomplete. Compiler warnings, parallelism, lint cache, uncommon source codecs/stdin, all-fixture correction differential, and performance gates remain open.
Commit: Recorded by the enclosing correction-fuzz commit.
```

### Correction CLI parity

```text
Scope: P0.2 and execution-order item 3; RuboCop correction selection, uncorrectable-offense suppression, and correction-option validation.
Behavior changed: --disable-uncorrectable now synthesizes cop-local todo corrections before normal registry-ordered collation, reports accepted offenses as [Todo], appends end-of-line directives when safe, and surrounds heredocs, multiline interpolated strings, percent arrays, or LineLength-overflowing lines with indentation-preserving todo/enable directives. Per-cop AutoCorrect: false|disabled|contextual gates native and generated correction. -x/--fix-layout now preserves configured enablement while selecting Layout cops and applies all corrections; explicit --only still bypasses default disabled/pending gating. Conflicting -a/-A and --disable-uncorrectable without autocorrect exit 2 with RuboCop-compatible diagnostics; --safe-auto-correct is accepted as the deprecated safe-correction alias.
RuboCop reference/version: RuboCop 1.85.0 Options, Cop::AutocorrectLogic, Cop::Base#attempt_correction, and EmacsStyleFormatter, plus live CLI differential runs.
Tests added: CLI integration suite increased to 56 cases, covering safe-vs-all Layout behavior, alias enablement, exact todo output/JSON state, multiline interpolated strings, heredocs, percent arrays, LineLength fallback, AutoCorrect gating, option validation, and CRLF range boundaries.
Fixture result: cargo test --all-targets and cargo test --doc passed. The imported tester reports 28,270 total cases, 28,267 run, 3 upstream-pending, and 11,262 corrections validated. Release binary build and generated-default drift check passed.
Corpus FP/FN: Pinned Sidekiq exact gate passed across 69 files: 2,632 matched, 0 false negatives, 0 false positives, 0 unsupported/custom.
Correction parity: Pinned Sidekiq safe and aggressive correction runs are byte/mode exact across all 69 files. A live RuboCop 1.85 differential matrix is stdout/status exact for simple MethodLength todo, multiline interpolation, heredoc, percent arrays, and -x multi-cop correction output.
Review: cop-review found the 247-line Rust AST/range implementation structurally parallel to RuboCop's approximately 107-line correction path, with no actionable reuse, quality, or efficiency issue.
Benchmark delta: Seven measured interleaved release medians on pinned Sidekiq lib were unchanged at 1.72 s for current and parent, versus 2.50 s for RuboCop. No regression; current is approximately 1.45x faster, still far below the 50-100x stretch goal.
Cache hygiene: The temporary benchmark target/worktree was removed, seven-day RuboCop-cache cleanup found no stale directories, and the rebuilt Rust target cache was subsequently cleared (5.3 GiB).
Known residual: All-fixture multi-cop correction differential, uncommon Ruby-only source encodings/non-UTF-8 stdin, and the broader P0/P1 gates remain open. RuboCop 1.85 crashes on a no-final-newline multiline-literal todo edge; ruby-fast-cop deliberately preserves bytes and reports the residual offense instead of emulating that upstream crash.
Commit: Pending enclosing correction-CLI parity commit.
```

## RuboCop compatibility references

- CLI contract: <https://docs.rubocop.org/rubocop/1.85/usage/cli_reference.html>
- Formatters and public machine formats: <https://docs.rubocop.org/rubocop/latest/formatters.html>
- Config auto-generation: <https://docs.rubocop.org/rubocop/latest/usage/auto_gen_config.html>
- Plugins/custom cops: <https://docs.rubocop.org/rubocop/latest/plugins.html>
- Cache behavior: <https://docs.rubocop.org/rubocop/latest/usage/caching.html>
- Server mode: <https://docs.rubocop.org/rubocop/latest/usage/server.html>
- Editor/LSP integration: <https://docs.rubocop.org/rubocop/latest/integration_with_other_tools.html>
