# Target Ruby compatibility

`ruby-fast-cop` accepts the same target Ruby releases as the active RuboCop
bundle. It reads that bundle's `RuboCop::TargetRuby::KNOWN_RUBIES`, so an older
project remains constrained by its declared RuboCop contract:

| RuboCop | Recognized target Ruby versions |
| --- | --- |
| 1.57.2 | 2.0–3.3 |
| 1.82.1 | 2.0–3.4, 4.0 |
| 1.85.0+ | 2.0–3.4, 4.0–4.1 |

## Discovery precedence

The first available source wins:

1. `RUBOCOP_TARGET_RUBY_VERSION`
2. Effective `AllCops/TargetRubyVersion`
3. The first ancestor containing exactly one `.gemspec`
4. `.ruby-version`
5. `mise.toml`
6. `.tool-versions`
7. `Gemfile.lock`, then `gems.locked`
8. RuboCop's default, Ruby 2.7

Gemspec discovery parses the first `required_ruby_version=` assignment. Static
strings, string arrays, and `Gem::Requirement.new` string/frozen-string/array
forms use RubyGems comparison semantics. The first Ruby known to the active
RuboCop that satisfies the requirement at patch level `.99` becomes the target.

## Syntax boundary matrix

Prism parses the newest Ruby grammar. Before cops or corrections run,
`ruby-fast-cop` adds RuboCop-compatible target-version checks for syntax that
Prism would otherwise accept under an older target.

| First Ruby | Version-discriminating syntax covered by the executable matrix |
| --- | --- |
| 2.0 | Baseline supported grammar |
| 2.1 | Required keyword arguments; rational/imaginary literals |
| 2.2 | Quoted hash labels |
| 2.3 | Safe navigation; squiggly heredocs |
| 2.4 | No new mainstream syntax boundary; baseline regression case |
| 2.5 | `rescue` directly in a `do` block |
| 2.6 | `rescue` directly in a lambda `do`; endless ranges |
| 2.7 | Beginless ranges; `...` argument forwarding; pattern matching |
| 3.0 | Endless methods; rightward assignment; find patterns |
| 3.1 | Hash value omission; anonymous block forwarding; pin expressions |
| 3.2 | Anonymous rest and keyword-rest forwarding |
| 3.3 | Prism-backed target profile; prior syntax remains accepted |
| 3.4 | Prism 3.4 target profile; prior syntax remains accepted |
| 4.0 | Leading-line logical continuation; command calls in composed endless methods |
| 4.1 | Prism 4.1 target profile |

The integration matrix rejects each listed form under the immediately preceding
target and accepts it at the first supported target. It also runs a baseline
program under all 15 target versions. Prism semantic diagnostics that RuboCop
does not expose as `Lint/Syntax`, such as class-body `return`, are normalized at
the file boundary.

Malformed-source diagnostics still come from Prism and retain the existing
RuboCop normalization for recovery ranges, EOF diagnostics, and formatter
locations. Low-level single-cop source APIs intentionally remain permissive for
context-dependent fragments imported from RuboCop specs; mandatory target
syntax enforcement occurs in the file/CLI pipeline.
