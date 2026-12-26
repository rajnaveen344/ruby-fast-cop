//! Port of the correction-merging core in `src/correction.rs`, using the same
//! data layout as the Blood version.
use std::cmp::Ordering;
use std::collections::HashSet;

/// One replacement of `start..end`; its new text is `pool[rs..re]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Edit {
    pub start: usize,
    pub end: usize,
    pub rs: usize,
    pub re: usize,
}

/// The edits of one offense, accepted or rejected together.
#[derive(Clone, Debug)]
pub struct Group {
    pub cop: usize,
    pub idx: usize,
    pub edits: Vec<Edit>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Outcome {
    pub output: Vec<u8>,
    pub applied: usize,
    pub skipped: usize,
    pub indices: Vec<usize>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum EditError {
    Range,
    Boundary,
}

fn is_boundary(src: &[u8], at: usize) -> bool {
    at == src.len() || (src[at] & 0xC0) != 0x80
}

fn same_edit(pool: &[u8], a: &Edit, b: &Edit) -> bool {
    a.start == b.start
        && a.end == b.end
        && a.start != a.end
        && pool[a.rs..a.re] == pool[b.rs..b.re]
}

pub fn is_deletion(e: &Edit) -> bool {
    e.start != e.end && e.rs == e.re
}

pub fn contains(outer: &Edit, inner: &Edit) -> bool {
    outer.start <= inner.start && outer.end >= inner.end
}

pub fn edits_conflict(pool: &[u8], a: &Edit, b: &Edit) -> bool {
    if a.end <= b.start || b.end <= a.start {
        return false;
    }
    let (da, db) = (is_deletion(a), is_deletion(b));
    if da && db || same_edit(pool, a, b) {
        return false;
    }
    if da {
        return !contains(b, a);
    }
    if db {
        return !contains(a, b);
    }
    true
}

fn local_conflict(pool: &[u8], candidate: &[Edit], accepted: &[Edit]) -> bool {
    for c in candidate {
        for a in accepted {
            if c.end <= a.start || a.end <= c.start {
                continue;
            }
            if !same_edit(pool, c, a) {
                return true;
            }
        }
    }
    false
}

fn merged_conflict(pool: &[u8], candidate: &[Edit], accepted: &[Edit]) -> bool {
    candidate
        .iter()
        .any(|c| accepted.iter().any(|a| edits_conflict(pool, c, a)))
}

fn has_edit(pool: &[u8], target: &[Edit], e: &Edit) -> bool {
    target.iter().any(|t| same_edit(pool, e, t))
}

pub fn merge_edits(pool: &[u8], target: &mut Vec<Edit>, edits: &[Edit]) {
    let mut fresh = Vec::new();
    for e in edits {
        if has_edit(pool, target, e) {
            continue;
        }
        if is_deletion(e) {
            if target.iter().any(|t| !is_deletion(t) && contains(t, e)) {
                continue;
            }
            let mut fused = *e;
            target.retain(|t| {
                if is_deletion(t) && t.start < fused.end && fused.start < t.end {
                    fused.start = fused.start.min(t.start);
                    fused.end = fused.end.max(t.end);
                    false
                } else {
                    true
                }
            });
            fresh.push(fused);
            continue;
        }
        target.retain(|t| !(is_deletion(t) && contains(e, t)));
        fresh.push(*e);
    }
    target.extend(fresh);
}

fn by_position(a: &Edit, b: &Edit) -> Ordering {
    a.start.cmp(&b.start).then(a.end.cmp(&b.end))
}

fn prepare(src: &[u8], groups: &[Group]) -> Result<Vec<Group>, EditError> {
    let mut sorted = Vec::new();
    for g in groups {
        let mut edits = Vec::with_capacity(g.edits.len());
        for e in &g.edits {
            if e.start == e.end && e.rs == e.re {
                continue;
            }
            if e.start > e.end || e.end > src.len() {
                return Err(EditError::Range);
            }
            if !is_boundary(src, e.start) || !is_boundary(src, e.end) {
                return Err(EditError::Boundary);
            }
            edits.push(*e);
        }
        if edits.is_empty() {
            continue;
        }
        edits.sort_by(by_position);
        sorted.push(Group { cop: g.cop, idx: g.idx, edits });
    }
    sorted.sort_by(|a, b| {
        a.cop
            .cmp(&b.cop)
            .then(a.edits[0].start.cmp(&b.edits[0].start))
            .then(a.idx.cmp(&b.idx))
    });
    Ok(sorted)
}

/// Merges `groups` into `src`, one cop at a time in priority order.
pub fn apply(
    src: &[u8],
    pool: &[u8],
    groups: &[Group],
    bans: &[(usize, usize)],
) -> Result<Outcome, EditError> {
    let sorted = prepare(src, groups)?;
    let mut accepted: Vec<Edit> = Vec::new();
    let mut indices = Vec::new();
    let mut banned: HashSet<usize> = HashSet::new();
    let mut skipped = 0;
    let mut at = 0;
    while at < sorted.len() {
        let cop = sorted[at].cop;
        let from = at;
        while at < sorted.len() && sorted[at].cop == cop {
            at += 1;
        }
        if banned.contains(&cop) {
            skipped += sorted[from..at].iter().map(|g| g.edits.len()).sum::<usize>();
            continue;
        }

        let mut local: Vec<Edit> = Vec::new();
        let mut local_idx = Vec::new();
        let mut local_count = 0;
        for g in &sorted[from..at] {
            if local_conflict(pool, &g.edits, &local) {
                skipped += g.edits.len();
                continue;
            }
            local_idx.push(g.idx);
            local_count += g.edits.len();
            for e in &g.edits {
                if !has_edit(pool, &local, e) {
                    local.push(*e);
                }
            }
        }
        if local.is_empty() {
            continue;
        }
        if merged_conflict(pool, &local, &accepted) {
            skipped += local_count;
            continue;
        }
        indices.extend(local_idx);
        merge_edits(pool, &mut accepted, &local);
        banned.extend(bans.iter().filter(|b| b.0 == cop).map(|b| b.1));
    }
    accepted.sort_by(by_position);

    let mut output = Vec::with_capacity(src.len());
    let mut cursor = 0;
    let mut applied = 0;
    for e in &accepted {
        if e.start < cursor {
            skipped += 1;
            continue;
        }
        output.extend_from_slice(&src[cursor..e.start]);
        output.extend_from_slice(&pool[e.rs..e.re]);
        cursor = e.end;
        applied += 1;
    }
    output.extend_from_slice(&src[cursor..]);
    Ok(Outcome { output, applied, skipped, indices })
}

fn mix(h: u64, v: u64) -> u64 {
    (h ^ v).wrapping_mul(0x100000001b3)
}

/// Trailing spaces and tabs on each line: how many, and a hash of their ranges.
pub fn trailing(data: &[u8]) -> (u64, u64) {
    let (mut count, mut hash, mut blank) = (0u64, 0xcbf29ce484222325u64, 0usize);
    for (i, &b) in data.iter().enumerate() {
        if b == b'\n' {
            if blank > 0 {
                count += 1;
                hash = mix(mix(hash, (i - blank) as u64), i as u64);
            }
            blank = 0;
        } else if b == b' ' || b == b'\t' {
            blank += 1;
        } else {
            blank = 0;
        }
    }
    if blank > 0 {
        count += 1;
        hash = mix(mix(hash, (data.len() - blank) as u64), data.len() as u64);
    }
    (count, hash)
}

pub fn digest(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf29ce484222325, |h, &b| mix(h, b as u64))
}

pub struct Case {
    pub src: Vec<u8>,
    pub pool: Vec<u8>,
    pub bans: Vec<(usize, usize)>,
    pub groups: Vec<Group>,
}

fn number(d: &[u8], at: &mut usize) -> usize {
    while !d[*at].is_ascii_digit() {
        *at += 1;
    }
    let mut n = 0;
    while *at < d.len() && d[*at].is_ascii_digit() {
        n = n * 10 + (d[*at] - b'0') as usize;
        *at += 1;
    }
    n
}

fn blob(d: &[u8], at: &mut usize) -> Vec<u8> {
    let n = number(d, at);
    let from = *at + 1;
    *at = from + n;
    d[from..from + n].to_vec()
}

pub fn parse_cases(d: &[u8]) -> Vec<Case> {
    let mut at = 0;
    let at = &mut at;
    (0..number(d, at))
        .map(|_| {
            let src = blob(d, at);
            let pool = blob(d, at);
            let bans = (0..number(d, at)).map(|_| (number(d, at), number(d, at))).collect();
            let groups = (0..number(d, at))
                .map(|_| {
                    let (cop, idx) = (number(d, at), number(d, at));
                    let edits = (0..number(d, at))
                        .map(|_| Edit {
                            start: number(d, at),
                            end: number(d, at),
                            rs: number(d, at),
                            re: number(d, at),
                        })
                        .collect();
                    Group { cop, idx, edits }
                })
                .collect();
            Case { src, pool, bans, groups }
        })
        .collect()
}

/// Like `merge_edits`, but a deletion also joins deletions accepted earlier in the same call.
pub fn merge_edits_fixed(pool: &[u8], target: &mut Vec<Edit>, edits: &[Edit]) {
    for e in edits {
        merge_edits(pool, target, std::slice::from_ref(e));
    }
}

/// The checks `apply` makes before merging one cop's edits.
pub fn accepts(pool: &[u8], accepted: &[Edit], edits: &[Edit]) -> bool {
    (1..edits.len()).all(|i| !local_conflict(pool, &edits[i..=i], &edits[..i]))
        && !merged_conflict(pool, edits, accepted)
}
