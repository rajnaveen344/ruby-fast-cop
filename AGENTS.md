# AGENTS.md

Instructions for Codex when working on this project.

## Communication Mode

**Default: `/caveman ultra`.** Drop articles, filler, hedging. Abbreviate (DB/auth/config/req/res/fn/impl). Arrows for causality (X → Y). Fragments OK.

Exceptions — drop caveman temporarily: security warnings, destructive-op confirms, multi-step sequences where fragment order risks misread, user asks to clarify.

**Never cavemanize:** code, commit messages, PR descriptions, TOML fixtures, error strings.

**Off switch:** "stop caveman" / "normal mode". Subagents get explicit `/caveman ultra` in prompt.

## Recording key decisions safely

Sessions get summarized + compacted. Long chains of debugging that don't write down their _findings_ lose them. Record key decisions IMMEDIATELY when made — don't wait for end-of-task or commit time, those moments may never arrive.

**Three persistence layers, distinct purposes — never duplicate:**

| Layer                        | What goes there                                                                                  | Update trigger                                                  |
| ---------------------------- | ------------------------------------------------------------------------------------------------ | --------------------------------------------------------------- |
| **AGENTS.md** (this file)    | Project conventions, current focus, deferred edges, algorithmic insights, cross-cop config rules | Right after a non-obvious decision lands or unblocks            |
| **ARCHITECTURE.md**          | Runtime / registration / autocorrect / testing pipeline shape                                    | When that pipeline structure changes (rare)                     |
| **MEMORY.md** + memory files | User profile, recurring feedback, project-state pointers, external-system references             | When user states a preference, correction, or external resource |
| **COPS.md**                  | Cop coverage matrix + autocorrect counts (single source of truth for progress)                   | Every autocorrect-wiring commit (line 8 + table + Total)        |

**What counts as a "key decision" worth recording (ordered by priority):**

1. **Algorithmic mismatch resolved** — when our cop's algorithm diverged from RuboCop's and the fix is non-obvious (e.g. RuboCop uses _two_ different start-nodes for offense vs autocorrect; HashAlignment registers offenses under winning style but corrects with first-configured style). Record the divergence + why RuboCop does it that way, not just the patch. → "Current focus" Status line + Known deferred.
2. **Cross-cop coupling discovered** — a cop reading another's config, a fixture's pre-baked indentation, a TOML extraction quirk. → bottom of Conventions section.
3. **Prism vs RuboCop AST shape difference** — block-as-child-of-call (Prism) vs block-as-parent-of-send (RuboCop), Option vs non-Option locs, etc. → "Prism API gotchas" subsection.
4. **Tester / decode_source / applier behavior** — the hidden contract between fixtures and the cop runtime. → "Testing" or "Conventions" section.
5. **Why a deferral is or is no longer real** — when a "deferred edge case" turns out to be tractable by porting more RuboCop logic, mark closed and explain how. → "Known deferred edge cases".

**Anti-patterns** (do NOT do):

- ❌ Marking a fixture `pending = true` to make tests pass when the issue is in our cop logic. Fix the cop, do not silence the test. (Genuine RuboCop-pending fixtures are the only legitimate `pending = true`.)
- ❌ Recording the patch without the _insight_. "Fixed BlockAlignment" → useless. "BlockAlignment chain alignment requires a _second_ walk past the find_align_frame stopping point — RuboCop calls this start_for_line_node — that picks the topmost ancestor still on the same line; offense detection uses the first walk's column, autocorrect target uses the second" → reconstructable.
- ❌ Burying decisions in commit messages only. Git log lookup is fine for _what_ changed; AGENTS.md is for _why_ and _what to remember next time_. Both are needed; neither substitutes for the other.
- ❌ Letting MEMORY.md and AGENTS.md drift into duplication. AGENTS.md = project-scoped, in-repo, applies to anyone. MEMORY.md = user-scoped, persistent across sessions, applies to _this user's_ preferences and references.

**Format discipline:**

- New "Current focus" status entries: one line, dated implicitly by position, `+N corrections` if quantifiable.
- Known deferred edges: one bullet per residual with a one-clause "why" (algorithm gap / multi-pass / fixture quirk).
- Numbers must come from `cargo test --test tester 2>&1 | grep "Corrections validated"`, not memory.

## Project Overview

ruby-fast-cop = Rust port of RuboCop. Target 50-100x faster (like Ruff:Python).

**Agent config source of truth:** project agent docs and skills live in `AGENTS.md` and `.agents/`. Compatibility entrypoints may point here, but do not keep separate Claude skill copies.

**State:** 606/606 cops (396/396 enabled-by-default; 156/156 pending-by-default; 54/54 disabled-by-default). 28,265 fixture/regression cases; 28,262 green + 3 upstream-pending skipped; 11,256 corrections validated.

> **Architecture:** see [`ARCHITECTURE.md`](./ARCHITECTURE.md) for runtime shape, registration, autocorrect pipeline, testing pipeline. AGENTS.md = conventions; ARCHITECTURE.md = structure. Update ARCHITECTURE.md only when runtime/registration/autocorrect/testing shape changes.

## Current focus: Phase 1 corpus parity

Phase 0 closed (11,256 validated corrections, 28,262 fixtures green + 3 upstream-pending skipped). Now running real OSS corpora through both `rubocop` and `ruby-fast-cop` and tackling worst-divergence cops first. Tooling: `scripts/corpus_parity.sh` preserves the corpus' real RuboCop config by default, runs both tools, emits per-cop count diff sorted by `|diff|`, then calls `scripts/corpus_diff.sh` for exact offense-set diff. Count diff shows net drift only; set diff (`false_negatives.tsv`, `false_positives.tsv`, `matched.tsv`, `offense_set_summary.tsv`, `unsupported_or_custom.tsv`) is source of truth for corpus FP/FN triage; unsupported/custom RuboCop cops are separated from implemented-cop FP/FN. Artifacts in `scripts/parity_results/`. Parity and crash-sweep entrypoints automatically remove `rubocop_cache` directories stale for seven days; `scripts/clean_stale_caches.sh` is the manual/dry-run entrypoint and must never remove corpus checkouts, parity artifacts, Cargo outputs, or gem caches.

**Sidekiq corpus #1 parity re-established on the pinned production target:** checkout `a6782d60200d45eb4b98a99016f6fa2c399b293c`, RuboCop 1.85.0, `lib`: 2,632 (rubocop) vs 2,632 (fast-cop). Exact set diff: 2,632 matched, 0 rubocop-only false negatives, 0 fast-cop-only false positives. Keep `OUT_DIR=/tmp/ruby-fast-cop-sidekiq-parity scripts/corpus_parity.sh /tmp/ruby-fast-cop-corpora/sidekiq 3.2 lib scripts/parity_bundles/sidekiq.gemfile` as the acceptance gate.

**Forem corpus parity closed:** 1,915 implemented offenses matched exactly, 0 rubocop-only false negatives, 0 fast-cop-only false positives, 414 unsupported/custom RuboCop-only Rails/project cops separated. Raw implemented counts also match 1,915 vs 1,915; keep `OUT_DIR=scripts/parity_results/forem RUBOCOP_EXTRA_ARGS="--require rubocop-rspec_rails" scripts/corpus_parity.sh /tmp/ruby-fast-cop-corpora/forem 3.3 app,lib scripts/parity_bundles/forem.gemfile` as the Forem acceptance gate.

**Rails expanded corpus parity closed:** pinned `985e510db4331798e5bf43b892cef9ede7dca43f`, all 12 framework `lib` trees: 1 implemented offense matched exactly, 0 rubocop-only false negatives, 0 fast-cop-only false positives, 0 unsupported/custom RuboCop-only. Keep `OUT_DIR=scripts/parity_results/rails scripts/corpus_parity.sh /tmp/ruby-fast-cop-corpora/rails 3.3 actioncable/lib,actionmailbox/lib,actionmailer/lib,actionpack/lib,actiontext/lib,actionview/lib,activejob/lib,activemodel/lib,activerecord/lib,activestorage/lib,activesupport/lib,railties/lib scripts/parity_bundles/rails.gemfile` as the Rails acceptance gate.

**GitLab corpus parity closed (+1 correction):** pinned `c626ef78babc4ee0ae88de21eeaa48e39e84d1d9`, RuboCop 1.81.7 via `gitlab-styles`, `app,lib,config`: 0 RuboCop offenses, 0 fast-cop offenses, 0 FN, 0 FP, 0 unsupported/custom. Fresh cross-corpus reruns remain exact: Sidekiq 2,632 matched, Rails selected scope 1 matched, Forem 1,915 matched plus 414 unsupported/plugin offenses separated. Keep `OUT_DIR=scripts/parity_results/gitlab scripts/corpus_parity.sh /tmp/ruby-fast-cop-corpora/gitlab 3.2 app,lib,config scripts/parity_bundles/gitlab.gemfile` as the acceptance gate.

**Discourse corpus parity closed:** pinned `87f9d907abbb395159da6e1a780b200b03d8e6aa`, RuboCop 1.85.0 plus `rubocop-discourse` 3.18.0, `app,lib`: effective stree-compatible config reports 0 offenses for both tools, 0 FN, 0 FP, 0 unsupported/custom. Keep `OUT_DIR=scripts/parity_results/discourse scripts/corpus_parity.sh /tmp/ruby-fast-cop-corpora/discourse 3.3 app,lib scripts/parity_bundles/discourse.gemfile` as the acceptance gate.

**Sinatra corpus parity closed:** pinned `0c88089be7668326ec5ed52671732f8565a16353`, RuboCop 1.85.0, `lib`: 49 supported offenses matched exactly, 0 FN, 0 FP, 0 unsupported/custom. Keep `OUT_DIR=scripts/parity_results/sinatra scripts/corpus_parity.sh /tmp/ruby-fast-cop-corpora/sinatra 2.7 lib scripts/parity_bundles/sinatra.gemfile` as the acceptance gate.

**Jekyll corpus parity closed:** pinned `7697d249793d6c48c66a7293310a718aec01f660`, declared RuboCop 1.57.2 contract plus project plugins, `lib`: effective config reports 0 offenses for both tools, 0 FN, 0 FP, 0 unsupported/custom. Keep `OUT_DIR=scripts/parity_results/jekyll scripts/corpus_parity.sh /tmp/ruby-fast-cop-corpora/jekyll 2.7 lib scripts/parity_bundles/jekyll.gemfile` as the acceptance gate.

**Mastodon corpus parity closed:** pinned `9edbe4706a94daa2ad63ee3ec6f1241cc4dd0456`, RuboCop 1.88.2 plus six official plugins, `app,lib,config`: 0 implemented false negatives and 0 fast-cop false positives. One RuboCop `Lint/RedundantCopDisableDirective` diagnostic about unimplemented `Rails/UniqueValidationWithoutIndex` is separated as plugin-derived instead of guessed by fast-cop. Keep `OUT_DIR=scripts/parity_results/mastodon scripts/corpus_parity.sh /tmp/ruby-fast-cop-corpora/mastodon 3.3 app,lib,config scripts/parity_bundles/mastodon.gemfile` as the production Rails-app acceptance gate.

**P0 production-confidence gate:** `scripts/corpus_targets.tsv` pins Sidekiq, Rails, Forem, Discourse, Sinatra, Jekyll, and Mastodon as exact targets; GitLab remains opt-in heavy while retaining its exact gate. Every target records its parity bundle, and `scripts/corpus_crash_sweep.sh` passes that bundle to fast-cop so inherited gem/plugin config cannot silently differ from the RuboCop environment.

**P0 syntax/error boundary:** file lint and file autocorrect always surface parser failures as fatal `Lint/Syntax` offenses with exit 1, even under unrelated `--only`; `--except Lint/Syntax` is an exit-2 CLI error, and correction never runs against Prism's recovery AST. Low-level single-cop source APIs intentionally remain parser-diagnostic-free because imported RuboCop cop specs use context-invalid fragments such as top-level `yield`/`break` and incomplete heredocs.

**P0 project unsafe audit closed:** all 11 project-owned unsafe operations were avoidable and removed; `Cargo.toml` now forbids unsafe code package-wide. `UNSAFE.md` is the inventory and proof-obligation record. Dependency-level Miri/sanitizer/fuzz validation remains open.

**P0 correction failure boundary:** production autocorrect validates every edit range and UTF-8 boundary before slicing, reports repeated-source cycles and the 200-pass cap as tool errors, and performs no file write on failure. Checked source APIs expose these failures; compatibility tuple APIs preserve input instead of panicking. Representative repeat-run idempotence is covered, but universal idempotence is not a RuboCop contract because cops such as Style/UnlessElse intentionally expose nested corrections only on a fresh invocation.

**Phase 1 algorithmic insights to keep:**

