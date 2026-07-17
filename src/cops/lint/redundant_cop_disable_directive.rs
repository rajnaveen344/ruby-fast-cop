//! Lint/RedundantCopDisableDirective cop
//!
//! Emits an offense for each `# rubocop:disable` (or `:todo`) directive where
//! the named cop(s) do not in fact need silencing within the directive's range.
//!
//! Ported from: https://github.com/rubocop/rubocop/blob/master/lib/rubocop/cop/lint/redundant_cop_disable_directive.rb
//!
//! Unlike every other cop, this one needs *peer offense data* to decide whether
//! a directive actually silences something. The runtime runs every other cop
//! first, then feeds the resulting offenses via `CheckContext::peer_offenses`.
//! When running in isolation (e.g. a fixture test invoking only this cop), any
//! offenses that RuboCop's own specs mock via `FakeLocation` must be supplied
//! through the fixture's `peer_offenses` field.

use crate::cops::{CheckContext, Cop};
use crate::offense::{Correction, Edit, Offense, Severity};
use std::collections::{HashMap, HashSet};

const COP_NAME: &str = "Lint/RedundantCopDisableDirective";

/// Built-in departments that RuboCop ships with.
const KNOWN_DEPARTMENTS: &[&str] = &[
    "Bundler",
    "Gemspec",
    "Layout",
    "Lint",
    "Metrics",
    "Migration",
    "Naming",
    "Security",
    "Style",
    // Common third-party departments referenced in fixtures.
    "Rails",
    "Rake",
    "Minitest",
    "RSpec",
    "Performance",
    "Thread",
    "Capybara",
    "FactoryBot",
];

pub struct RedundantCopDisableDirective {
    /// Cops the user explicitly disabled in config (`Enabled: false`).
    disabled_in_config: HashSet<String>,
    /// Departments the user explicitly disabled in config.
    disabled_depts_in_config: HashSet<String>,
    /// Known cop names (from the registry snapshot + common extras).
    known_cops: HashSet<String>,
    /// Third-party cops RuboCop may run but ruby-fast-cop cannot verify.
    external_cops: HashSet<String>,
    /// Targets explicitly excluded from this CLI run.
    runtime_except: HashSet<String>,
}

impl RedundantCopDisableDirective {
    pub fn new(
        disabled_in_config: HashSet<String>,
        disabled_depts_in_config: HashSet<String>,
        known_cops: HashSet<String>,
        external_cops: HashSet<String>,
        runtime_except: HashSet<String>,
    ) -> Self {
        Self {
            disabled_in_config,
            disabled_depts_in_config,
            known_cops,
            external_cops,
            runtime_except,
        }
    }
}

// ── Directive parsing ─────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
struct DirName {
    name: String,
    /// Byte offset in the source where the name starts.
    start: usize,
}

#[derive(Debug)]
struct Directive {
    /// `disable` / `enable` (we treat `todo` as `disable` per RuboCop).
    enable: bool,
    /// True if the directive wrote `all` (applies to every cop).
    is_all: bool,
    /// Full comment start offset in source (position of the leading `#`).
    comment_start: usize,
    /// End offset (exclusive) of the directive proper — excludes trailing free-text.
    comment_end: usize,
    /// Cop names in the directive (excluding `all`).
    names: Vec<DirName>,
    /// Line number (1-based) of the directive.
    line: u32,
    /// Whether this directive is on an inline comment (code preceded `#` on the same line).
    inline: bool,
}

/// Scan all directive comments in source.
fn scan_directives(src: &str) -> Vec<Directive> {
    let mut out = Vec::new();
    let bytes = src.as_bytes();
    let mut line: u32 = 1;
    let mut pos: usize = 0;
    while pos <= bytes.len() {
        let line_start = pos;
        let mut line_end = line_start;
        while line_end < bytes.len() && bytes[line_end] != b'\n' {
            line_end += 1;
        }
        let line_text = &src[line_start..line_end];
        if let Some(rel_hash) = find_comment_hash(line_text) {
            let comment_start_abs = line_start + rel_hash;
            let comment_text = &src[comment_start_abs..line_end];
            // True inline: actual non-whitespace code precedes `#` on the line.
            let is_inline = line_text[..rel_hash]
                .bytes()
                .any(|b| b != b' ' && b != b'\t');
            if let Some(mut dir) = parse_directive(comment_text, comment_start_abs, line, rel_hash)
            {
                dir.inline = is_inline;
                out.push(dir);
            } else {
                // Retry: look for a later `# rubocop` fragment inside the comment body
                // to handle `# not a directive # rubocop:disable X`.
                let cb = comment_text.as_bytes();
                let mut k = 1;
                while k < cb.len() {
                    if cb[k] == b'#' {
                        let inner_rel = rel_hash + k;
                        let inner_inline = line_text[..inner_rel]
                            .bytes()
                            .any(|b| b != b' ' && b != b'\t');
                        if let Some(mut dir) = parse_directive(
                            &comment_text[k..],
                            comment_start_abs + k,
                            line,
                            inner_rel,
                        ) {
                            dir.inline = inner_inline;
                            out.push(dir);
                            break;
                        }
                    }
                    k += 1;
                }
            }
        }
        if line_end >= bytes.len() {
            break;
        }
        pos = line_end + 1;
        line += 1;
    }
    out
}

