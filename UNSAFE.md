# Unsafe Rust Audit

`ruby-fast-cop` contains no project-owned unsafe Rust.

Package lint policy:

```toml
[lints.rust]
unsafe_code = "forbid"
```

This applies to the library, product binary, and auxiliary binaries. Any new
`unsafe` block, unsafe function, or unsafe trait implementation is a compile
error in every build profile.

## Audited surface

Audit command:

```sh
rg -n '\bunsafe\s*\{|unsafe\s+fn|ptr::read|transmute' src tests --glob '*.rs'
```

Result after the audit: no matches.

Eleven avoidable operations were removed:

- `Lint/UselessOr`: two `ptr::read` copies of Prism `Node` wrappers were
  replaced by source-range propagation.
- `Lint/NumberConversion`: one `ptr::read` wrapper copy was replaced by a
  recursive borrowed-node walk.
- `Lint/DuplicateBranch`: one `ptr::read` rescue wrapper copy and five visitor
  lifetime pointer casts were replaced by owned accessor results and
  method-local Prism lifetimes.
- `Style/MinMaxComparison`: one `&str` lifetime transmute was replaced by tying
  the return lifetime to the source string.

No residual proof obligations exist in project code. Dependencies, including
`ruby-prism`, may use unsafe internally; their safety remains upstream's
responsibility and requires separate sanitizer/Miri-compatible dependency
validation before the production goal closes.