- **Prism wrappers should be traversed, not copied or lifetime-cast** (`src/cops/lint/useless_or.rs`, `src/cops/lint/number_conversion.rs`, `src/cops/lint/duplicate_branch.rs`, `src/cops/style/min_max_comparison.rs`) — a borrowed node can return source offsets, accessor-produced owned wrappers, or recurse immediately; none require `ptr::read`. Visitor callback lifetimes need not equal `CheckContext`'s source lifetime: make processing methods accept method-local `'_` nodes and keep `Branch<'pr>` local. Any source slice returned from a helper must borrow from the source parameter, never from the unrelated Prism node lifetime. Package-wide `unsafe_code = "forbid"` makes these ownership rules compile-time invariants.
- **Prism diagnostics need RuboCop parser normalization at the file boundary** (`src/cops/lint/syntax.rs`, `src/lib.rs`, `src/main.rs`) — RuboCop always injects `Lint/Syntax`, but its parser frontend suppresses Prism recovery diagnostics ending in `, ignoring it` and chooses one of colocated EOF diagnostics: concrete `)` errors win, while generic top-level recovery wins over `]`/`}` closers. Sort normalized diagnostics by source range, preserve parser multiline/empty ranges for formatter JSON, and stop autocorrection before visiting the recovery AST. Do not put this gate in `cops::run_cops_with_peers`: imported unit fixtures deliberately lint snippets that are invalid only outside the original spec's method/block context.
- **CLI cop selection must happen before lint/autocorrect** (`src/main.rs`, `src/lib.rs`, `src/cops/registry.rs`) — `--only`/`--except` cannot be implemented as a final offense filter: autocorrect would still mutate files for excluded cops, and `Lint/RedundantCopDisableDirective` would see the wrong peer set. Fix: build the selected cop vector up front, run file checks with that vector, and when Redundant is selected rebuild only selected non-Redundant peers. `--only` is explicit selection and bypasses default pending/disabled gating while still passing config into the factory.
- **Safe autocorrect filters corrections, not offenses** (`src/lib.rs`, `src/config.rs`, `src/correction.rs`, `src/main.rs`) — RuboCop `-a` must still report unsafe offenses as `correctable` and exit 1; it only withholds their edits. `-A` accepts every correction. Effective per-cop `SafeAutoCorrect` overrides the generated RuboCop 1.85 unsafe table. Formatter status cannot be inferred from final residual offenses or edit count: retain the original offense and mark it corrected only when its whole correction group is accepted. File replacement uses a same-directory temp + permission-preserving rename, resolving symlink referents first so a correction cannot truncate a file or replace the link.
- **Correction failure is a tool error, not a best-effort edit** (`src/correction.rs`, `src/lib.rs`) — never clamp a cop's byte offsets: out-of-range or non-UTF-8-boundary edits must fail before slicing, and repeated source states / the 200-pass cap must surface nonzero instead of silently writing a cycling state. Validate all groups before accepting edits, finish the in-memory run before atomic replacement, and keep checked source APIs for callers that need the error. Intra-group overlaps remain ordered RuboCop-compatible operations: existing HeredocArgumentClosingParenthesis and SoleNestedConditional corrections deliberately emit them, while conflicts between offense groups stay atomic/deferred.
- **Configless CLI still needs target-Ruby discovery** (`src/main.rs`, `src/config.rs`) — falling back directly to `Config::default()` when no `.rubocop.yml` exists bypasses `.tool-versions`, `.ruby-version`, `Gemfile.lock`, and gemspec inference. Sidekiq requires Ruby >=3.2 in its gemspec; analyzing as the hardcoded 2.7 default created 25 fake `Lint/Syntax` diagnostics and inverted five `Style/MutableConstant` regexp/interpolated-string results. Fix: the no-config CLI path calls `Config::load(cwd)`, which performs the same upward target provenance search as config-backed runs.
- **Config scalar Include/Exclude matters for inherited real configs** (`src/config.rs`) — RuboCop accepts both a string and an array for `AllCops` and per-cop `Include`/`Exclude`; our per-cop parser accepted only sequences, silently ignoring single-string excludes/includes from local or inherited configs. Fix: normalize YAML scalar-or-sequence for both global and per-cop path lists.
- **Config loader core parity is real-config by default** (`src/config.rs`) — RuboCop always evaluates `.rubocop.yml` through ERB in the config file's directory, expands globbed `inherit_from`, treats `plugins`/`require` as loader extension keys rather than cop configs, uses `config/default.yml` AllCops Include/Exclude when user config omits those arrays, rewrites `Include` paths inherited from `.rubocop*` files to be relative to the derived config, and supports remote `http(s)` inherited configs with 24h cache + URL-relative nested inheritance. The port mirrors those rules for local files/gems/remotes; executable custom/plugin cops remain intentionally unsupported/separated.
- **Agent-script smoke corpus exactness** (`src/cops/style/string_literals_in_interpolation.rs`, `src/cops/style/multiline_block_chain.rs`, `src/cops/layout/space_around_operators.rs`, `src/cops/style/guard_clause.rs`, `src/helpers/abc_size.rs`) — the in-repo `.agents` Ruby scripts are a small fallback corpus when network blocks Rails/Discourse clones. Exact parity required five RuboCop semantics: StringLiteralsInInterpolation must not autocorrect/flag double-quoted strings whose escapes would change under single quotes (`"\n"`); MultilineBlockChain checks whether the receiver _block_ spans lines, not whether the whole receiver chain is split across lines; SpaceAroundOperators must use `node.name()` to skip `[]` calls because Prism `message_loc` may cover the bracket expression; GuardClause must not treat the last statement before an implicit method `rescue`/`ensure` as the method-ending body; Metrics/AbcSize counts `rescue => e` as an assignment but does not count `super` as a branch. `.agents` parity is exact: 182 matched, 0 FP, 0 FN.
- **Discourse corpus crash guards** (`src/cops/style/safe_navigation.rs`, `src/cops/style/string_literals_in_interpolation.rs`) — real corpus code surfaced two Prism/RuboCop token-shape gaps before parity diffing: `defined?(Const)` in the RHS of an `&&` guard is a `DefinedNode`, so SafeNavigation's clone/unwrap path must duplicate it instead of panicking; quoted strings inside heredoc interpolation can expose quote-only `StringNode` locations, while RuboCop's token path ignores those, so StringLiteralsInInterpolation must skip source spans shorter than a full quoted literal before converting.
- **Discourse parser-parent/block parity** (`src/cops/style/redundant_parentheses.rs`, `src/cops/style/invertible_unless_condition.rs`, `src/cops/style/redundant_begin.rs`) — RedundantParentheses cannot classify every parenthesized Prism `CallNode` directly: RuboCop first gates assignment/comparison/logical messages by the parentheses node's parser parent, then drills unary sends until the resolved base (`!!success` is acceptable when `success` is a local, but offensive when it is an implicit send). Prism keeps attached blocks and both ordinary/safe-navigation sends inside `CallNode`; rubocop-ast exposes blocks separately and InvertibleUnlessCondition dispatches only `send`, not `csend`, so reject block-bearing and `&.` calls. Conversely, explicit `begin` used as a call argument is a direct Prism `BeginNode` child but has a RuboCop `send` parent and is allowable; record direct call-child begin offsets during traversal.
- **Sinatra guard/method-definition ancestry parity** (`src/helpers/guard_clause.rs`, `src/cops/lint/useless_ruby2_keywords.rs`) — rubocop-ast's shared `guard_clause?` matcher accepts only bare `raise`/`fail`, `return`, `break`, and `next`; Ruby `throw` is not a guard terminator, so neither Layout/EmptyLineAfterGuardClause nor Style/GuardClause may classify it as one. Lint/UselessRuby2Keywords resolves a symbol by scanning direct `def`/`define_method` children of each AST ancestor; in Prism, the matching unit is each `StatementsNode`, including singleton-class bodies. Store name/argument-validity summaries per statements frame instead of raw Prism wrappers: this preserves nearest-ancestor lookup and removes two `ptr::read` lifetime extensions.
- **Jekyll old-RuboCop compatibility is behavior-versioned** (`src/config.rs`, `src/cops/lint/ambiguous_range.rs`, `src/cops/style/safe_navigation.rs`, `src/cops/style/redundant_line_continuation.rs`, `src/cops/style/redundant_parentheses.rs`) — the active bundle version is semantic input, not metadata. RuboCop began checking operator range boundaries in 1.76.2, expanded SafeNavigation AND-clause collection in 1.67.0, scoped RedundantLineContinuation's method/argument token suppression to the current line in 1.70.0, and expanded nested logical RedundantParentheses in 1.58.0. Gate at those exact releases so declared 1.57 projects and 1.85 fixtures both retain upstream behavior.
- **Renamed cop directives are version-sensitive, unlike config lookup** (`src/config.rs`, `src/lib.rs`) — pre-1.76 RuboCop registers `Naming/PredicateName`, so its directives must suppress the port's canonical `Naming/PredicatePrefix`; from 1.76 onward RuboCop registers `PredicatePrefix` and a stale `PredicateName` inline directive does not suppress it (Forem relies on this). Reuse the config canonicalizer only when the active bundle predates the rename.
- **String-token scans must respect parsed literal ranges** (`src/cops/style/line_end_concatenation.rs`, `src/cops/style/string_literals.rs`) — JavaScript `+` at line ends inside a heredoc is string content, not Ruby concatenation; collect Prism leaf string ranges before raw scanning while leaving `#{...}` Ruby expressions eligible. For double-quote style, RuboCop's `\\[^'\\]` source check overlaps escape pairs: in `'\\s+'`, the second slash still pairs with `s`, so converting quote style is intentionally suppressed.
- **Rails expanded-scope InterpolationCheck crash guard** (`src/cops/lint/interpolation_check.rs`) — RuboCop's `/(?<!\\)#\{.*\}/` prefilter rejects a lone `#{` inside a single-quoted string such as `dependency.include?('#{')`. The port's brace scan entered interpolation mode and built an inverted slice when no closing brace existed. Require the scan to return to depth zero before slicing or reparsing; unmatched markers are ordinary single-quoted content, not offenses.
- **Rails expanded-scope layout calls use CheckAssignment semantics** (`src/cops/layout/indentation_width.rs`, `src/cops/layout/else_alignment.rs`) — RuboCop's shared `CheckAssignment#on_send` passes the last argument of every send to layout assignment handling, not only `foo=` setters. Prism represents `@buffer << if ... end` as a `CallNode` whose last argument is the `IfNode`; with `EndAlignment: variable`, both body indentation and `else` align from the call receiver. Process every call's last argument, then mark the conditional handled so ordinary visitor dispatch cannot report it again from the `if` keyword column.
- **Mastodon plugin defaults + Prism parent inversions** (`src/config.rs`, `src/cops/style/arguments_forwarding.rs`, `src/cops/layout/multiline_operation_indentation.rs`) — official extension `config/default.yml` must merge before project config with bundled-default provenance; otherwise plugin-provided core cop exclusions/options disappear. Loading a plugin config from its gem directory synthesizes a fallback TargetRubyVersion for that gem, which must be cleared before merge so it cannot overwrite project discovery. Parser/RuboCop parents calls with attached blocks while Prism stores the block as a `CallNode` child, so ArgumentsForwarding must count attached real blocks for Ruby <3.4. Prism modifier `if` and ternary both lack an `end`, so ternary detection must inspect the actual `?` token; postfix `if`/`unless` predicates still provide keyword alignment context.
- **Mastodon value/scope parity tranche** (`src/cops/style/file_open.rs`, `src/cops/style/fetch_env_var.rs`, `src/cops/style/multiple_comparison.rs`, `src/cops/naming/memoized_instance_variable_name.rs`, `src/cops/style/missing_respond_to_missing.rs`, `scripts/corpus_diff.sh`) — explicit `return File.open` is a value-used escape, ENV on either side of a comparison is flag-like, MultipleComparison roots only through directly nested OR nodes (a `begin` breaks ownership), modifier-wrapped `@ivar ||=` is not the method body's direct last node, and `class << self` is its own MissingRespondToMissing definition scope. A supported directive cop diagnosing an unsupported plugin cop is plugin-derived in exact-set accounting; fast-cop must not claim the external disable redundant without executing that cop.
- **GitLab StringLiterals regexp fragments** (`src/cops/style/string_literals.rs`) — Prism exposes quote-only `StringNode` fragments for literal `"` pieces inside interpolated regexps such as `/"#{key}"/`; these are not Ruby string literals and cannot be converted by removing first/last quote bytes. Skip any StringNode source span shorter than a complete two-quote literal before quote-style detection/correction.
- **Corpus parity artifacts must record provenance and command failures** (`scripts/corpus_parity.sh`) — exact-set diffs are only useful if tied to the compared binaries. The script writes `scripts/parity_results/metadata.txt` with corpus/subdir/TargetRubyVersion, fast-cop version + git SHA, RuboCop `bundle exec rubocop -V`, RuboCop Gemfile, RuboCop repo SHA when available, and writable RuboCop cache root; fast-cop is invoked with explicit `-f emacs` so formatter changes do not accidentally break diff input. Do not suppress RuboCop stderr: missing `inherit_gem` deps or unwritable RuboCop server cache can otherwise produce empty output and a false 0/0 "exact" result.
- **Parity cache cleanup is narrow and age-based** (`scripts/clean_stale_caches.sh`) — corpus runs prune only directories named `rubocop_cache` whose directory and contained files are at least seven days old. Corpus checkouts, exact-diff artifacts, Cargo outputs, and shared gem caches are expensive/reproducibility-critical and remain out of scope. Use `STALE_CACHE_DAYS`, `--days`, and `--dry-run` for explicit maintenance instead of broad `/tmp` deletion.
- **Corpus exact diff rejects malformed empty-path diagnostics** (`scripts/corpus_diff.sh`) — emacs-format lines like `:102:13: C: ...` come from a cop emitting `Offense::new(..., "")`; they are invalid artifacts, not inspectable source FP/FN rows. Fix the cop filename first, and keep the diff normalizer dropping empty paths so one bad cop cannot pollute corpus counts.
- **Forem keyword/trailing-comma corpus parity** (`src/cops/layout/space_around_keyword.rs`, `src/cops/style/trailing_comma_in_arguments.rs`, `src/helpers/trailing_comma.rs`) — `Layout/SpaceAroundKeyword` must only treat Prism `message_loc == "not"` as keyword syntax when there is no call operator; Rails/ActiveRecord `.where.not(...)` is a normal method call. `Style/TrailingCommaInArguments` has two RuboCop item models: trailing-comma scanning/autocorrect uses original `node.arguments`, but `comma` style same-line gating promotes only multiline braceless keyword hashes to pair elements. Thus single-line keyword hash args like `new(owner, a: 1, b: 2,)` keep their comma, multiline braceless kwarg groups with same-line pairs lose it, and direct call arguments report on the call's last source line instead of drilling into nested args.
- **Forem AmbiguousOperator follows parser diagnostics** (`src/cops/lint/ambiguous_operator.rs`) — RuboCop only reports parser `:ambiguous_prefix` diagnostics for command-style method args. Do not infer every parenless `CallNode` with a signed numeric first arg as ambiguous: binary/operator calls (`score < -1`, `ttl == -1`) and setter calls (`self.score = -3`) are ordinary operator/assignment contexts and must be skipped. Walk with `ast::walk` and use `NodeExt::operator_call_with_args()` before checking splat, block-pass, keyword-splat, or signed numeric prefixes; keep only setter-name syntax as a local gap until AstPath exposes setter-call role.
- **Forem Syntax Ruby-version diagnostics** (`src/cops/lint/syntax.rs`) — Prism parses Ruby 3.1 hash value omission (`key:`) regardless of configured `TargetRubyVersion`, but RuboCop with parser target 3.0 reports `Lint/Syntax` parser diagnostics. Use `ast::walk` over hash/keyword-hash elements: once any direct pair is value-omission, mirror parser cascade by reporting each pair's following parser token (Forem: four `tCOMMA`s) and add the trailing `$end` only when later method definitions make parser recovery leave the class/method unclosed. RuboCop emacs columns are 1-based and corpus diff normalizes them; fast-cop locations stay 0-based.
- **Forem Rails loader ActiveSupport flag** (`src/config.rs`, `src/cops/layout/heredoc_indentation.rs`) — RuboCop extension defaults matter even when plugin cops stay unsupported: `require: rubocop-rails` loads rubocop-rails `config/default.yml`, which sets `AllCops/ActiveSupportExtensionsEnabled: true`. Without mirroring that loader side effect, `Layout/HeredocIndentation` misses `<<-SQL.squish` Rails heredocs. Fix: parse `require`/`plugins` as loader keys, seed ActiveSupport true for `rubocop-rails` unless explicit AllCops overrides it, and let HeredocIndentation read `cfg.all_cops`.
- **Bundled-default setting provenance + generic array inheritance** (`src/config.rs`, `src/cops/lint/redundant_safe_navigation.rs`, `src/cops/layout/line_length.rs`) — loading RuboCop `config/default.yml` into `CopConfig.raw` must not make default keys look project-configured: Rails extends default `Lint/RedundantSafeNavigation/AllowedMethods` only when the project did not set that key. Track user/inherited setting keys separately and clear provenance on bundled defaults. `inherit_mode: merge` applies to arbitrary array settings such as `AllowedPatterns`, not only Include/Exclude; preserving those arrays removes the GitLab LineLength directive special case while still flagging Forem lines whose code before the directive exceeds `Max`.
- **Forem PredicateMethod receiver `not` calls** (`src/cops/naming/predicate_method.rs`) — Prism exposes both keyword `not expr` and Rails receiver chains like `Profile.where.not(...)` as `CallNode` name `not`. Treating every `not` call as boolean turns data-query methods into predicate FPs. Fix: classify `not` as boolean only when `CallNode.receiver()` is absent; receiver `.not` remains conservative acceptable unknown.
- **Forem RedundantSelf scope replay** (`src/cops/style/redundant_self.rs`) — RuboCop's local-variable shadowing for `self.foo` is order-sensitive across sibling blocks and pattern pins: write calls like `self.foo ||= ...` create later local-like names, earlier block locals can affect later sibling blocks, but pinned pattern variables only count when Prism exposes a real `PinnedVariableNode`, not a raw `^foo` text scan. Fix: track scope names in visit order, propagate prior block locals to later siblings, and collect pinned names through `ast::walk`.
- **Forem ShadowedException constant resolution + ordering** (`src/cops/lint/shadowed_exception.rs`) — RuboCop evaluates rescue constants with `Kernel.const_get(exception.source)`, so `Psych::Exception` is unknown/not top-level `Exception`, while `Timeout::Error` and `Net::*Timeout` are real class constants. Ruby `Class#<=>` sorts subclasses before superclasses (`Timeout::Error <=> StandardError` is sorted), so cross-rescue order must use subclass-before-ancestor semantics; same-rescue mixed levels still flag. This made ShadowedException exact on Forem (4 matched, 0 FP, 0 FN).
- **Forem RedundantArgument no-config Methods defaults** (`src/cops/style/redundant_argument.rs`) — enabling the cop without a `Methods` table still uses RuboCop default.yml (`split: " "`, `join: ""`, `sum: 0`, etc.). An empty fallback missed Forem `split(" ")` FNs; fix: seed default methods only when config omits `Methods`, while explicit fixture/user `Methods` still replaces the table.
- **Forem StringConcatenation plain-string trigger** (`src/cops/style/string_concatenation.rs`) — RuboCop triggers on `send str_type? :+ _` / `send _ :+ str_type?`, where `str_type?` is plain `StringNode`; interpolated strings (`dstr`) can be correction parts after a plain string triggered the chain but do not trigger by themselves. Treating `dstr` as a trigger produced Forem FPs on Rails SQL/slug interpolation.
- **Forem CharacterLiteral ignores parsed string/heredoc ranges** (`src/cops/style/character_literal.rs`) — RuboCop checks parser character-literal nodes, not raw `?` bytes in heredoc/string content. Forem embedded JS ternaries and SQL placeholders inside heredocs looked like `?x`/`? ` to the scanner. Fix: collect Prism string/heredoc/xstring and regexp ranges as ignored spans, but keep real short `?x` string nodes checkable.
- **Forem RedundantParentheses method/logical grouping** (`src/cops/style/redundant_parentheses.rs`) — RuboCop does not treat every parenthesized `CallNode` as a redundant method call. `check_send` only flags calls with no args, real call parentheses, square-bracket sends, or singular parenthesized parent contexts; operator-call grouping with nontrivial call operands must often stay (`(current_migration_number(dirname) + 1)`, `(last_email_sent - 18.hours)`). Logical `&&`/`||` grouping used as a method/operator-call argument (`fragments << (record.id.presence || "new")`) is also accepted because RuboCop's logical-expression branch skips allowed parent send contexts.
- **Layout/ClassStructure default config is intentionally small** (`src/cops/layout/class_structure.rs`) — RuboCop v1.85 default.yml has `ExpectedOrder: module_inclusion, constants, public_class_methods, initializer, public_methods, protected_methods, private_methods` and default `Categories` only maps `module_inclusion` to `include/prepend/extend`. Do not infer the larger fixture config (`attribute_macros`, `delegate`, `macros`, protected/private variants) as the runtime default; that over-flags real apps like Forem by classifying attr/delegate/validation macros that RuboCop leaves unordered unless the user explicitly configures them.
- **Rails exact parity tranche** (`src/cops/layout/indentation_width.rs`, `src/cops/lint/duplicate_require.rs`, `src/cops/lint/redundant_cop_disable_directive.rs`, `src/cops/style/keyword_arguments_merging.rs`, `src/cops/layout/space_around_operators.rs`, `src/cops/lint/duplicate_methods.rs`, `src/cops/layout/end_alignment.rs`) — Rails drift was real RuboCop semantics, not fixture churn. IndentationWidth must route Prism `*OrWrite`/`*AndWrite` RHS conditionals through assignment handling; DuplicateRequire is per immediate `StatementsNode`, not global per file; trailing inline `rubocop:disable` ranges are same-line only for Redundant; KeywordArgumentsMerging skips `merge(yield)` because `**yield` is not a valid equivalent; `||=`/`&&=` writes use assignment spacing alignment, not generic operator alignment; DuplicateMethods suppresses method aliases across rescue/ensure branch boundaries but still flags duplicates inside the same branch; EndAlignment variable style treats real operator-method/call/case argument contexts as start-of-line aligned, but logical `||`/`&&` before `if` falls back to keyword alignment. Rails exact-set clean: 1 matched, 0 FP, 0 FN.
- **DuplicateMethods rescue ownership differs by AST** (`src/cops/lint/duplicate_methods.rs`) — RuboCop parser's `rescue`/`ensure` ancestor owns both protected statements and handler/ensure statements, while Prism's `BeginNode` owns protected statements and exposes separate `RescueNode`/`EnsureNode` children. Track the effective scope while manually visiting all `BeginNode` branches; never infer branch ownership from an intervening `rescue` source line, because unrelated method-level rescues can occur between genuine duplicate definitions.
- **Rails/GitLab real-config default provenance** (`src/config.rs`, `src/cops/style/safe_navigation.rs`) — bundled RuboCop `config/default.yml` is default provenance, not user config: `AllCops/DisabledByDefault` must override default `Enabled: true`, while version-specific default pending cops still obey `AllCops/NewCops`. Path matching may canonicalize only absolute exclude patterns (`/tmp` vs `/private/tmp` TODO roots); canonicalizing relative `**/tmp/**/*` would wrongly exclude symlinked project files. SafeNavigation clone/unwrap paths must return `None` for unsupported RHS AST nodes instead of synthesizing nil/panicking, so real Rails keyword-hash/assignment guards are skipped like RuboCop.
- **GitLab RuboCop 1.81 token/layout tranche** (`src/cops/style/semicolon.rs`, `src/cops/lint/return_in_void_context.rs`, `src/cops/style/redundant_conditional.rs`, `src/cops/lint/unreachable_loop.rs`, `src/cops/layout/first_array_element_indentation.rs`, `src/cops/layout/first_hash_element_indentation.rs`, `src/cops/layout/rescue_ensure_alignment.rs`, `src/cops/layout/space_before_semicolon.rs`, `src/cops/layout/empty_comment.rs`, `src/cops/layout/leading_comment_space.rs`, `src/cops/style/character_literal.rs`) — GitLab shows where raw scanners and Prism parent context overreach: Semicolon accepts one-line class/module definitions even with trailing comments; ReturnInVoidContext must not treat `==`/comparison operators as setters; RedundantConditional only runs for comparison predicates; UnreachableLoop should not treat `begin/rescue` loop bodies as unconditional first-iteration exits; parent hash-key indentation must not leak through lambda/block bodies; RescueEnsureAlignment with BeginEndAlignment `start_of_line` aligns block rescues to the block source start, not the `do` line; punctuation/comment cops must skip string/regexp/comment token content; CharacterLiteral must not read `$?` as a `?` character literal.
- **GitLab directive/token exact-set tranche** (`src/lib.rs`, `src/cops/lint/missing_cop_enable_directive.rs`, `src/cops/layout/hash_alignment.rs`, `src/cops/layout/closing_heredoc_indentation.rs`, `src/cops/layout/space_before_comma.rs`, `src/cops/lint/ambiguous_operator_precedence.rs`, `src/cops/lint/safe_navigation_consistency.rs`, `src/cops/style/redundant_parentheses.rs`) — GitLab exact-set FPs exposed conservative skip rules RuboCop gets from parser/config context: MissingCopEnable ignores unsupported/custom cops, RedundantCopDisable cannot prove disabled peer cops redundant when fast-cop lacks equivalent peer offenses, HashAlignment should not inspect multiline lambda keys as ordinary key columns, fixed ArgumentAlignment suppresses inline explicit last-arg hashes, chained heredoc closers may align with the receiver line, raw punctuation scans must skip heredoc bodies, AmbiguousOperatorPrecedence skips interpolation and source-grouped operators, SafeNavigationConsistency's nil methods come from runtime `nil.methods`, and RedundantParentheses accepts shorthand-assignment grouping.
- **GitLab real-config bootstrap** (`src/config.rs`, `src/cops/lint/redundant_cop_disable_directive.rs`, `src/cops/lint/missing_cop_enable_directive.rs`, `src/cops/style/word_array.rs`, `src/cops/style/endless_method.rs`) — GitLab pins RuboCop 1.81.7 through `gitlab-styles`, so corpus parity must seed active-bundle `rubocop/config/default.yml`, honor `Enabled: pending`, strip YAML `!ruby/regexp` tags, and scan local/gem `rubocop/cop` dirs so directive cops treat project/plugin cops as known unsupported rather than redundant. Directive parsing must stop before `-- reason` prose. Under GitLab/RuboCop 1.81, `Style/WordArray` percent mode accepts interpolated `%W[...]` elements while still flagging escaped-space `%w`; `Style/EndlessMethod: disallow` does not flag single-line endless defs, so version-gate that behavior while keeping v1.85 fixtures intact.
- **GitLab RuboCop 1.81 all-hash arrays** (`src/cops/style/hash_as_last_array_item.rs`) — RuboCop 1.81.7 skips arrays where every item is a hash regardless of `EnforcedStyle`; RuboCop 1.85 changed to style-aware skipping plus previous-hash suppression. GitLab runs 1.81.7, so version-gate the legacy all-hash skip with `cfg.rubocop_version_at_most(1, 81)` while preserving v1.85 fixture behavior.
- **GitLab UselessMethodDefinition super blocks** (`src/cops/lint/useless_method_definition.rs`) — RuboCop parser sees `super do ... end` / `super(foo) do ... end` as a block node, not a bare delegating `super`/`zsuper`, so `Lint/UselessMethodDefinition` does not flag those methods. Prism keeps the block on `SuperNode` / `ForwardingSuperNode`; skip nodes with `block().is_some()` before delegating checks.
- **GitLab LineLength inherited rubocop directive pattern** (`src/cops/layout/line_length.rs`) — `gitlab-styles` seeds `Layout/LineLength: AllowedPatterns: ['\s#\srubocop']`, then GitLab appends project-local patterns with global `inherit_mode: merge`. If the generic config layer hides that inherited custom array value, long lines ending in any RuboCop directive become false positives even when the pre-directive code is over `Max`; LineLength keeps a cop-local default-`Max` compat path so directive comments still match RuboCop 1.81 behavior.
- **GitLab NumericPredicate safe-nav sends** (`src/cops/style/numeric_predicate.rs`) — RuboCop 1.81 `Style/NumericPredicate` runs on parser `send`, not `csend`, so `index&.positive?` / `status&.zero?` are ignored even when `EnforcedStyle: comparison`; Prism exposes both as `CallNode`, so skip nodes whose `call_operator_loc()` is `&.`.
- **GitLab FileName anonymous class constants** (`src/cops/naming/file_name.rs`) — RuboCop `Naming/FileName` treats `Const = Class.new(...)`, `Module.new`, and `Struct.new` as matching definitions for the file basename. The port only recognized `Struct.new`, creating FPs for GitLab anonymous exception/helper classes.
- **GitLab ActiveSupport global config + Style/Next enumerator dispatch** (`src/cops/lint/useless_access_modifier.rs`, `src/cops/style/next.rs`) — `AllCops/ActiveSupportExtensionsEnabled` is global runtime state, not a synthetic per-cop option; `Lint/UselessAccessModifier` must read it from `Config::all_cops` so `included do` creates an independent visibility scope. `Style/Next` dispatches through `rubocop-ast`'s `enumerator_method?`, whose fixed list is intentionally narrower than `Enumerable` (`flat_map`, `sum`, `sort_by`, etc. are excluded) plus any method beginning `each_`; mirror that predicate rather than growing a plausible enumerable list.
- **GitLab version/config boundaries for parentheses and block rescue alignment** (`src/cops/style/redundant_parentheses.rs`, `src/cops/layout/rescue_ensure_alignment.rs`) — RuboCop 1.81 accepts a parenthesized semantic `&&`/`||` whenever it has a parent, while v1.85 flags redundant same-precedence nesting; gate the legacy allowance by active RuboCop version. `RescueEnsureAlignment` must honor inherited `Layout/BeginEndAlignment: start_of_line` for the whole block source when the peer cop or its style is explicitly enabled (GitLab explicitly enables the cop but inherits the style), while imported isolated cop specs omit that peer config and align multiline calls to the selector/`do` line.
- **GitLab directive parsing + plugin departments** (`src/cops/lint/redundant_cop_disable_directive.rs`, `src/cops/naming/inclusive_language.rs`) — RuboCop does not treat malformed disable comments like `rubocop: disable`, `Metrics/`, or `Graphql::AccessLevelEnum` as valid cop directives, so Redundant must ignore them instead of flagging unknown cops. External/plugin departments such as Rails/Performance/GraphQL cannot be proven redundant by fast-cop and should be skipped by dept/prefix. GitLab's YAML `!ruby/regexp /.../` config normalizes to slash-delimited strings; InclusiveLanguage must strip the delimiters before compiling peer regexes.
- **GitLab IfUnlessModifier nested conditionals** (`src/cops/style/if_unless_modifier.rs`) — RuboCop's `nested_conditional?` does a shallow branch walk and skips block-to-modifier rewrites when the body already contains an `if`/`unless` modifier or ternary; otherwise GitLab return/raise bodies become invalid double-modifier FPs. RuboCop also treats `defined? receiver.call` as unsafe-to-modifier and applies `Layout/LineLength` `AllowedPatterns` before flagging long existing modifiers.
- **GitLab CommentIndentation parser comments** (`src/cops/layout/comment_indentation.rs`) — RuboCop uses parser comments, so regexp/string interpolation lines starting with `#{...}` are not own-line comments even though a raw scanner sees `#`. Its less-indented following-line check also treats `end` as a keyword boundary, not any identifier beginning with `end`, so `end_date`, `endpoint_id`, and similar GitLab locals/calls must not suppress comment indentation.
- **GitLab DuplicateMethods ActiveSupport/Forwardable drift** (`src/cops/lint/duplicate_methods.rs`) — RuboCop's ActiveSupport `class_methods do` helper gives inner defs a synthetic `ClassMethods` module scope for duplicate detection, so they do not collide with either instance defs or explicit `def self.foo` on the enclosing module/class. RuboCop 1.81 also does not restrict on Forwardable `def_delegator(s)` sends, while newer imported fixtures expect those calls, so gate Forwardable duplicate checks by RuboCop version.
- **GitLab SpaceAroundOperators alignment comments** (`src/cops/layout/space_around_operators.rs`) — RuboCop's `PrecedingFollowingAlignment` skips own-line comments when searching adjacent aligned tokens; comments between aligned assignments do not break alignment. The port must track first-token comment lines and skip them in adjacent alignment lookup so GitLab aligned setting assignments remain accepted.
- **GitLab regexp parser gaps** (`src/cops/lint/duplicate_regexp_character_class_element.rs`, `src/cops/lint/mixed_regexp_capture_types.rs`) — RuboCop uses `regexp_parser`: `\p{...}` / `\P{...}` are single character-class atoms, escaped literal parens and char-class parens are not captures, and extended-mode `#` comments are ignored before mixed-capture checks. String scanners must skip those structures to avoid GitLab regexps becoming FPs.
- **Sidekiq group C parser-context FPs** (`src/cops/style/special_global_vars.rs`, `src/cops/lint/ambiguous_operator.rs`, `src/cops/lint/send_with_mixin_argument.rs`, `src/cops/metrics/method_length.rs`, `src/cops/lint/else_layout.rs`, `src/cops/style/block_delimiters.rs`) — these were RuboCop dispatch/context gaps, not config drift. `Style/SpecialGlobalVars` only receives `on_gvar`, so writes like `$0 = ...` are skipped; `Lint/AmbiguousOperator` follows parser `ambiguous_prefix`, so `&block` is only ambiguous in first-arg position, not after `env,`; `Lint/SendWithMixinArgument` requires constant mixin args, so `send(:include, mod)` is ignored; `Lint/ElseLayout` skips ternary `IfNode`s (`if_keyword_loc` absent in Prism), even when the else branch spans interpolated case/else content; `Metrics/MethodLength` mirrors RuboCop `CodeLength` heredoc source behavior by not counting trailing closing keywords after the heredoc terminator; `Style/BlockDelimiters` ignores receiver blocks for line-count style when the chained outer call has its own multiline real block, matching `map { ... }.sort { ... }`. Sidekiq group C exact-set clean after rerun and contributes to final 0 FP / 0 FN corpus parity.
- **Style/FormatStringToken no-config default allows one unannotated placeholder** (`src/cops/style/format_string_token.rs`) — RuboCop v1.85 default.yml sets `MaxUnannotatedPlaceholdersAllowed: 1`, so one `%s` in a typical format context (`sprintf("%#.2f", value)`) is accepted under default annotated style. Our typed fallback used 0, creating a Sidekiq FP. Fix: `FormatStringToken::new` and typed `Cfg::default()` use max 1 while explicit fixture configs still override.
- **Style/OptionalBooleanParameter default AllowedMethods includes `respond_to_missing?`** (`src/cops/style/optional_boolean_parameter.rs`) — RuboCop allows `respond_to_missing?(name, include_private = false)` by default because it mirrors Ruby's protocol shape. Our `Default` had the method but the registry `typed` fallback returned an empty `Cfg`, so no-config corpus runs flagged Sidekiq's adapter. Fix: put the RuboCop default in `Cfg::default()` too; explicit `AllowedMethods = []` fixtures still opt into flagging it.
- **Style/NestedParenthesizedCalls real parens only** (`src/cops/style/nested_parenthesized_calls.rs`) — RuboCop's `node.parenthesized?` is true for calls with real `(...)`, not Prism index/write `opening_loc()` brackets. Prism exposes `hash[symkey] = hash.delete k` as a `CallNode` with `opening_loc` at `[`, so treating any opening loc as parenthesized made the RHS command call look nested and produced a Sidekiq FP. Fix: parenthesized check requires `opening_loc.as_slice() == b"("`.
- **Lint unused-argument cops share VariableForce destructuring + `&block` semantics** (`src/helpers/variable_force/mod.rs`, `src/cops/lint/unused_method_argument.rs`) — RuboCop declares each inner target in destructured block params (`|(kls, jr)|`) as an ordinary block arg, so the unused inner `kls` should be reported while `jr` is referenced. Prism exposes that param as `MultiTargetNode`, which our parameter path ignored. Also, an explicit method `&block` is still unused even when the method calls `yield`; `yield` consumes the implicit block, not the local `block` variable, so `def configure_embed(&block); yield cfg; end` should flag `block`. Fix: declare `MultiTargetNode` inner local targets as params in VariableForce and stop exempting block params merely because a method contains `yield`.
- **Naming/PredicatePrefix forbidden prefixes still flag `?` methods** (`src/cops/naming/predicate_prefix.rs`) — RuboCop default.yml sets both `NamePrefix` and `ForbiddenPrefixes` to `is_`, `has_`, `have_`, `does_`; a method like `is_cancelled?` is still an offense because the forbidden prefix should be stripped while preserving a single trailing `?`. Our port both omitted `have_`/`does_` defaults and skipped every `?` method before checking forbidden prefixes, causing a Sidekiq FN. Fix: default all four prefixes and only skip already-predicate methods when their prefix is not forbidden; `corrected_name` strips without producing `??`.
- **Style/Next default MinBodyLength is 3** (`src/cops/style/next.rs`) — RuboCop v1.85 default.yml sets `MinBodyLength: 3`; fixture configs often force 1, but real no-config corpus runs must accept one- and two-line trailing conditional bodies. Our typed fallback used 1, producing Sidekiq FPs on short iterator guards. Fix: no-config fallback 3 while explicit fixture config still overrides.
- **Style/MultilineBlockChain ignores block-pass sends** (`src/cops/style/multiline_block_chain.rs`) — RuboCop dispatches this cop from `on_block` / `on_numblock` / `on_itblock`, so chained calls using `&:sym`, `&block`, or anonymous `&` are ordinary sends, not block nodes for this cop. Prism stores block-pass as `CallNode.block() = BlockArgumentNode`, so visiting any `node.block().is_some()` produced Sidekiq FPs on `}.sum(&:to_i)` and `}.map(&:first)`. Fix: only run the outer check for real `BlockNode` / numbered / it blocks; receiver-chain lookup also ignores `BlockArgumentNode` while preserving real chained block offenses such as `}.sort { ... }`.
- **Style/Semicolon must ignore heredoc text semicolons** (`src/cops/style/semicolon.rs`) — RuboCop's line-terminator path uses `processed_source.tokens`, so semicolons in heredoc bodies are just string content, even when the heredoc text shows Ruby code examples. Our raw line scan flagged Sidekiq warning/docs heredocs (`CPU-saturated; reduce concurrency`, `require 'securerandom'; File.open(...)`) as 2 FPs. Fix: collect Prism opaque ranges for string/regexp/symbol content plus parser comments/data before registering semicolons.
- **Metrics/BlockNesting rescue clauses are siblings** (`src/cops/metrics/block_nesting.rs`) — RuboCop parser exposes multiple `rescue` clauses as sibling `resbody` nodes, so each clause counts one nesting level independently; Prism links them through `RescueNode.subsequent()`, and the default visitor recursed while depth was still incremented. That stacked Sidekiq `rescue Handled` / `rescue Shutdown` / `rescue Exception` chains and made inner `if` nodes exceed `Max`, producing 3 FPs. Fix: visit the current rescue body at +1 depth, decrement, then visit `subsequent()`; BlockNesting is exact-set clean on Sidekiq.
- **Metrics complexity rescue chains + block-pass scoring** (`src/helpers/method_complexity.rs`) — RuboCop's complexity cops count a whole rescue construct once even with multiple rescue clauses, while Prism exposes each `RescueNode` through `subsequent()`; count `BeginNode.rescue_clause()` once, let `RescueNode` traverse only, and count `RescueModifierNode` separately. RuboCop also counts block-pass (`map(&:to_s)`) through the same `iterating_block?` filter for both Cyclomatic and Perceived, so `BlockArgumentNode` should add complexity only for known iterator methods, not arbitrary block-pass calls. This cleared 2 Cyclomatic FPs and 1 Perceived FN without adding the previous `global` FP.
- **Metrics/AbcSize rescue chains count once for C** (`src/helpers/abc_size.rs`) — RuboCop ABC uses parser `rescue` as one condition for an entire rescue construct, but still counts each `rescue => var` assignment. Prism exposes `rescue A; rescue B` as a `RescueNode.subsequent()` chain, so the ABC helper must manually traverse the chain, add C only for the first node, and keep visiting every clause body/reference. Otherwise Sidekiq `JobRetry#global` crosses `17` as a false positive (`<6, 14, 8>` vs RuboCop `<6, 14, 6>`).
- **Metrics/ParameterLists checks non-lambda block args** (`src/cops/metrics/parameter_lists.rs`) — RuboCop's `on_args` runs for method and block argument lists, but skips args whose parent is `lambda`/`proc`. Our port only implemented `check_def`, so Sidekiq's `result.each do |info, concurrency, busy, beat, quiet, rss, rtt_us|` was a FN. Fix: count `BlockParametersNode.parameters()` for normal blocks, skip `proc`/`lambda`/`Proc.new` blocks, and report on the `|...|` range.
- **Style/CommentAnnotation default keywords include NOTE** (`src/cops/style/comment_annotation.rs`) — RuboCop default.yml includes `NOTE` alongside TODO/FIXME/OPTIMIZE/HACK/REVIEW. Our hardcoded default omitted it, so Sidekiq `# Note: will lose data...` was a FN. Fix: include `NOTE` in both no-config defaults and typed config defaults; explicit fixture `Keywords` still overrides.
- **Layout/EmptyLinesAroundAttributeAccessor uses AST siblings, not physical comment lines** (`src/cops/layout/empty_lines_around_attribute_accessor.rs`) — RuboCop checks `node.right_sibling`, so comments between grouped accessors do not break the accessor group; Sidekiq YARD `@!attribute` comments between `attr_reader` calls should still see the next accessor as an allowed sibling. Our physical-line scanner treated the comment as the next sibling and produced 2 FPs. Fix: skip consecutive comment lines only for the allowed-sibling check; comment-before-def still flags because the next code sibling is not an accessor/allowed method.
- **Style/NestedModifier requires modifier-form parent and child** (`src/cops/style/nested_modifier.rs`) — RuboCop checks `modifier?(node) && modifier?(node.parent)`, where `modifier_form?` means postfix keyword after the guarded statement. Prism represents block `if`/`unless` with one body statement using the same node types, so a one-statement block parent looked like nested modifiers and produced four Sidekiq FPs. Fix: require `body_end <= keyword_start` before treating `if`/`unless`/`while`/`until` as modifier form; NestedModifier is exact-set clean on Sidekiq (0 matched, 0 FP, 0 FN).
- **Layout/HashAlignment only skips same-line keyword hashes for fixed ArgumentAlignment** (`src/cops/layout/hash_alignment.rs`) — RuboCop's `autocorrect_incompatible_with_other_cops?` ignores a call's last keyword hash when `Layout/ArgumentAlignment` is `with_fixed_indentation` and the first pair shares a line with the preceding argument/call selector. Under default `with_first_argument`, implicit keyword hashes after positional args still inspect and align later keys to the first keyword (`use Rack::Static, urls: ..., root: ...`). Our unconditional left-sibling same-line skip missed Sidekiq `web.rb` lines 128-130; removing it made HashAlignment exact-set clean on Sidekiq (17 matched, 0 FP, 0 FN).
- **Layout/FirstHashElementIndentation real parens only** (`src/cops/layout/first_hash_element_indentation.rs`) — Prism exposes `CallNode.opening_loc()` for index calls and writes (`[]` / `[]=`) as well as real method-call parentheses, but RuboCop's `MultilineElementIndentation#each_argument_node` only uses a real preceding `(` for the `special_inside_parentheses` base. Treating `[` as a call paren made Sidekiq `@data[:stats] = { ... }` and `@data[:chart] ||= { previous_stats: { ... } }` hashes expect indentation relative to the bracket, creating 6 FPs. Fix: push parent-call context only when `opening_loc.as_slice() == b"("`; Layout/FirstHashElementIndentation is exact-set clean on Sidekiq (2 matched, 0 FP, 0 FN).
- **Layout/RescueEnsureAlignment cross-cop default style** (`src/cops/layout/rescue_ensure_alignment.rs`) — RuboCop runtime defaults `Layout/BeginEndAlignment.EnforcedStyleAlignWith` to `start_of_line`, and RescueEnsureAlignment consults it when enabled, so `lhs = begin ... rescue` aligns `rescue` with the assignment line start instead of the `begin` keyword. Our no-config fallback treated absent BeginEndAlignment config as disabled/begin-style, producing 4 Sidekiq FPs on `job = begin` / `@cursor ||= begin`. Fix: default absent/enabled BeginEndAlignment to `start_of_line`, preserve explicit `Enabled = false` as begin-style for isolated specs; RescueEnsureAlignment is exact-set clean on Sidekiq (0 FP, 0 FN).
- **Layout/SpaceAfterComma must ignore parser non-token spans** (`src/cops/layout/space_after_comma.rs`) — RuboCop's `SpaceAfterPunctuation` walks parser tokens, so commas inside string/backtick/regexp literal content are invisible while commas in real interpolation code remain checkable. Our quote-state line scanner misread Sidekiq strings like `` `ps -o pid,rss` `` and nested `join(",")` as code commas, creating 4 FPs. Fix: scan byte commas but skip Prism literal-content/comment/data ranges and keep `Layout/SpaceInsideHashLiteralBraces` defaulting to `space`; SpaceAfterComma is exact-set clean on Sidekiq (0 matched, 0 FP, 0 FN).
- **Layout/MultilineMethodCallIndentation dot-right-above is ancestor-only** (`src/cops/layout/multiline_method_call_indentation.rs`) — RuboCop's `get_dot_right_above` scans `node.each_ancestor`, not the receiver chain. Prism stores receiver chains as children, so searching the receiver chain treated `.drop` aligned under `.each_with_index` as valid and missed Sidekiq chained-call FNs; the correct base remains first call `.lazy`. Fix: track call ancestors during `Visit` and use only those for dot-right-above, with a narrow `[...]` previous-line exception for RuboCop's aref-alignment fixtures. MultilineMethodCallIndentation is exact-set clean on Sidekiq (6 matched, 0 FP, 0 FN).
- **Layout/FirstArrayElementIndentation checks `%w[` arrays** (`src/cops/layout/first_array_element_indentation.rs`) — RuboCop checks percent word/symbol arrays when they use `[` as the delimiter and still applies `special_inside_parentheses` to a parent call (`Set.new(%w[ ... ])`). Prism reports the opening loc as `%w[`, so our `open_slice == "["` guard skipped Sidekiq's `RETRY_JOB_KEYS` and missed both first-element and closing-bracket offenses. Fix: accept opening locs ending in `[` and use the final byte as the actual bracket column; FirstArrayElementIndentation is exact-set clean on Sidekiq.
- **Style/ParallelAssignment clone_node must include variable target/read nodes** (`src/cops/style/parallel_assignment.rs`) — Prism splits `buckets, @buckets = @buckets, []` into local + instance-variable target/read nodes; RuboCop still runs topological-sort safety and flags the reorderable parallel assignment. Our clone list only covered locals/constants/calls, so the sort returned `None` and skipped the Sidekiq FN. Fix: include instance/class/global variable target and read nodes in `clone_node`; unknown variants should still skip rather than panic.
- **Style/NumericLiterals default MinDigits is 5** (`src/cops/style/numeric_literals.rs`) — RuboCop v1.85 `config/default.yml` sets `MinDigits: 5`; our factory fallback used 6 when no cop config existed, so five-digit corpus literals (`13000`, `20000`, `30000`, `45000`, `65000`, `86400`) became Sidekiq false negatives. Fix: make the no-config fallback 5 while explicit fixture/config `MinDigits` still overrides it; this cleared all 7 Sidekiq NumericLiterals FNs.
- **Style/AccessorGrouping method-call separators** (`src/cops/style/accessor_grouping.rs`) — RuboCop's `groupable_accessor?` allows an accessor after any previous send when `node.first_line - previous_expression.last_line > 1`; the note about "method call before accessor" only blocks directly-adjacent annotation-style sends like Sorbet/RBS helpers. Our port treated any previous non-accessor send as ungroupable, so Sidekiq accessors after `include`/`extend` plus a blank line were 7 FNs. Fix: treat blank lines after arbitrary sends as section breaks that keep same-kind/visibility accessors groupable; AccessorGrouping is exact-set clean on Sidekiq (20 matched, 0 FP, 0 FN).
- **Naming/PredicateMethod return values are a set, not one folded type** (`src/cops/naming/predicate_method.rs`) — RuboCop collects explicit returns plus last implicit value, recursively expands conditionals/and-or into individual return values, then in conservative mode treats `super`/`zsuper` and non-boolean method calls as acceptable unknowns before checking non-boolean literals. A plain `Unknown + nil` fold is wrong both ways: `baz || nil` / `super` must stay acceptable, but `yield unless ...` plus implicit `nil` is a non-predicate and should flag `unfiltered?`. Fix: split unknown into acceptable method/super unknown vs plain unknown, keep `defined?` as non-literal unknown, include `ensure` bodies in implicit `BeginNode` classification, and supply RuboCop defaults (`AllowedMethods: ["call"]`, `WaywardPredicates: ["infinite?", "nonzero?"]`). Naming/PredicateMethod is exact-set clean on Sidekiq (8 matched, 0 FP, 0 FN).
- **Naming/AsciiIdentifiers checks method-name tokens too** (`src/cops/naming/ascii_identifiers.rs`) — RuboCop scans parser tokens (`tIDENTIFIER`, plus `tCONSTANT` when `AsciiConstants`), so non-ASCII method definitions and sends count as identifiers. Our AST visitor only checked variables/constants and missed Sidekiq's `def self.❨╯°□°❩╯︵┻━┻`, bare `❤` calls, and `def ❤`. Fix: check `DefNode.name_loc()` and `CallNode.message_loc()` in addition to existing variable/constant nodes; this cleared 4 Sidekiq FNs without adding FPs.
- **Style/CaseEquality default flags constant receivers** (`src/cops/style/case_equality.rs`) — RuboCop v1.85 default `AllowOnConstant: false`, so `Hash === value`, `Integer === rv`, and `String === key` are offenses unless explicitly opted out. Our empty-config fallback allowed constants, causing 3 Sidekiq FNs. Fix both `Default` and typed-config fallback to `false`; explicit `AllowOnConstant: true` fixtures still opt out.
- **Style/MultipleComparison nested OR suppression is comparison-chain scoped** (`src/cops/style/multiple_comparison.rs`) — RuboCop still flags `klass == "A" || klass == "B"` inside a non-comparison outer `||` such as `cached || begin ... end`. Our visitor used a blanket `or_depth`, so any comparison chain nested below any OR was skipped, causing 2 Sidekiq FNs. Fix: increment suppression depth only for OR nodes that are themselves comparison chains; unrelated OR children can still become roots.
- **Default-enablement table** (`src/cop_defaults.rs`) — RuboCop's `config/default.yml` ships each cop with `Enabled: true | false | pending`; the previous `Config::is_cop_enabled` returned `true` for any cop with no user config entry, so the CLI was running disabled-by-default and pending cops indiscriminately (single biggest source of corpus over-flagging — 76% of the Sidekiq diff). Fix: bake two const lists generated by `scripts/regenerate_cop_defaults.sh` (54 disabled, 155 pending) and gate `is_cop_enabled` on them. Pending cops run only when `AllCops.NewCops: enable`. The single-cop fixture path goes through `registry::build_one`, which does _not_ gate on `is_cop_enabled`, so per-cop tester runs are unaffected.
- **Real-config parity mode** (`scripts/corpus_parity.sh`, `scripts/corpus_diff.sh`, `src/config.rs`, `src/main.rs`) — corpus parity preserves the corpus `.rubocop.yml` and no longer has a stripped/minimal mode. Config arrays follow RuboCop inheritance semantics: `Exclude`/`Include` override by default and union only under `inherit_mode: merge`; `AllCops/DisabledByDefault`, `EnabledByDefault`, department `Enabled`, and `AllCops/Include`-based file discovery are wired into CLI selection. `inherit_gem` resolution prefers Bundler (`bundle show`) before plain Ruby gems so fast-cop loads the same shared config RuboCop sees under `bundle exec`. Custom/unsupported RuboCop cops are not counted as implemented-cop false negatives; the parity diff writes them to `unsupported_or_custom.tsv`/summary while keeping core FP/FN clean.
- **Corpus-specific RuboCop bundles** (`scripts/corpus_parity.sh`, `scripts/parity_bundles/`) — use the optional fourth `scripts/corpus_parity.sh` arg when a corpus config needs extra gems (`inherit_gem`, plugin config) but we still need pinned RuboCop comparison. Keep the bundle Gemfile minimal: local/path RuboCop source plus the corpus config gem(s), not the whole corpus Gemfile, so Ruby-version/application deps do not pollute lint parity. Discourse needs `rubocop-discourse`; without network/cache the bundle install is the blocker, not parity logic.
- **Corpus bundle env must be shared by both tools** (`scripts/corpus_parity.sh`) — when using the fourth bundle Gemfile arg, run `ruby-fast-cop` with the same `BUNDLE_GEMFILE` and Ruby `PATH` as RuboCop; otherwise RuboCop loads `inherit_gem` configs from the parity bundle while fast-cop falls back to plain gem lookup, silently misses inherited `AllCops/DisabledByDefault`, and produces an all-FP diff.
- **Bundler gem resolution honors explicit `BUNDLE_GEMFILE` first** (`src/config.rs`) — corpus parity bundles may live outside the corpus checkout, so `inherit_gem` resolution cannot require a nearby corpus `Gemfile.lock` before asking Bundler. If `BUNDLE_GEMFILE` is set, run `bundle show <gem>` from that Gemfile's directory before falling back to corpus-parent discovery or plain Ruby gems.
- **TargetRubyVersion accepts numeric strings** (`src/config.rs`) — RuboCop configs in shared gems may quote `AllCops/TargetRubyVersion` (`"3.3"`). Treat string/int/float scalars equivalently; otherwise an inherited config parse error can be swallowed by `inherit_gem` loading and masquerade as default-cop overflagging.
- **TargetRubyVersion auto-detect includes gemspec required Ruby** (`src/config.rs`) — RuboCop derives target Ruby from project version files/gemspec when config omits `AllCops/TargetRubyVersion`; Rails has no `.ruby-version` or Gemfile.lock Ruby stanza but `rails.gemspec` requires `>= 3.3.1`, so fast-cop must scan root `.gemspec` `required_ruby_version` before falling back to default 2.7. Otherwise Ruby-version-sensitive cops such as `Style/MutableConstant` and `Style/RedundantFreeze` over-flag Rails.
- **Discourse app residual FPs** (`src/cops/lint/safe_navigation_chain.rs`, `src/cops/lint/shadowed_argument.rs`) — RuboCop default.yml gives `Lint/SafeNavigationChain` default `AllowedMethods: present?, blank?, presence`, even when an inherited config only says `Enabled: true`; missing those defaults produced Discourse FPs on Rails nil-safe predicates. RuboCop `Lint/ShadowedArgument` treats every shorthand assignment (`+=`, `-=`, `||=`, `&&=`) as using the argument, so `user_ids -= [...]` is not a shadowing write.
- **Naming/MethodName snake_case rejects symbol-only punctuation** (`src/cops/naming/method_name.rs`) — RuboCop's `ConfigurableNaming` permits lowercase Unicode letters like `última_vista` but still flags names made from emoji/symbol punctuation (`def ❤`, `def self.❨╯°□°❩╯︵┻━┻`, `alias_method :💣`). Our snake_case check only rejected ASCII uppercase, so any non-uppercase symbol passed. Fix: validate each base char as `_`, ASCII digit, or Unicode lowercase; this cleared 5 Sidekiq FNs with no FPs.
- **Lint/Void block bodies are not generally void** (`src/cops/lint/void.rs`) — RuboCop's `on_block` checks `in_void_context?(node.body)`, and `logger.info { "..." }`, `sort_by { -x }`, `times { 42 }` are not void even when the call expression is a discarded statement. Our visitor treated every non-`each` block body as void, creating 82 Sidekiq FPs. Fix: only scan `tap` block bodies as fully void and keep the existing `each` exception (all but last expression checked); arbitrary block return values are considered consumed by the block call.
- **Style/CharacterLiteral raw scanner must ignore parsed non-code spans** (`src/cops/style/character_literal.rs`) — RuboCop uses parser nodes (`node.character_literal? && node.source.size.between?(2, 3)`), so ternary `?` tokens and regexp internals like `(?=...)`, `(?!...)`, and `/\?/` never qualify. Our byte scanner read them as char literals, creating 64 Sidekiq FPs. Fix: skip whitespace-after-`?` ternary tokens and collect Prism regexp node ranges before scanning so regexp bodies are ignored; this cleared CharacterLiteral from the Sidekiq FP set.
- **Forem residual config/token gaps** (`src/cops/style/conditional_assignment.rs`, `src/cops/style/symbol_proc.rs`, `src/cops/layout/empty_lines.rs`, `src/cops/lint/assignment_in_condition.rs`) — four Forem drifts were RuboCop semantics, not fixture drift: ConditionalAssignment uses `Layout/LineLength.Max` default 120 when deciding whether assign-to-condition rewrites fit; SymbolProc reads `AllCops.ActiveSupportExtensionsEnabled` from Rails configs, not only cop-local config; EmptyLines uses exact empty physical lines, so whitespace-only lines are not blank; AssignmentInCondition must not treat comparison operators ending in `=` (`>=`, `<=`, `===`) as writer assignments. These fixes moved Forem to 1903 matched, 12 FN, 23 FP, with those four cops exact-set clean.
- **Forem Rails config + token-location tranche** (`src/cops/style/collection_querying.rs`, `src/cops/lint/redundant_safe_navigation.rs`, `src/cops/lint/safe_navigation_with_empty.rs`, `src/cops/style/empty_string_inside_interpolation.rs`, `src/cops/layout/line_length.rs`, `src/helpers/trailing_comma.rs`) — Forem exposed shared real-config and source-range gaps: Rails `AllCops.ActiveSupportExtensionsEnabled` must feed CollectionQuerying and RedundantSafeNavigation defaults; SafeNavigationWithEmpty only matches receiver `send`, not locals; EmptyStringInsideInterpolation does not require the non-empty branch to be a literal and reports the inner conditional range; LineLength must use parser comments for disables and RuboCop URI `scheme:` matching even in escaped regexps; TrailingComma array offenses on single-line hash items start at the item line start, and Ruby <3.1 value-omission hashes are syntax-owned, not style-owned. This moved Forem to 1911 matched, 4 FN, 15 FP; these cops are exact-set clean.
- **Forem final parity tranche** (`src/helpers/method_complexity.rs`, `src/cops/layout/indentation_consistency.rs`, `src/cops/layout/indentation_width.rs`, `src/cops/layout/multiline_operation_indentation.rs`, selected lint/style cops) — final Forem drift was mostly AST-shape parity: PerceivedComplexity counts the outer `if` in an `if/elsif` chain as `+2` because RuboCop's `node.else?` is true for an `elsif`, while only the current `elsif` node has `node.elsif?`; IndentationConsistency can see the same implicit method-body `BeginNode` through both def-body and begin visitors, so same-range offenses must be deduped; IndentationWidth scans later class/module siblings, not only first/post-access-modifier members; MultilineOperationIndentation preserves keyword-condition ancestry through nested block bodies. Together with token/config fixes for SuppressedException, LiteralAsCondition, UnreachableCode, StringLiterals, Semicolon, DoubleNegation, GuardClause, IdenticalConditionalBranches, RedundantReturn, ReturnNil, ParenthesesAroundCondition, RedundantSelfAssignment, and rescue-chain method complexity, Forem is exact-set clean and raw implemented counts match.
- **Style/SignalException default style is `only_raise`** (`src/cops/style/signal_exception.rs`) — RuboCop's `config/default.yml` sets `EnforcedStyle: only_raise`, but our empty typed config fell through to `semantic`. That inverted the Sidekiq corpus: 60 FPs on ordinary `raise` calls plus 4 FNs on `fail` calls. Fix both `EnforcedStyle::default()` and the typed config default to `only_raise`; after rerun SignalException is exact-set clean (4 matched, 0 FP, 0 FN).
- **Style/IfUnlessModifier uses LineLength default 120** (`src/cops/style/if_unless_modifier.rs`) — RuboCop v1.85 default `Layout/LineLength.Max` is 120, but our fallback was 80 when no explicit config was loaded. That caused 51 Sidekiq FPs for modifier lines between 81-120 columns and 8 FNs where block-to-modifier would fit under 120. Fix the cop-local fallback to 120 while preserving explicit fixture/config `Max`; after rerun IfUnlessModifier is exact-set clean (39 matched, 0 FP, 0 FN).
- **Layout/SpaceBeforeFirstArg setter detection must use call name** (`src/cops/layout/space_before_first_arg.rs`) — RuboCop skips `node.setter_method?`, but Prism write-call selector locations may omit the trailing `=` (`result.ends_at = time`, `options[:profile] = ...`) while `node.name()` is still `ends_at=` / `[]=`. Checking only selector text treated setters as arg calls, creating 48 Sidekiq FPs. Fix: gate setters on `node_name!(node).ends_with('=')`; SpaceBeforeFirstArg is exact-set clean after rerun.
- **Style/ConditionalAssignment default style is `assign_to_condition`** (`src/cops/style/conditional_assignment.rs`) — RuboCop v1.85 defaults to lifting assignment out of branches; the inverse `assign_inside_condition` style is opt-in. Our empty typed config fell through to `assign_inside_condition`, flagging every corpus `lhs = if/case/ternary` assignment (45 Sidekiq FPs). Fix: make typed default and unknown fallback `assign_to_condition`; explicit fixture config still exercises `assign_inside_condition`.
- **Style/MethodCallWithoutArgsParentheses must count block-arg children as args** (`src/cops/style/method_call_without_args_parentheses.rs`) — RuboCop's `node.arguments?` is true for `foo(&:bar)`, `foo(&block)`, and Ruby 3.1 anonymous forwarding `foo(&)`. Prism stores those as `CallNode.block() = BlockArgumentNode`, not `arguments()`, while normal block literals are `BlockNode`. Fix: treat `BlockArgumentNode` as an argument for this cop but keep `BlockNode` eligible (`foo() { ... }` still flags). This cleared 45 Sidekiq FPs from symbol-proc/forwarded-block calls.
- **Layout/LeadingCommentSpace must use parser comments, not raw `#` scan** (`src/cops/layout/leading_comment_space.rs`) — RuboCop iterates `processed_source.comments`; our line scanner saw `#` inside heredocs, strings/interpolation, regexps, and URLs, producing 36 Sidekiq FPs. Fix: iterate `ruby_prism::parse(...).comments()` and apply the existing exemptions only to real comments; keep first-line shebang and `config.ru` rackup options.
- **Style/TrailingCommaInArguments must append block-pass child to args** (`src/cops/style/trailing_comma_in_arguments.rs`) — RuboCop's `node.arguments` includes block-pass `&block` / anonymous `&`, so the comma before it is a separator, not a trailing comma. Prism stores block-pass as `CallNode.block() = BlockArgumentNode`, separate from `arguments()`. Fix: append `BlockArgumentNode` to the logical args list and keep `last_is_block_pass` skip behavior; this cleared 32 Sidekiq FPs.
- **Style/PercentLiteralDelimiters default table has per-type overrides** (`src/cops/style/percent_literal_delimiters.rs`) — RuboCop's default `PreferredDelimiters` is not just `default: ()`: `%w/%W/%i/%I` prefer `[]` and `%r` prefers `{}`. Our fallback map only had `default`, so standard word/symbol arrays and regexps produced 20 Sidekiq FPs. Fix both hardcoded defaults and register fallback to mirror RuboCop's full table.
- **Layout/SpaceAfterSemicolon must ignore non-token semicolons** (`src/cops/layout/space_after_semicolon.rs`) — RuboCop's `SpaceAfterPunctuation` works on parser tokens, so semicolons inside strings, regexps, symbols, comments, and `__END__` data are invisible. Our raw byte scan flagged Sidekiq ANSI escapes (`"\e[1;32m"`), `Accept-Language` docs, and media-type header strings. Fix: collect opaque ranges from Prism literal content plus parser comments/data before scanning; this cleared 19 Sidekiq FPs.
- **Layout/ExtraSpacing opaque ranges must cover whole literal tokens** (`src/cops/layout/extra_spacing.rs`) — RuboCop walks tokenizer pairs, so a string literal with padded content (`"  Processed"`, `.ljust(12).join("  ")`) is one token; our prepass masked only the content after the quote, so the scanner saw leading string spaces as inter-token whitespace. Heredoc openers are also tokenized as spanning the heredoc body, so `<<~EOM  if ...` does not produce a same-line extra-space pair. Fix: mask full string/symbol literal node ranges and ignore the gap after heredoc markers before a same-line modifier; this cleared 18 Sidekiq FPs.
- **Layout/EndAlignment excludes `def` and `begin` pairs** (`src/cops/layout/end_alignment.rs`) — RuboCop splits these into `Layout/DefEndAlignment` and `Layout/BeginEndAlignment`, both enabled separately and defaulting to `start_of_line`; `Layout/EndAlignment` only handles class/module/if/case/loop-style keywords. Our visitor also checked `DefNode` and `BeginNode` using EndAlignment's `keyword` default, producing 13 Sidekiq FPs on `private def ... end` and `lhs ||= begin ... end`. Fix: let DefEndAlignment/BeginEndAlignment own those node types.
- **Style/MutableConstant honors plain frozen string literals** (`src/cops/style/mutable_constant.rs`) — RuboCop's `FrozenStringLiteral` mixin skips ordinary string literals under `# frozen_string_literal: true`; on Ruby 3.0+ it still flags interpolated strings because they are not frozen by the magic comment. Our logic only skipped heredoc/concat/interpolation edge cases and returned false for plain `StringNode`, flagging Sidekiq `VERSION`, `LICENSE`, and sd_notify string constants. Fix: after ruling out Ruby 3 interpolated strings, return the magic-comment state for plain strings; this cleared 13 Sidekiq FPs.
- **Layout/MultilineBlockLayout rescued block bodies** (`src/cops/layout/multiline_block_layout.rs`) — RuboCop's block body source range for `do ... rescue ... end` starts at the first real body expression, but Prism wraps the whole rescued block body in a `BeginNode` whose location starts at `do`. Using `body.location().start_offset()` made valid rescued blocks look like same-line bodies. Fix: unwrap `StatementsNode`/`BeginNode` to the first body expression for line checks, offense ranges, and autocorrect insertion; this cleared 11 Sidekiq FPs.
- **Style/RedundantParentheses required-parens contexts** (`src/cops/style/redundant_parentheses.rs`, `src/ast/path.rs`) — RuboCop keeps parens around ternaries, setter RHS, complex `[]=` RHS, infix operator calls in assignment/op-assignment RHS, and shorthand assignments used as call receivers because removal changes parse precedence or readability contract. Prism exposes `[]=`/`<<` as ordinary `CallNode`s and op-writes as many node variants, so parent-slot checks must inspect effective call names and all op-write variants instead of treating every parenthesized inner call as removable; this cleared 10 Sidekiq FPs.
- **Style/ClassVars assignment variants** (`src/cops/style/class_vars.rs`, `src/cops/mod.rs`) — RuboCop's `on_cvasgn` fires for `@@x =`, `@@x ||=`, `@@x &&=`, and operator writes; Prism splits these into `ClassVariableWriteNode`, `ClassVariableOrWriteNode`, `ClassVariableAndWriteNode`, and `ClassVariableOperatorWriteNode`. The runner must dispatch all write variants or corpus code using class-var memoization becomes false-negative; this cleared 11 Sidekiq FNs.
- **Layout/SpaceBeforeComment must use parser comments** (`src/cops/layout/space_before_comment.rs`) — RuboCop compares adjacent tokens where the second token is a real parser comment. A line scanner treats `#` inside regexes, interpolation, URLs in heredocs, and heredoc template bodies as comments, producing corpus FPs. Fix: iterate `ruby_prism::parse(...).comments()` and check adjacency against the previous byte only for `InlineComment`; this cleared 9 Sidekiq FPs.
- **Layout/LineLength default-vs-spec config split** (`src/cops/layout/line_length.rs`) — RuboCop default.yml enables `AllowHeredoc`, `AllowQualifiedName`, and `AllowCopDirectives`, but many upstream specs inject a partial `cop_config` hash where omitted options are intentionally false/disabled. Config factories must distinguish "no cop entry" (use RuboCop defaults for real corpora) from "explicit partial cop config" (preserve fixture override semantics); this cleared 9 Sidekiq FPs without breaking LineLength specs.
- **Inline `rubocop:disable` is same-line only + Redundant needs raw peers** (`src/lib.rs`, `src/cops/lint/missing_cop_enable_directive.rs`, `src/cops/lint/redundant_cop_disable_directive.rs`) — RuboCop treats trailing inline disables as covering only offenses on that physical line; `Lint/MissingCopEnableDirective` ignores inline disables, while `Lint/RedundantCopDisableDirective` flags an inline directive only when no raw same-line peer offense for that cop/department exists. Runtime must feed Redundant raw pre-directive-filter peer offenses, then filter final non-Redundant offenses through directive ranges. This cleared Sidekiq `lib/sidekiq/test_api.rb:329` Style/GlobalVars + Missing/Redundant FPs.
- **Gemspec/RubyVersionGlobalsUsage default Include is gemspec-only** (`src/config.rs`) — RuboCop default.yml scopes this cop to `*.gemspec`; real-file runs must suppress offenses outside gemspec filenames even when the AST contains `RUBY_VERSION`. Single-cop fixture tests still exercise cop logic independent of real-file include filtering.
- **Naming/HeredocDelimiterNaming default regex + heredoc end range** (`src/cops/naming/heredoc_delimiter_naming.rs`) — RuboCop's default.yml forbids `/(\^|\s)(EO[A-Z]{1}|END)(\s|$)/i`; because the config loader does not merge absent cop configs with default.yml, the factory must supply that default regex itself. RuboCop reports `node.loc.heredoc_end`, whose range starts at column 0 including heredoc indentation, so the Prism/manual scanner must not skip indentation when building the offense range. Cleared 8 Sidekiq FNs.
- **Lint/AmbiguousRegexpLiteral must follow parser diagnostics** (`src/cops/lint/ambiguous_regexp_literal.rs`) — RuboCop only registers parser `:ambiguous_regexp` / `:ambiguous_literal` diagnostics, not every unparenthesized call whose first argument is a regexp node. `lhs =~ /re/` has a regexp RHS but parses unambiguously, so skip match-operator calls with a receiver and regexp argument; this cleared 7 Sidekiq FPs.
- **Layout/FirstArgumentIndentation only checks direct nested calls** (`src/cops/layout/first_argument_indentation.rs`) — RuboCop's nested-call path compares a multiline call's first argument only when that call is itself a direct argument expression of the parent call. Keyword/hash values like `x_axis: tui.axis(...)` are not direct first arguments of `tui.chart(...)`, so the parent's expected column must not leak through hash-pair children; this cleared 6 Sidekiq FPs.
- **UTF-8-unsafe `&str` slicing in line counters** — four layout cops used `1 + source[..offset.min(source.len())].bytes().filter(...)` to compute line numbers from a byte offset. The slice itself requires a char boundary, so any source containing a multi-byte char (heart emoji in a Sidekiq log message) panicked before `.bytes()` ran. Fix: switch to `source.as_bytes()[..bound].iter()`. Pattern: any time you slice `&str` by an arbitrary byte offset, use `as_bytes()`. There are still ~110 `source[..n]` callsites that _should_ be safe (offsets come from Prism token starts or `\n` rfind, both at char boundaries); fix opportunistically as corpora hit them.
- **Real-corpus AST shape gaps surface immediately** — first Sidekiq run hit two latent bugs: `Style/TrailingMethodEndStatement` panicked because a method body that's a `BeginNode` (rescue/ensure) reports `end_offset` past the `end` keyword's `start_offset` (so `body_end..end_start` reverse-slices); `Style/ParallelAssignment::clone_node` hardcoded a closed list of node variants and panicked on anything unfamiliar. Both fixed by guarding (return early if `body_end > end_start`) and propagating `Option` (skip the offense if a variant is unknown) — never panic on real Ruby.