/// Find the first `#` on the line that starts an actual comment (not inside a string).
fn find_comment_hash(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut in_s: Option<u8> = None;
    while i < bytes.len() {
        let c = bytes[i];
        if let Some(q) = in_s {
            if c == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if c == q {
                in_s = None;
            }
            i += 1;
            continue;
        }
        match c {
            b'"' | b'\'' | b'`' => in_s = Some(c),
            b'#' => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

fn parse_directive(text: &str, abs_start: usize, line: u32, rel_hash: usize) -> Option<Directive> {
    let bytes = text.as_bytes();
    if bytes.is_empty() || bytes[0] != b'#' {
        return None;
    }
    let mut p = 1;
    skip_ws(bytes, &mut p);
    if !text[p..].starts_with("rubocop") {
        return None;
    }
    p += "rubocop".len();
    let after_rubocop = p;
    skip_ws(bytes, &mut p);
    let spaced_before_colon = p > after_rubocop;
    if p >= bytes.len() || bytes[p] != b':' {
        return None;
    }
    p += 1;
    let after_colon = p;
    skip_ws(bytes, &mut p);
    if !spaced_before_colon && p > after_colon {
        return None;
    }
    let mode_start = p;
    while p < bytes.len() && bytes[p].is_ascii_alphabetic() {
        p += 1;
    }
    let mode = &text[mode_start..p];
    let enable = match mode {
        "enable" => true,
        "disable" | "todo" => false,
        _ => return None,
    };
    skip_ws(bytes, &mut p);

    let mut names = Vec::new();
    let mut is_all = false;
    let mut directive_end_in_text = p;
    loop {
        skip_ws(bytes, &mut p);
        if p >= bytes.len() {
            break;
        }
        let s = p;
        while p < bytes.len() && is_name_char(bytes[p]) {
            p += 1;
        }
        if s == p {
            break;
        }
        let name = &text[s..p];
        if name.ends_with('/') || (p < bytes.len() && bytes[p] == b':') {
            return None;
        }
        if name == "all" {
            is_all = true;
        } else {
            names.push(DirName {
                name: name.to_string(),
                start: abs_start + s,
            });
        }
        directive_end_in_text = p;
        skip_ws(bytes, &mut p);
        if p < bytes.len() && bytes[p] == b',' {
            p += 1;
            continue;
        }
        break;
    }

    let directive_end_abs = abs_start + directive_end_in_text;
    // `inline` placeholder — overridden in scan_directives after parse_directive returns.
    let inline = rel_hash > 0;

    Some(Directive {
        enable,
        is_all,
        comment_start: abs_start,
        comment_end: directive_end_abs,
        names,
        line,
        inline,
    })
}

fn skip_ws(bytes: &[u8], p: &mut usize) {
    while *p < bytes.len() && matches!(bytes[*p], b' ' | b'\t') {
        *p += 1;
    }
}

fn is_name_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'/' || b == b'_'
}

/// Canonicalize a cop token — strip trailing `,`, normalize abbreviated bare names
/// (like `MethodLength` → `Metrics/MethodLength`) against the known-cop set.
fn canonical_cop(raw: &str, known: &HashSet<String>) -> Option<String> {
    if raw.contains('/') {
        if known.contains(raw) {
            return Some(raw.to_string());
        }
        // case-insensitive match
        let lower = raw.to_lowercase();
        for k in known {
            if k.to_lowercase() == lower {
                return Some(k.clone());
            }
        }
        return None;
    }
    // bare name: find the unique qualified form in known
    for k in known {
        if let Some((_, name)) = k.split_once('/') {
            if name == raw {
                return Some(k.clone());
            }
        }
    }
    None
}

// ── Cop impl ───────────────────────────────────────────────────────────────────

impl Cop for RedundantCopDisableDirective {
    fn name(&self) -> &'static str {
        COP_NAME
    }

    fn severity(&self) -> Severity {
        Severity::Warning
    }

    fn check_program(&self, _node: &ruby_prism::ProgramNode, ctx: &CheckContext) -> Vec<Offense> {
        let src = ctx.source;
        if !src.contains("rubocop") {
            return vec![];
        }
        let directives = scan_directives(src);
        if directives.is_empty() {
            return vec![];
        }

        // ── Build per-cop disable ranges ────────────────────────────────────
        // For each disable directive, compute `[start_line..end_line]` (inclusive of end).
        // end_line is set by a subsequent `enable` of the same cop or `enable all`,
        // else u32::MAX (open to EOF).
        //
        // We maintain a per-cop "currently-active directive index" so we can close it.

        let mut per_cop_ranges: HashMap<String, Vec<(usize, u32, u32)>> = HashMap::new(); // cop -> (directive_idx, start, end)
        let mut all_ranges: Vec<(usize, u32, u32)> = Vec::new(); // (directive_idx, start, end)
        let mut active_cop: HashMap<String, usize> = HashMap::new(); // cop -> index into per_cop_ranges[cop]
        let mut active_all: Option<usize> = None;
        // Track cops explicitly enabled at some point — used to suppress "already disabled" for re-disables.
        let mut previously_enabled_cops: HashSet<String> = HashSet::new();
        // Per-directive snapshot of `previously_enabled_cops` as it stood JUST BEFORE
        // that directive was processed. Used so redundancy checks at directive i
        // only see enables that came before i, not later in the file.
        let mut enabled_before: Vec<HashSet<String>> = Vec::with_capacity(directives.len());

        for (idx, dir) in directives.iter().enumerate() {
            enabled_before.push(previously_enabled_cops.clone());
            let effective = dir.line;
            if dir.enable {
                if dir.is_all {
                    // Close every open range at this line.
                    if let Some(ai) = active_all.take() {
                        all_ranges[ai].2 = dir.line;
                    }
                    for (cop, ri) in active_cop.drain().collect::<Vec<_>>() {
                        per_cop_ranges.get_mut(&cop).unwrap()[ri].2 = dir.line;
                        previously_enabled_cops.insert(cop);
                    }
                } else {
                    for n in &dir.names {
                        if let Some(ri) = active_cop.remove(&n.name) {
                            per_cop_ranges.get_mut(&n.name).unwrap()[ri].2 = dir.line;
                        }
                        previously_enabled_cops.insert(n.name.clone());
                    }
                }
            } else {
                if dir.is_all {
                    if dir.inline {
                        let new_idx = all_ranges.len();
                        all_ranges.push((idx, effective, dir.line));
                        continue;
                    }
                    // `disable all` splits every open per-cop range at this line.
                    // Close each at dir.line, reopen at dir.line.
                    let open: Vec<(String, usize)> =
                        active_cop.iter().map(|(k, v)| (k.clone(), *v)).collect();
                    for (cop, ri) in open {
                        per_cop_ranges.get_mut(&cop).unwrap()[ri].2 = dir.line;
                        let v = per_cop_ranges.get_mut(&cop).unwrap();
                        let new_idx = v.len();
                        v.push((idx, dir.line, u32::MAX));
                        active_cop.insert(cop, new_idx);
                    }
                    let new_idx = all_ranges.len();
                    all_ranges.push((idx, effective, u32::MAX));
                    active_all = Some(new_idx);
                } else {
                    for n in &dir.names {
                        let v = per_cop_ranges.entry(n.name.clone()).or_default();
                        let new_idx = v.len();
                        let end = if dir.inline { dir.line } else { u32::MAX };
                        v.push((idx, effective, end));
                        if !dir.inline {
                            active_cop.entry(n.name.clone()).or_insert(new_idx);
                        }
                    }
                }
            }
        }

        // ── Classify each directive's names ─────────────────────────────────
        // Step 1: Determine, per (directive_idx, cop_name), whether the cop in this
        // directive is "redundant" (no peer offense covered in this directive's range
        // AND the cop isn't already-disabled-by-prior-directive).

        // Build a lookup from directive_idx+cop -> (start, end) for redundancy checks.
        // Also compute "already disabled" for back-to-back / dept-umbrella cases.

        let mut per_dir_redundant: HashMap<usize, Vec<DirName>> = HashMap::new();
        let mut per_dir_all_redundant: HashMap<usize, bool> = HashMap::new();

        // Helper: does any peer offense with cop_name matching `pred` fall in [start..=end]?
        let peer_hit_for = |pred: &dyn Fn(&str) -> bool, start: u32, end: u32| -> bool {
            ctx.peer_offenses.iter().any(|o| {
                let line = o.location.line;
                line >= start && line <= end && pred(&o.cop_name)
            })
        };

        // Pre-compute "active-at-or-before-directive" covering set per directive.
        // For each directive D at index i, an "umbrella" cop C is actively disabled from
        // some earlier directive at this line iff C or its dept is in any range with
        // start <= D.line and end >= D.line AND the earlier directive's idx < i.
        // We use this for "already disabled" detection.

        for (idx, dir) in directives.iter().enumerate() {
            if dir.enable {
                continue;
            }
            // Self-silencing by active prior directive covering THIS cop.
            // If any prior-active directive silences `COP_NAME` at `dir.line`,
            // we emit nothing.
            let self_silenced_by_prior = {
                let covers_us = per_cop_ranges
                    .get(COP_NAME)
                    .map(|v| {
                        v.iter()
                            .any(|(di, s, e)| *di < idx && *s <= dir.line && *e >= dir.line)
                    })
                    .unwrap_or(false)
                    || all_ranges
                        .iter()
                        .any(|(di, s, e)| *di < idx && *s <= dir.line && *e >= dir.line);
                covers_us
            };
            // If the directive itself lists our cop, skip (user declares intent to silence us).
            let self_listed = dir.names.iter().any(|n| n.name == COP_NAME);
            if self_silenced_by_prior || self_listed {
                continue;
            }

            if dir.is_all {
                // `all` is redundant if no peer offense falls in its range at all.
                let range = all_ranges
                    .iter()
                    .find(|(di, _, _)| *di == idx)
                    .map(|(_, s, e)| (*s, *e))
                    .unwrap_or((dir.line, u32::MAX));
                let has_any = ctx
                    .peer_offenses
                    .iter()
                    .any(|o| o.location.line >= range.0 && o.location.line <= range.1);
                // RuboCop also suppresses `all` when a later specific disable follows,
                // because the specific one will catch redundancy if applicable.
                // We approximate: look for any later directive starting at range.end + 1
                // for some specific cop — but simpler: just use the has_any check.
                if !has_any {
                    per_dir_all_redundant.insert(idx, true);
                }
                continue;
            }

            // Per-cop redundancy in this directive.
            let mut redundant_names: Vec<DirName> = Vec::new();
            // Departments mentioned in THIS directive (those directly disable a whole dept).
            let depts_in_dir: HashSet<String> = dir
                .names
                .iter()
                .filter(|n| !n.name.contains('/') && KNOWN_DEPARTMENTS.contains(&n.name.as_str()))
                .map(|n| n.name.clone())
                .collect();

            // Depts covered by a prior active directive at dir.line (umbrella).
            let mut umbrella_depts: HashSet<String> = HashSet::new();
            for d in KNOWN_DEPARTMENTS.iter() {
                if let Some(v) = per_cop_ranges.get(*d) {
                    if v.iter()
                        .any(|(di, s, e)| *di < idx && *s <= dir.line && *e >= dir.line)
                    {
                        umbrella_depts.insert((*d).to_string());
                    }
                }
            }

            for n in &dir.names {
                if self.external_cop_or_dept(&n.name) {
                    continue;
                }

                // Unknown/misspelled — always redundant.
                let known = self.known_cops.contains(&n.name)
                    || KNOWN_DEPARTMENTS.contains(&n.name.as_str())
                    || canonical_cop(&n.name, &self.known_cops).is_some();
                if !known {
                    redundant_names.push(n.clone());
                    continue;
                }

                // Re-disabling a cop after an explicit `enable` is always legitimate —
                // this mirrors RuboCop's `expected_final_disable?` exception which treats
                // a final disable of a config-disabled cop as intentional.
                if enabled_before[idx].contains(&n.name) {
                    continue;
                }

                // Determine this (idx,cop) range.
                let range = if let Some(v) = per_cop_ranges.get(&n.name) {
                    v.iter()
                        .find(|(di, _, _)| *di == idx)
                        .map(|(_, s, e)| (*s, *e))
                } else {
                    None
                }
                .unwrap_or((dir.line, u32::MAX));

                if range.1 == u32::MAX
                    && has_source_after_directive(src, dir.line)
                    && self.disabled_by_config(&n.name)
                {
                    continue;
                }

                let is_dept = !n.name.contains('/') && KNOWN_DEPARTMENTS.contains(&n.name.as_str());

                // "Already disabled by previous directive / dept umbrella":
                // - For a qualified cop `Dept/Name`: redundant if `Dept/Name` is actively
                //   disabled by a prior directive, OR `Dept` is actively disabled by
                //   a prior directive OR is in THIS directive (dept-covers-cop-in-same-line).
                //   Exception: if we previously `enable`d this cop, the re-disable is legitimate.
                // - For a department `Dept`: redundant if `Dept` is actively disabled by a
                //   prior directive. Being covered by `all` is OK: explicit dept disable
                //   may be legitimate after an all-disable.
                let already_covered = if is_dept {
                    umbrella_depts.contains(&n.name)
                } else if let Some((dept, _)) = n.name.split_once('/') {
                    let prior_same_cop = per_cop_ranges.get(&n.name).map_or(false, |v| {
                        v.iter()
                            .any(|(di, s, e)| *di < idx && *s <= dir.line && *e >= dir.line)
                    });
                    let prior_dept = umbrella_depts.contains(dept);
                    let same_line_dept = depts_in_dir.contains(dept);
                    let prev_enabled = enabled_before[idx].contains(&n.name);
                    (prior_same_cop || prior_dept || same_line_dept) && !prev_enabled
                } else {
                    false
                };

                if already_covered {
                    redundant_names.push(n.clone());
                    continue;
                }

                // Peer-offense check.
                let pred: Box<dyn Fn(&str) -> bool> = if is_dept {
                    let d = n.name.clone();
                    Box::new(move |c: &str| c.starts_with(&format!("{}/", d)))
                } else {
                    // Canonicalize abbreviated bare name to `Dept/Name` if possible.
                    let nm =
                        canonical_cop(&n.name, &self.known_cops).unwrap_or_else(|| n.name.clone());
                    Box::new(move |c: &str| c == nm)
                };
                if !peer_hit_for(&pred, range.0, range.1) {
                    redundant_names.push(n.clone());
                }
            }

            if !redundant_names.is_empty() {
                per_dir_redundant.insert(idx, redundant_names);
            }
        }

        // ── Emit offenses ────────────────────────────────────────────────────
        let src = ctx.source;
        let src_bytes = src.as_bytes();
        let mut offenses = Vec::new();
        for (idx, dir) in directives.iter().enumerate() {
            if dir.enable {
                continue;
            }
            if dir.is_all {
                if per_dir_all_redundant.get(&idx).copied().unwrap_or(false) {
                    let correction = make_whole_directive_correction(src, src_bytes, dir);
                    offenses.push(
                        ctx.offense_with_range(
                            COP_NAME,
                            "Unnecessary disabling of all cops.",
                            Severity::Warning,
                            dir.comment_start,
                            dir.comment_end,
                        )
                        .with_correction(correction),
                    );
                }
                continue;
            }

            let redundant = match per_dir_redundant.remove(&idx) {
                Some(r) => r,
                None => continue,
            };

            // Combined offense when ALL listed names are redundant.
            // Range spans whole directive; message lists all cop parts sorted alphabetically.
            if redundant.len() == dir.names.len() {
                let mut sorted: Vec<&DirName> = redundant.iter().collect();
                sorted.sort_by(|a, b| a.name.cmp(&b.name));
                let parts: Vec<String> = sorted
                    .iter()
                    .map(|n| self.format_cop_part(&n.name))
                    .collect();
                let msg = format!("Unnecessary disabling of {}.", parts.join(", "));
                let correction = make_whole_directive_correction(src, src_bytes, dir);
                offenses.push(
                    ctx.offense_with_range(
                        COP_NAME,
                        &msg,
                        Severity::Warning,
                        dir.comment_start,
                        dir.comment_end,
                    )
                    .with_correction(correction),
                );
            } else {
                // Per-name offenses for just the redundant ones.
                // Build aggregate correction (all redundant deletions as one Correction) and
                // attach only to the first offense; other offenses have no correction to avoid
                // overlapping edit conflicts in the single-pass applier.
                let aggregate =
                    make_aggregate_deletion_correction(src_bytes, &dir.names, &redundant);
                for (i, n) in redundant.iter().enumerate() {
                    let part = self.format_cop_part(&n.name);
                    let msg = format!("Unnecessary disabling of {}.", part);
                    let name_end = n.start + n.name.len();
                    let offense = ctx.offense_with_range(
                        COP_NAME,
                        &msg,
                        Severity::Warning,
                        n.start,
                        name_end,
                    );
                    offenses.push(if i == 0 {
                        offense.with_correction(aggregate.clone())
                    } else {
                        offense
                    });
                }
            }
        }

        offenses
    }
}

impl RedundantCopDisableDirective {
    /// Produce the `` `Cop/Name` `` / `` `Dept` department `` / `` `X` (unknown cop) `` /
    /// `` `X` (did you mean `Y`?) `` fragment used in messages.
    fn format_cop_part(&self, raw: &str) -> String {
        if let Some((dept, _)) = raw.split_once('/') {
            if KNOWN_DEPARTMENTS.contains(&dept) {
                if self.known_cops.contains(raw) {
                    return format!("`{}`", raw);
                }
                if let Some(sugg) = self.nearest_cop(raw) {
                    return format!("`{}` (did you mean `{}`?)", raw, sugg);
                }
                return format!("`{}` (unknown cop)", raw);
            }
            if let Some(sugg) = self.nearest_cop(raw) {
                return format!("`{}` (did you mean `{}`?)", raw, sugg);
            }
            return format!("`{}` (unknown cop)", raw);
        }
        if KNOWN_DEPARTMENTS.contains(&raw) {
            return format!("`{}` department", raw);
        }
        // Bare, not a department: if we can canonicalize to a known cop, emit that.
        if let Some(canon) = canonical_cop(raw, &self.known_cops) {
            return format!("`{}`", canon);
        }
        if let Some(sugg) = self.nearest_cop(raw) {
            return format!("`{}` (did you mean `{}`?)", raw, sugg);
        }
        format!("`{}` (unknown cop)", raw)
    }

    fn nearest_cop(&self, raw: &str) -> Option<String> {
        if self.known_cops.is_empty() {
            return None;
        }
        let mut best: Option<(usize, &String)> = None;
        let lower = raw.to_lowercase();
        for k in &self.known_cops {
            let d = levenshtein(&lower, &k.to_lowercase());
            if best.map_or(true, |(bd, _)| d < bd) {
                best = Some((d, k));
            }
        }
        let (d, name) = best?;
        if d <= (raw.len() / 2).max(3) {
            Some(name.clone())
        } else {
            None
        }
    }

    fn external_cop_or_dept(&self, raw: &str) -> bool {
        if self.runtime_except.iter().any(|selector| {
            selector == raw
                || raw
                    .strip_prefix(selector)
                    .is_some_and(|suffix| suffix.starts_with('/'))
        }) {
            return false;
        }

        if self.external_cops.contains(raw) {
            return true;
        }

        let raw_lower = raw.to_lowercase();
        if self
            .external_cops
            .iter()
            .any(|cop| cop.to_lowercase() == raw_lower)
        {
            return true;
        }

        let Some(dept) = raw.split_once('/').map(|(dept, _)| dept).or(Some(raw)) else {
            return false;
        };
        if is_core_department(dept) {
            return false;
        }

        let dept_prefix = format!("{}/", dept).to_lowercase();
        self.external_cops
            .iter()
            .any(|cop| cop.to_lowercase().starts_with(&dept_prefix))
            || KNOWN_DEPARTMENTS.contains(&dept)
    }

    fn disabled_by_config(&self, raw: &str) -> bool {
        if self.disabled_in_config.contains(raw) {
            return true;
        }
        if let Some(canon) = canonical_cop(raw, &self.known_cops) {
            if self.disabled_in_config.contains(&canon) {
                return true;
            }
        }
        let dept = raw.split_once('/').map(|(dept, _)| dept).unwrap_or(raw);
        self.disabled_depts_in_config.contains(dept)
    }
}

fn has_source_after_directive(src: &str, line: u32) -> bool {
    src.lines()
        .enumerate()
        .skip(line as usize)
        .any(|(_, text)| !text.trim().is_empty())
}

fn is_core_department(name: &str) -> bool {
    matches!(
        name,
        "Bundler"
            | "Gemspec"
            | "Layout"
            | "Lint"
            | "Metrics"
            | "Migration"
            | "Naming"
            | "Security"
            | "Style"
    )
}

/// Compute deletion correction for a whole directive (all names redundant).
///
/// Non-inline: delete `comment_start..end_of_line+1` (the whole comment line incl. \n).
///   Special: if at file start (offset 0) and next line after comment is blank,
///   also delete that blank line.
/// Inline: delete preceding whitespace + directive range (comment_start..comment_end).
fn make_whole_directive_correction(src: &str, src_bytes: &[u8], dir: &Directive) -> Correction {
    if dir.inline {
        // Delete whitespace before # and the directive itself.
        let ws_start = {
            let mut p = dir.comment_start;
            while p > 0 && src_bytes[p - 1] == b' ' {
                p -= 1;
            }
            p
        };
        // If free text follows directive_end (comment_end), keep # + free text.
        // Free text: everything after comment_end up to end of line.
        let line_end = {
            let mut p = dir.comment_end;
            while p < src_bytes.len() && src_bytes[p] != b'\n' {
                p += 1;
            }
            p
        };
        let free_text = &src[dir.comment_end..line_end];
        if !free_text.trim().is_empty() {
            // Keep `#` and free text after directive. Only delete the directive body after `#`.
            // e.g. `do_something # rubocop:disable Metrics/ClassLength - note`
            //   → `do_something # - note`
            // Delete from comment_start+1 to comment_end (` rubocop:disable ...`)
            let edits = vec![Edit {
                start_offset: dir.comment_start + 1,
                end_offset: dir.comment_end,
                replacement: "".into(),
            }];
            Correction { edits }
        } else {
            Correction::delete(ws_start, dir.comment_end)
        }
    } else {
        // Non-inline: delete the whole comment line (from line start through trailing \n).
        // Line start: position just after the preceding \n (or 0 if first line).
        let line_start = {
            let mut p = dir.comment_start;
            while p > 0 && src_bytes[p - 1] != b'\n' {
                p -= 1;
            }
            p
        };
        // Find the \n that ends the comment line.
        let newline_pos = {
            let mut p = dir.comment_end;
            while p < src_bytes.len() && src_bytes[p] != b'\n' {
                p += 1;
            }
            p // points at \n or src_bytes.len() if no trailing newline
        };
        // del_end = position after the \n (consumes the newline too)
        let line_end = if newline_pos < src_bytes.len() {
            newline_pos + 1
        } else {
            newline_pos
        };

        let mut del_end = line_end;

        // Special handling when the comment is at the start of the file:
        // - If this is the LAST content (line_end == src_bytes.len()), keep the \n
        //   so the result is "\n" rather than "".
        // - If followed by a blank line AND real content after, consume one extra blank.
        if line_start == 0 {
            if line_end == src_bytes.len() {
                // Only content: keep trailing \n
                del_end = newline_pos; // don't consume the \n
            } else if line_end < src_bytes.len() && src_bytes[line_end] == b'\n' {
                // Followed by blank line: check for real content after
                let mut scan = line_end + 1;
                while scan < src_bytes.len() && src_bytes[scan] == b'\n' {
                    scan += 1;
                }
                if scan < src_bytes.len() {
                    del_end = line_end + 1; // consume one extra blank line
                }
            }
        }

        Correction::delete(line_start, del_end)
    }
}

/// Compute aggregate deletion correction for multiple redundant names in a directive.
/// Groups consecutive redundant runs and emits one edit per run to avoid overlap.
fn make_aggregate_deletion_correction(
    src_bytes: &[u8],
    all_names: &[DirName],
    redundant: &[DirName],
) -> Correction {
    let red_starts: std::collections::HashSet<usize> = redundant.iter().map(|n| n.start).collect();
    let n = all_names.len();
    let mut edits: Vec<Edit> = Vec::new();

    let mut i = 0;
    while i < n {
        if !red_starts.contains(&all_names[i].start) {
            i += 1;
            continue;
        }
        // Start of a redundant run: find how far it extends
        let run_start_pos = i;
        while i < n && red_starts.contains(&all_names[i].start) {
            i += 1;
        }
        let run_end_pos = i - 1; // inclusive

        // run: all_names[run_start_pos..=run_end_pos] are redundant
        let run_end_name_end = all_names[run_end_pos].start + all_names[run_end_pos].name.len();
        let is_run_at_end = run_end_pos + 1 >= n;

        if !is_run_at_end {
            // Delete run + following `, ` up to next name start
            let next_start = all_names[run_end_pos + 1].start;
            edits.push(Edit {
                start_offset: all_names[run_start_pos].start,
                end_offset: next_start,
                replacement: "".into(),
            });
        } else if run_start_pos > 0 {
            // Delete from comma before run_start to end of run
            let prev = &all_names[run_start_pos - 1];
            let prev_end = prev.start + prev.name.len();
            let mut del_start = prev_end;
            while del_start < all_names[run_start_pos].start && src_bytes[del_start] != b',' {
                del_start += 1;
            }
            edits.push(Edit {
                start_offset: del_start,
                end_offset: run_end_name_end,
                replacement: "".into(),
            });
        } else {
            // Entire list is redundant — shouldn't reach here (handled by whole-directive path)
            edits.push(Edit {
                start_offset: all_names[run_start_pos].start,
                end_offset: run_end_name_end,
                replacement: "".into(),
            });
        }
    }

    Correction { edits }
}

/// Compute deletion correction for a single name within a multi-cop directive.
/// Deletes either `name, ` (if not last) or `, name` (if last).
fn make_name_deletion_correction(
    src_bytes: &[u8],
    all_names: &[DirName],
    n: &DirName,
) -> Correction {
    let name_end = n.start + n.name.len();
    // Find position of this name in all_names
    let pos = all_names
        .iter()
        .position(|x| x.start == n.start)
        .unwrap_or(0);
    let is_last = pos + 1 >= all_names.len();
    if !is_last {
        // Delete: n.start .. next_name.start (name + `, `)
        let next_start = all_names[pos + 1].start;
        Correction::delete(n.start, next_start)
    } else if pos > 0 {
        // Delete: prev_name.end .. n.end  (`, ` + name, or ` ` + name)
        let prev_end = all_names[pos - 1].start + all_names[pos - 1].name.len();
        // Find the comma between prev and this name
        let mut del_start = prev_end;
        while del_start < n.start && src_bytes[del_start] != b',' {
            del_start += 1;
        }
        // del_start at `,`; include it
        Correction::delete(del_start, name_end)
    } else {
        // Only name — whole directive should be handled by whole-directive correction
        Correction::delete(n.start, name_end)
    }
}

fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let (m, n) = (a.len(), b.len());
    if m == 0 {
        return n;
    }
    if n == 0 {
        return m;
    }
    let mut prev: Vec<usize> = (0..=n).collect();
    let mut curr = vec![0usize; n + 1];
    for i in 1..=m {
        curr[0] = i;
        for j in 1..=n {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            curr[j] = (prev[j] + 1).min(curr[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[n]
}

// ── Registration ─────────────────────────────────────────────────────────────

fn collect_known_cops() -> HashSet<String> {
    let mut s: HashSet<String> = inventory::iter::<crate::cops::registry::Registration>
        .into_iter()
        .map(|r| r.name.to_string())
        .collect();
    for extra in &[
        "Lint/Syntax",
        "Lint/Debugger",
        "Lint/AmbiguousOperator",
        "Lint/SelfAssignment",
        "Lint/RedundantCopDisableDirective",
        "Lint/RedundantCopEnableDirective",
        "Metrics/MethodLength",
        "Metrics/ClassLength",
        "Metrics/BlockLength",
        "Metrics/AbcSize",
        "Layout/LineLength",
        "Layout/IndentationStyle",
        "Style/ClassVars",
    ] {
        s.insert((*extra).to_string());
    }
    s
}

fn collect_external_cops(cfg: &crate::config::Config) -> HashSet<String> {
    let mut s: HashSet<String> = cfg.get_unsupported_cops().into_iter().cloned().collect();
    s.extend(
        cfg.cops
            .keys()
            .filter(|name| name.contains('/') && !crate::cops::registry::is_registered(name))
            .cloned(),
    );
    for extra in &[
        "Rails/HelperInstanceVariable",
        "Rails/HasAndBelongsToMany",
        "Rails/DynamicFindBy",
        "Rails/Exit",
        "Rails/I18nLocaleTexts",
        "Rails/Output",
        "Rails/OutputSafety",
        "Rails/PluckId",
        "Rails/UnusedRenderContent",
        "Style/HashEachMethods",
        "Style/OptionHash",
    ] {
        s.insert((*extra).to_string());
    }
    s
}

crate::register_cop!("Lint/RedundantCopDisableDirective", |cfg| {
    let mut disabled_cops = HashSet::new();
    let mut disabled_depts = HashSet::new();
    for (name, cc) in &cfg.cops {
        if cc.enabled == Some(false) {
            if name.contains('/') {
                disabled_cops.insert(name.clone());
            } else {
                disabled_depts.insert(name.clone());
            }
        }
    }
    let known = collect_known_cops();
    let external = collect_external_cops(cfg);
    Some(Box::new(RedundantCopDisableDirective::new(
        disabled_cops,
        disabled_depts,
        known,
        external,
        cfg.runtime_except_selectors().clone(),
    )))
});
