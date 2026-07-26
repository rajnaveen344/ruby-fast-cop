# Architecture

High-level map of how `ruby-fast-cop` is wired. Complements `AGENTS.md` (conventions and current focus) and `COPS.md` (cop status).

## System overview

End-to-end flow from a file or stdin buffer to offenses (optionally autocorrected).

```mermaid
flowchart TD
    CLI["main.rs (CLI)"] --> Runner["runner — deterministic serial file walk"]
    CLI --> Stdin["stdin source + virtual path"]
    Config[".rubocop.yml"] --> CfgParser["Psych-compatible YAML/ERB pipeline<br/>→ config::Config"]
    CfgParser --> ConfigStore["runtime context cache<br/>directory → config key → config + cops"]
    ConfigStore --> Runner

    Runner --> Lib["lib::check_and_correct_file"]
    Stdin --> SourceLib["lib::check_and_correct_source_with_cops_report"]
    Lib --> Build["registry::build_from_config"]
    Build -->|"inventory::iter"| Registry[("Registration entries<br/>one per cop, link-time collected")]
    Build --> Cops["Vec&lt;Box&lt;dyn Cop&gt;&gt;"]

    Lib --> Parse["ruby_prism::parse → ParseResult"]
    Parse --> CopRunner["cops::CopRunner (single AST walk)"]
    Cops --> CopRunner
    CopRunner --> Offenses["Vec&lt;Offense&gt;"]

    Offenses -->|"-a / -A"| Safety["effective Safe + SafeAutoCorrect policy"]
    Safety --> Correct["correction::try_apply_corrections_detailed<br/>(registry-ordered, cop-atomic merge; up to 200 passes)"]
    Correct -->|"malformed edit / cycle / cap"| Failure["tool error; original file unchanged"]
    Correct --> Report["FileCorrectionReport<br/>(corrected + residual offenses)"]
    Correct --> SourceReport["SourceCorrectionReport<br/>(corrected source + offenses)"]
    Report --> Atomic["same-directory temp + atomic rename"]
    Atomic --> Lib

    Offenses --> Fmt["formatters (json / emacs)"]
    Report --> Fmt
    SourceReport --> Fmt
    Fmt --> Streams["stdout / stderr"]
```