## Earlier — Phase 0 close (autocorrect coverage)

All 606 cops implemented. **Active workstream = wiring `Correction` emission** so `cargo test --test tester` passes the strict-mode `corrected` block check for every fixture that has one.

**Status:** 11,232 / 11,232 (100%) corrections wired. **Phase 0 #3 closed.** Last residuals fixed by porting RuboCop logic instead of marking pending: BlockAlignment chain via `start_for_line_node` topmost-same-line walk; HashAlignment prefer-table mixed-style via per-style column_deltas + first-configured-style correction; LineLength YARD-tab via `decode_source` always-prepend-base_indent. Only 3 RuboCop-pending fixtures remain skipped (loop-body liveness, mixed tab/space). Per-dept totals in `COPS.md` summary.

Tester is hard-flipped: any TOML `corrected` block with no matching `Correction` from the cop = test failure. No silent skips. See `tests/tester.rs` ~L420 for the gate.

**Phase 0 close — algorithmic insights to keep:**

- **Layout/BlockAlignment chain alignment** (`src/cops/layout/block_alignment.rs`) — RuboCop uses two distinct ancestor walks: `start_for_block_node` (offense detection / message) and `start_for_line_node` (autocorrect target — the topmost ancestor still on the same line as the find_align_frame result). For `bar.get_stuffs.reject{}.select{}` chains the first walk stops at `.select_outer` (col 6) but the second walk lifts to `bar` at col 2. Added `find_topmost_same_line_lhs_start()`; Either + StartOfLine autocorrect targets use it. Splat tests work via the same walk crossing `Hash[]`/splat into the assignment frame on same line. Offense detection still uses the original (un-walked) frame to preserve RuboCop's `start_loc.column != end_loc.column` check.
- **Layout/HashAlignment prefer-table mixed-style** (`src/cops/layout/hash_alignment.rs`) — RuboCop's `register_offenses_with_format` registers offenses under the _winning_ (least-offenses) style's MESSAGE but corrects using `column_deltas[alignment_for(offense).first.class]` — the _first configured_ style's delta. So `EnforcedHashRocketStyle = ["key", "table"]` with table winning reports under table-message but applies key-style correction. Refactored `check_pairs_alignment` to track `(style, pair_idx) → delta` and `style → offending_indexes` separately, then build offenses post-hoc using first-style's delta.
- **decode_source always-prepend-base_indent** (`tests/tester.rs`) — previously a tab-led-line special case left base_indent off some lines, breaking column math for fixtures hitting Layout/LineLength's YARD-style tab path. Made the prepending unconditional for non-blank lines.

**Known deferred edge cases**: NONE blocking. The 3 `pending = true` fixtures are RuboCop-pending in upstream RSpec metadata, not local deferrals: Layout/IndentationWidth×2 (mixed tab+space) and Lint/UselessAssignment (loop-body liveness — RuboCop's own VariableForce can't analyze yet).

## Production-readiness roadmap

Current state: **alpha-internal**. 606/606 cops implemented, 11,219/11,219 (100%) autocorrect wired, 28k synthetic tests green.

### Phase 0 — autocorrect 100% (DONE)

Closed. `cargo test --test tester` reports `Corrections validated: 11232` with zero failures. Multi-pass applier (`check_and_correct_source_full`, `src/lib.rs:163`) iterates to fixed-point with hash-cycle detection. Three pending fixtures remain skipped — all RuboCop-pending in upstream metadata (Layout/IndentationWidth mixed tab+space ×2, Lint/UselessAssignment loop-body liveness).

### Phase 1 — public alpha (1-2w, after Phase 0 closes)

Goal: outsider can run on their codebase without embarrassing divergence from RuboCop.

1. **Real-world corpus parity** — pick 3 OSS Ruby repos (Rails, Discourse, Shopify, Mastodon, fastlane). Run both `rubocop` and `ruby-fast-cop`; diff offense counts per cop. Target ±1% parity. Will surface parser edge cases, config inheritance gaps, encoding/line-ending bugs.
2. **Config edges** — core config parity is wired (`inherit_from`, `inherit_gem`, remote `http(s)` inheritance with cache, ERB, globbed local inheritance, default Include/Exclude, inherited `.rubocop*` Include path rewrite, brace-expand matching). Remaining known non-parity: executable custom/plugin cops.