Key points:
- **Single parse per file** — Prism runs once, all cops share the `ParseResult`.
- **Single AST walk per file** — `CopRunner` implements `ruby_prism::Visit` and fans each node out to every registered cop's relevant `check_*` method. No per-cop traversal.
- **Autocorrect is a checked fixpoint loop** — parse → run the full configured file pipeline (syntax gate, path filters, directives, peer-aware cops) → filter corrections by effective `Safe` + `SafeAutoCorrect` for `-a` → validate byte ranges/UTF-8 boundaries → collate one flattened corrector per cop in RuboCop registry order → transactionally merge cops with TreeRewriter-compatible overlap/incompatibility policy → reject syntax newly introduced into an initially clean file → repeat until stable. Repeated source or RuboCop's 200-iteration cap becomes a tool error; malformed edits never reach string slicing. Unsafe offenses remain reportable/correctable in safe mode.
- **Correction reporting is distinct from final lint state** — accepted correction-group indices preserve corrected offenses for machine formatters while residual offenses independently determine exit status.
- **File ingestion is byte-aware** — files are read as bytes before the `&str` cop boundary. UTF-8/BOM uses the direct path; valid common Ruby legacy encodings are decoded for cops, parsed through an equal-length UTF-8 magic-comment shadow so Prism offsets remain aligned, and mapped back to original encoded byte ranges for formatter output. Invalid/unknown encoding becomes mandatory fatal `Lint/Syntax`. Successful correction is re-encoded before the existing atomic writer, preserving ASCII-8BIT and Windows-31J bytes; uncommon Ruby-only codecs and non-UTF-8 stdin remain tracked compatibility gaps.
- **Stdin separates logical path from physical metadata** — `SourceCorrectionReport` returns corrected bytes without writing them. The virtual path controls config/path filtering and offense filenames, while cops receive no physical `file_path`; this keeps filename cops active without making filesystem cops inspect an unsaved buffer. Emacs-like autocorrect output appends corrected source, while JSON remains report-only.
- **File replacement is transactional** — correction finishes successfully in memory before writing a permission-preserving sibling temp file and renaming it over the canonical target; symlink paths keep the link itself intact. `Lint/ScriptPermission` adds executable bits to the referent as a filesystem correction. Correction errors leave original bytes untouched.
- **File execution is currently serial** — deterministic bounded parallelism remains a production-readiness goal.
- **Config is selected per file** — runner caches directory-to-config lookup separately from loaded effective contexts. A context owns its `Config` and config-filtered cop vector; nearest nested `.rubocop.yml` files can therefore change enabled cops and path filters within one invocation, while explicit `-c` collapses every target onto one context. Discovery observes RuboCop's cwd project-root boundary and project/HOME/XDG fallback order. Discovered nested configs receive the rootmost parent's rebased `AllCops/Exclude` only; explicit, ignore-parent, and forced-default modes select distinct behavior before context caching. Directory targets apply recognition plus global scope before execution; explicit arguments first expand `*` globs and de-duplicate absolute paths, then explicit files bypass recognition/global scope by default. `--only-recognized-file-types` and ordinary `--force-exclusion` consult the cwd config; `--ignore-parent-exclusion` switches forced exclusion to each file's config. The explicit runtime view suppresses only global exclusions, retaining shallow-merged department/cop Include/Exclude scope through lint and every correction pass.
- **Directive filtering is offense-specific and ordered** — parsed comments retain line, inline status, mode, and all/department/cop selectors. Each offense replays matching directives chronologically, so a narrower enable can reopen a broader disable and vice versa; trailing disables apply only to their physical line. `--ignore-disable-comments` bypasses this final offense filter but does not hide `Lint/CopDirectiveSyntax`, `Lint/MissingCopEnableDirective`, or `Lint/RedundantCopDisableDirective`.
- **Config loading is checked and fail-closed** — discovered, explicit, inherited local/gem, ERB, YAML, and remote errors propagate to the CLI's exit-2 boundary; no failed load silently becomes defaults. Configless runs still load RuboCop's bundled `config/default.yml`, so runtime behavior and `--show-cops` share one effective source of truth. The compiled fallback enablement/safety tables are generated from the exact locked RuboCop 1.85.0 gem, SHA-256 guarded, registry-tested, and drift-checked with `scripts/regenerate_cop_defaults.sh --check`. Target Ruby resolution happens only after inheritance/default collation: `RUBOCOP_TARGET_RUBY_VERSION`, effective config, the first upward directory containing exactly one gemspec (parsed structurally and evaluated as a RubyGems requirement), `.ruby-version`, `mise.toml`, `.tool-versions`, Bundler lockfile, then 2.7. The active RuboCop gem's `TargetRuby::KNOWN_RUBIES` drives gemspec selection and validation, preserving older bundle contracts. The same active gem supplies `config/obsoletion.yml`: warning-level aliases canonicalize, while hard renames, removals, splits, and undeclared plugin extractions fail at the exit-2 config boundary. `NewCops` and mutually exclusive default-enablement switches are validated after inheritance. After core and external registry discovery, configured cop/department names are strict by default; `--ignore-unrecognized-cops` emits RuboCop-compatible suggestions and removes unknown sections, while unique bare cop names qualify and ambiguous names fail. Since ruby-prism parses the newest grammar, the mandatory file boundary then applies the executable Ruby 2.0–4.1 compatibility matrix in `TARGET_RUBY.md` before ordinary cops or correction. ERB runs in the config directory with the inherited environment. YAML parsing validates the whole stream while selecting the first document, applies aliases/merge keys, preserves Psych's YAML 1.2 string treatment for plain `on`/`off`/`yes`/`no`, permits Ruby Regexp/Symbol tags only, warns on duplicate keys with last-value-wins behavior, and rejects malformed or non-map roots. Duplicate-key input alone uses Ruby/Psych as a compatibility conversion fallback; ordinary configs stay in-process. Inheritance starts with the derived config and folds bases in reverse order while preserving each base's YAML mapping order; arbitrary arrays use effective `inherit_mode` union semantics, nested mappings merge recursively, section-local modes shadow the root, and explicit empty arrays retain presence. Literal inherited files and gem configs must exist, while unmatched inherited globs legitimately contribute no files. Remote configs use the top-level/env-selected RuboCop cache root and interoperable MD5 filenames, a 24-hour cache, conditional refresh, atomic cache replacement, stale reuse only for RuboCop-compatible socket-resolution failure, and credential-redacted errors. One selected cache root is threaded through nested local, gem, and remote inheritance. Compiled Include/Exclude matchers—including invalid patterns—are cached per invocation and shared by Config clones; no persistent path cache is involved.

## Cop implementation architecture

How one cop goes from source file to being invoked during an AST walk.

```mermaid
flowchart LR
    subgraph File["src/cops/{dept}/foo.rs"]
        Impl["struct Foo { ... }<br/>impl Cop for Foo"]
        Reg["register_cop!(&quot;Dept/Foo&quot;, factory)"]
    end

    Reg -->|"inventory::submit!"| Inv[("link-time registry")]

    subgraph Runtime["Runtime (per file)"]
        Cfg["&Config"] --> BuildFn["registry::build_from_config"]
        Inv --> BuildFn
        BuildFn -->|"filter enabled → call factory"| Instances["Vec&lt;Box&lt;dyn Cop&gt;&gt;"]

        AST["Prism AST"] --> Walker["CopRunner::visit_*"]
        Instances --> Walker
        Walker -->|"dispatch by node kind"| CheckFns["cop.check_call / check_def / check_if / ..."]
        CheckFns -->|"&CheckContext"| Ctx[["source, filename,<br/>ruby_version,<br/>location helpers"]]
        CheckFns --> Off["Vec&lt;Offense&gt; (+ optional Correction)"]
    end
```