Exit: parity diff ≤1% on 3 corpora, no parser crashes.

### Phase 2 — beta (2-3w)

Goal: editor-integratable, scriptable, faster than RuboCop on benchmarks.

4. **CLI completeness** — `--only`/`--except`/`--require`, formatters (`-f json`/`-f emacs`/`-f github`/`-f junit`), `--parallel`, `--cache`, `--auto-gen-config`, `-a`/`-A` wired through library API.
5. **LSP E2E** — exercise via VS Code Ruby LSP / Zed / Neovim. Validate diagnostics, code-actions, formatting-on-save. Likely uncovers incremental-parse bugs.
6. **Benchmarks** — repro suite vs RuboCop on Phase-1 corpora. Publish: parse-only, lint-only, lint+autocorrect, cold vs warm, single-file vs whole-repo. Target 50-100x. Decide ship-vs-chase if actual is 20x.
7. **Dogfooding** — `.rubocop.yml` for project's own scripts (`.agents/skills/*/scripts/*.rb`); wire CI gate.

Exit: editor diagnostics work, benchmarks published, CI gating on self-lint.

### Phase 3 — 1.0 release (1-2w)

Goal: anyone can `brew install` / `cargo install` and adopt.

8. **API stability** — finalize public lib surface (`check_source`, `check_and_correct`, `Config`, `Offense`, `Correction`). Mark internals `pub(crate)`. `cargo doc`.
9. **Release artifacts** — `cargo publish` (crate + bin), Homebrew formula, prebuilt binaries (mac arm64/x86, linux x86/arm, windows) via GHA, npm wrapper (Ruff pattern) for editor adoption.
10. **Docs site** — README quickstart, RuboCop migration guide (config compat), per-cop docs (auto-gen from TOML), CHANGELOG.
11. **1.0 tag** — semver lock, deprecation policy, security-disclosure path.

### Out-of-band

- Architectural refactors (next section) — opportunistic when touching adjacent code.
- Pending/Disabled cop autocorrect — implemented but partial wiring; lower priority.
- Plugin loading (rubocop-rails/rspec/performance) — post-1.0 ecosystem play.

### Critical-path estimate

| Phase                | Time     | Risk                                      |
| -------------------- | -------- | ----------------------------------------- |
| 0 — autocorrect 100% | 3-5d     | multi-pass termination edge cases         |
| 1 — public alpha     | 1-2w     | corpus parity may surface deep bugs       |
| 2 — beta             | 2-3w     | benchmark numbers determine perf strategy |
| 3 — 1.0              | 1-2w     | mostly packaging, low risk                |
| **Total**            | **5-8w** |                                           |

Biggest unknown: corpus diff. If >5% per-cop, debt blows up. Mitigate by diffing per-cop and tackling worst offenders first.

### Recommended next concrete actions (in order)

1. **Phase 1 #1**: pick first OSS corpus (Rails or Discourse). Run both `rubocop` and `ruby-fast-cop`; diff offense counts per cop; tackle worst-divergence cops first.
2. **Phase 1 #2**: implement `inherit_from` / `inherit_gem` config inheritance + glob `Include`/`Exclude` (likely blockers surfaced by #1).
3. Update parity report after each corpus; aim ±1% per-cop before moving to Phase 2.