### The `Cop` trait (current surface)

Declared in `src/cops/mod.rs`. Each cop overrides only the `check_*` methods relevant to its node kinds — the rest default to empty `Vec<Offense>`. `CopRunner` dispatches once per node per cop during the shared walk.

Typical shapes:
- **Pattern cop** (`Style/RedundantFreeze`) — implements `check_call` only, matches method name, returns offense.
- **Scope-aware cop** (`Lint/UselessAssignment`) — implements `check_program`, spins up its own inner `Visit` walker with scope/branch state (uses `helpers::variable_force`).
- **Whole-file cop** (`Layout/LineLength`) — implements `check_program`, scans source by line rather than AST.

### Registration (`inventory`-backed)

```rust
// At the bottom of every cop file:
crate::register_cop!("Style/RedundantFreeze", |cfg| {
    let frozen_by_default = cfg.get_cop_config("Style/RedundantFreeze")
        .and_then(|c| c.raw.get("AllCopsStringLiteralsFrozenByDefault"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    Some(Box::new(RedundantFreeze::with_config(frozen_by_default)))
});
```

`inventory::collect!(Registration)` in `src/cops/registry.rs` harvests every `submit!` at link time. `build_from_config` iterates, filters via `config.is_cop_enabled(name)`, and calls the factory. Three public entry points:

| Function | Use |
|---|---|
| `registry::build_from_config(&Config)` | Production — only enabled cops, config-applied |
| `registry::build_one(name, &Config)` | Test/--only harness — single cop |
| `registry::all_with_defaults()` | `cops::all()` — every cop with `Config::default()` |

Adding a cop touches exactly one file (`src/cops/{dept}/{name}.rs`) + one `pub use` in `{dept}/mod.rs` + flipping `implemented = true` in the TOML fixture. No `lib.rs` or `mod.rs::all()` edits.

## Shared infrastructure

Keep these mental models when reading/writing cops:

```mermaid
flowchart TD
    subgraph Helpers["src/helpers/"]
        Source["source.rs<br/>line/col, comment scan, chaining"]
        Escape["escape.rs<br/>string/regex escapes"]
        Access["access_modifier.rs"]
        Allowed["allowed_methods.rs<br/>(AllowedMethods/Patterns)"]
        VF["variable_force/<br/>scope → variable → assignment → branch"]
        NodeMatch["node_match.rs<br/>pattern predicates (m::is_*)"]
        CodeLen["code_length.rs"]
    end

    subgraph Core["src/"]
        Offense["offense.rs<br/>Offense / Location / Edit / Correction"]
        Correction["correction.rs<br/>atomic correction groups, forward walk, skip overlaps"]
        Config["config/<br/>Config, CopConfig, inheritance"]
    end

    Helpers --> Cops["cops/*"]
    Offense --> Cops
    Correction --> Offense
    Config --> Cops
```

- **`CheckContext`** — the single thing every `check_*` method gets. Holds `source`, `filename`, `target_ruby_version`, and location helpers (`line_of`, `col_of`, `line_start`, `offense_with_range`). Mirrors RuboCop's `RangeHelp` / `Alignment` mixins.
- **`helpers::variable_force/`** — port of RuboCop's `Cop::VariableForce` (scope analyzer for useless/shadowed/unused assignment cops). Mirrors Ruby module file layout.
- **`helpers::node_match`** (`m::*` predicates) — small pattern helpers translating RuboCop's `def_node_matcher` patterns into Rust.

## Testing pipeline

```mermaid
flowchart LR
    RuboCop["RuboCop RSpec suite<br/>(cloned to /tmp/rubocop-repo)"] -->|"monkey-patch expect_offense"| Capture["test_data_capture.rb"]
    Capture --> Extract["extract_via_rspec.rb"]
    Extract --> Fixtures[("tests/fixtures/{dept}/{cop}.toml<br/>606 files, ~28k cases")]

    Fixtures --> Tester["tests/tester.rs"]
    Tester -->|"build cop via registry"| Impl["Rust cop impl"]
    Impl --> Result["Actual offenses + corrections"]
    Tester -->|"diff vs expected"| Report["pass / fail report"]
```

One TOML file per cop. `tester.rs` is cop-agnostic — it discovers fixtures, builds cops by name via `registry::build_one`, diffs offenses + corrected source.

## Where this document should be updated

Any time the following change, update this file:
- New top-level module in `src/` or department in `src/cops/`
- New trait/type in the public runtime surface (`Cop`, `CheckContext`, `Offense`, `Correction`)
- Registration mechanism (currently `inventory` + `register_cop!`)
- Autocorrect pipeline shape (iteration count, conflict strategy, entry points)
- Shared helper added to `src/helpers/` that multiple cops depend on
- Testing pipeline (fixture format, tester dispatch, extraction scripts)

If a change only touches a single cop's internals, it does **not** belong here — document it inline or in `CLAUDE.md`.