## Planned architectural refactors

Candidates to trim verbosity. Revisit when touching adjacent code.

0. **Path-aware AST wrapper `src/ast.rs`** (Phase 1 prototype landed; opt-in). `walk(root, |node, ancestors|)` exposes the parent chain via `ruby-prism`'s `visit_branch_node_enter` + a `Vec<Node<'pr>>` stack — sidesteps `Node`-not-`Clone` because the Visit trait passes `Node<'pr>` by value during enter. `predicates::*` ports RuboCop composite checks (`literal`, `variable`, `constant`, `assignment`, `operator_keyword`, `basic_conditional`, `ternary_if`, `numeric`, `ancestor_of`). Use it when porting cops that lean on `node.parent` / `each_ancestor` (RedundantParentheses scaffolding ~300 LOC is the next victim). Quirk: Prism's `ProgramNode` visitor inlines the top-level `StatementsNode`, so the ancestor chain skips it (inner `Statements` inside Parens/blocks DO appear).
1. **Typed config helper `Config::typed::<T>(cop_name)`** — replaces `.get_cop_config(...).raw.get(...)` chains across 184 cops via serde structs. ~1000 LOC saved.
2. **`Emitter` instead of `Vec<Offense>`** — zero-alloc on empty-offense hot path.
3. **`#[cop("Name")]` attr macro** — collapses `register_cop!` closure. Pairs with #1.
4. **Shared semantic model (scopes / CFG / comment index)** — compute once per file; today VariableForce rebuilds per-cop. High payoff, high risk.
5. **Collapse `Cop` trait 20 methods → 1 `check(&Node, &mut Emitter, &Ctx)`** — mechanical, big trait-surface win.
6. **Autocorrect conflict resolver** — Ruff-style interval tree vs "skip overlaps"; more fixes per pass.
7. **More `CheckContext` helpers** — port RuboCop `RangeHelp`/`Alignment` as need arises.

## Conventions

### Boilerplate

- `node_name!(node)` macro (src/lib.rs) instead of `String::from_utf8_lossy(node.name().as_slice())`. Works on any Prism node with `.name().as_slice()`.
- **No inline unit tests** in cop files. All testing via TOML fixtures. No `#[cfg(test)] mod tests`.
- **`#[derive(Default)]`** when `new()` returns `Self` / all fields zero-default. Manual `impl Default` only when defaults differ.
- **Register via `register_cop!`** at bottom of cop file. Self-contained — no edits to `lib.rs`, `cops/mod.rs`, or dept `mod.rs` (beyond the `mod` + `pub use`).

### Cop registration (auto via `inventory`)

Each cop file ends with one `register_cop!`. No central list. No match arms.

```rust
// No-config
crate::register_cop!("Lint/Debugger", |_cfg| Some(Box::new(Debugger::new())));

// With YAML config
crate::register_cop!("Lint/AssignmentInCondition", |cfg| {
    let allow = cfg.get_cop_config("Lint/AssignmentInCondition")
        .and_then(|c| c.allow_safe_assignment).unwrap_or(true);
    Some(Box::new(AssignmentInCondition::new(allow)))
});
```

`src/cops/registry.rs` provides `build_from_config` / `build_one` / `all_with_defaults`. Adding a cop never requires editing these.

### Offense range gotchas (`Location::from_offsets`)

Fixtures capture RuboCop's `expect_offense` `^` markers — **always ≥ 1 column wide** even for zero-width ranges. Two widening rules match this:

1. **Zero-width** (`start == end`) → `last_col = start_col + 1`. Emit zero-width when translating RuboCop's zero-width `add_offense` (e.g. `side_space_range` over a newline); widening is free.
2. **Range starting at newline byte** → newline = 1 display col, so `last_col = col_at_newline + 1`.

Do **not** broaden to "any multi-line range" — regressed 30+ tests (LineLength, FirstHashElementIndentation, Next, SymbolProc).

### Cross-cop config → gate on `is_cop_enabled`

When cop A reads cop B's config (e.g. GuardClause reads Layout/LineLength.Max), **gate on `config.is_cop_enabled("Layout/LineLength")` first**. Fixtures often set `Enabled = false` but leave `Max = 80` → false positives otherwise.

```rust
let max_line = if config.is_cop_enabled("Layout/LineLength") {
    config.get_cop_config("Layout/LineLength").and_then(|c| c.max).map(|m| m as usize)
} else { None };
```

### Prism API gotchas (sync with `.agents/skills/ruby-prism-api`)

- `Node`, `IfNode`, `UnlessNode` do **not** `Clone`/`Copy`. Helpers take `&IfNode<'a>`. No `node.clone()`.
- `Vec<Node>::clone()` fails for same reason. Move the Vec in, re-iterate parent's `StatementsNode` for a shared walk.
- No `ruby_prism::visit_node` dispatcher. Inside `Visit` impl use `self.visit(node)`.
- `opening_loc()`/`closing_loc()` inconsistent: `StringNode`/`InterpolatedStringNode`/`ArrayNode`/`HashNode` → `Option<Location>`; `XStringNode`/`InterpolatedXStringNode`/`BlockNode`/`LambdaNode`/`RegularExpressionNode`/`ParenthesesNode`/`EmbeddedStatementsNode` → `Location` (no `Option`). Check `.agents/skills/ruby-prism-api/references/node-accessors.md`.
- `AssocNode::operator_loc()` → `Option<Location>`. `None` = colon (`key: val`); `Some("=>")` = rocket. Don't `.as_slice()` the Option.

## Parser & deps

- **Prism** (`ruby-prism = "1.9.0"`). Ruby 3.4 default parser, error-tolerant, parses 2.5+. Location is byte-offset only — we compute line/col.
- Other deps: `thiserror` (errors), `clap` (CLI), `serde` + `serde_yaml` (config), `toml` (fixtures), `rayon` (parallel).

## Cop / autocorrect impl strategy

- **Translate from RuboCop source**, don't reinvent. Battle-tested edge cases — applies to autocorrect logic too: read RuboCop's `def autocorrect(corrector)` and translate `corrector.replace`/`insert_before`/`remove` calls to `Edit { start_offset, end_offset, replacement }`.
- Fetch: `https://raw.githubusercontent.com/rubocop/rubocop/master/lib/rubocop/cop/{dept}/{name}.rb` + mixins.
- 100-line Ruby cop → ~150-250 LOC Rust. Not 500+. Match RuboCop structure.
- Shared mixin (e.g. VariableForce) → mirror file structure in `src/helpers/{mixin}/`. No monoliths.
- **Never hardcode fixes to pass specific tests.** Understand RuboCop behavior first, implement generally. If a test wants a specific output, make the _general algorithm_ produce it — don't pattern-match on the test's source.

## Testing

### TOML fixture format

```toml
cop = "Style/RaiseArgs"
department = "style"
severity = "convention"
implemented = true

[[tests]]
name = "test_name"
source = '''
raise RuntimeError, 'message'
'''
corrected = '''              # optional
raise RuntimeError.new('message')
'''
base_indent = 2              # optional: restore indent before running

[[tests.offenses]]           # offenses = [] for no-offense tests
line = 1
column_start = 0
column_end = 30
message = "Provide an exception class and message as arguments to `raise`."

[tests.config]               # optional
EnforcedStyle = "exploded"
```

### Running

```bash
cargo test --test tester       # all fixtures
cargo run --bin fixture_stats  # fixture stats
```

### Extracting from RuboCop

Scripts in `.agents/skills/rubocop-test-importer/scripts/`:

- `download_rubocop_specs.sh` — clones RuboCop → `/tmp/rubocop-repo` + bundle install
- `test_data_capture.rb` — monkey-patches `RuboCop::RSpec::ExpectOffense` to capture resolved test data
- `extract_via_rspec.rb` — runs specs, generates TOML

Re-sync all:

```bash
/rubocop-test-importer sync
```

Single cop / dept:

```bash
cd /tmp/rubocop-repo && bundle exec ruby \
  /Users/naveenraj/sources/devtools/ruby-fast-cop/.agents/skills/rubocop-test-importer/scripts/extract_via_rspec.rb \
  --output /Users/naveenraj/sources/devtools/ruby-fast-cop/tests/fixtures \
  [--cop Style/RaiseArgs | --department lint]
```

### AST explorer

Prism tree dumper — confirm node types before writing match arms.

```bash
cargo run --bin ast -- 'foo.bar&.baz'             # tree + source
cargo run --bin ast -- --loc 'x.nil? ? nil : x'   # + byte offsets, 1-based line:col
cargo run --bin ast -- --no-source 'def foo; end' # structure only
cargo run --bin ast -- --file path.rb             # from file
echo 'foo || bar' | cargo run --bin ast -- --stdin
```

Output = S-expression like `(call (call (local_variable_read)))`. Translate RuboCop `def_node_matcher` patterns (`(send (send $_ :nil?) :!)`) by confirming Prism names nodes the same.

## Workflows

### Autocorrect API

```rust
use crate::offense::{Correction, Edit};

// Single edit (most common)
offense.with_correction(Correction::replace(start, end, "new text".into()))
offense.with_correction(Correction::insert(offset, "text".into()))
offense.with_correction(Correction::delete(start, end))

// Multi-edit (e.g. rewrite operator + swap operands)
let correction = Correction { edits: vec![
    Edit { start_offset: a, end_offset: b, replacement: "x".into() },
    Edit { start_offset: c, end_offset: d, replacement: "y".into() },
]};
offense.with_correction(correction)
```

Applier (`src/correction.rs`) sorts edits, walks forward, skips overlaps. No re-parse. Strict tester compares `apply_corrections(source, offenses)` against the TOML `corrected` block.

### Wiring autocorrect for one cop

1. `cargo test --test tester 2>&1 | grep -B1 -A6 "{Cop/Name}.*\(emitted no Correction\|Correction mismatch\)"` — pull every failing case.
2. Open `tests/fixtures/{dept}/{cop}.toml` — read `source` + `corrected` blocks. The diff = the rewrite to produce.
3. Cross-reference RuboCop's `def autocorrect(corrector)` in `https://raw.githubusercontent.com/rubocop/rubocop/master/lib/rubocop/cop/{dept}/{name}.rb`. Translate corrector calls → `Edit { start_offset, end_offset, replacement }`.
4. Add `with_correction(...)` at offense-creation site in the cop. Use `node.location()`, `call_operator_loc()`, `message_loc()`, `keyword_loc()` for byte offsets — most return `Location`, some return `Option<Location>` (see Prism gotchas above).
5. `cargo test --test tester` — verify zero new mismatches; the cop's "emitted no Correction" / "Correction mismatch" lines should drop to 0 (or to a documented edge-case set).
6. Update `COPS.md` summary line 8 + dept row + Total row. Numbers come from `cargo test --test tester 2>&1 | grep "Corrections validated"`.

### Reference templates for autocorrect patterns

When wiring a fix surfaced by corpus parity or a regression, look at:

- `src/cops/style/even_odd.rs` — single `Correction::replace` over offense range.
- `src/cops/style/yoda_condition.rs` — multi-edit swap with optional operator flip; `Option<Location>` handling on `message_loc()`.
- `src/cops/style/not.rs` — branching correction (flip / paren-wrap / paren-preserve / simple).
- `src/cops/style/redundant_freeze.rs` — delete trailing call.
- `src/cops/style/redundant_begin.rs` — multi-line unwrap with comment preservation.

If a fix grows past one cop and ports cleanly across a shared correction shape, run agents under `isolation="worktree", run_in_background=true, mode="bypassPermissions"`. Surgical merge: cherry-pick only the cop sources, re-derive `COPS.md` / AGENTS.md from current `cargo test` output (agents branch from stale state). Worktree cleanup: `git worktree remove -f -f .agents/worktrees/{name}` + `git worktree prune` + `git branch -D {branch}`.

### Mandatory doc sync on every autocorrect commit

- **`COPS.md` line 8** — `Autocorrect progress: X / 11,219 (Y%)` and unwired-cop count.
- **`COPS.md` Summary table** — bump dept rows + Total row.
- Numbers source: `cargo test --test tester 2>&1 | grep "Corrections validated"` for total wired; per-dept failure delta for per-row counts. Total wired = 11,219 − (sum of correction failures across depts).
- This AGENTS.md "Current focus" section — bump total wired; record only the algorithmic insight, not the patch list.
- ARCHITECTURE.md only if applier shape changed.

### Investigating a single failing correction

```bash
cargo test --test tester 2>&1 | grep -B1 -A8 "Failures in.*{cop}.toml"
```

Read failing test's `corrected` block in TOML → compute byte-offset diff → adjust `Edit` ranges or replacement text → re-run.

### Re-syncing fixtures (new RuboCop release)

1. Update version in `download_rubocop_specs.sh`
2. `/rubocop-test-importer sync`
3. `cargo test --test tester` — check regressions
4. Update README.md counts

## Library API

Crate = CLI binary + library. Library embedded in e.g. `ruby-fast-lsp`.

Principles: minimal stable public API; expose source-string check functions (not just file paths); core types `serde`-serializable; no AST/parser internals exposed. CLI (`main.rs`) = thin wrapper over lib.

## Performance targets

- Parse 1000 files: < 1s
- Lint 1000 files (common cops): < 2s
- 50-100x faster than RuboCop

## Environment

- Ruby (test extraction only): `/opt/homebrew/opt/ruby/bin/ruby` (Homebrew)
- RuboCop clone: `/tmp/rubocop-repo`
- RuboCop version: v1.85.0

## References

- [RuboCop docs](https://docs.rubocop.org/rubocop/)
- [Prism](https://github.com/ruby/prism) + [ruby-prism crate](https://crates.io/crates/ruby-prism)
- [Ruff](https://github.com/astral-sh/ruff) (inspiration)
