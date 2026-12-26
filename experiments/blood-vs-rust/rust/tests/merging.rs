//! The same checks as `blood/merge_tests.blood`: a hand-written search of every
//! state, and `proptest` for random runs.
use merge::*;
use proptest::prelude::*;
use std::collections::{HashSet, VecDeque};

const POOL: &[u8] = b"X";

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Merged {
    edits: Vec<Edit>,
    covered: u64,
    cops: u8,
}

fn bits(e: &Edit) -> u64 {
    ((1 << e.end) - 1) & !((1 << e.start) - 1)
}

/// The characters that leave the output, following the final loop of `apply`.
fn emitted(edits: &[Edit]) -> u64 {
    let mut sorted = edits.to_vec();
    sorted.sort_by_key(|e| (e.start, e.end));
    let (mut cursor, mut gone) = (0, 0);
    for e in &sorted {
        if e.start >= cursor {
            gone |= bits(e);
            cursor = e.end;
        }
    }
    gone
}

fn advance(s: &Merged, a: Edit, b: Edit, fixed: bool) -> Option<Merged> {
    let local = if a == b { vec![a] } else { vec![a, b] };
    if !accepts(POOL, &s.edits, &local) {
        return None;
    }
    let mut edits = s.edits.clone();
    if fixed {
        merge_edits_fixed(POOL, &mut edits, &local);
    } else {
        merge_edits(POOL, &mut edits, &local);
    }
    edits.sort_by_key(|e| (e.start, e.end));
    Some(Merged { edits, covered: s.covered | bits(&a) | bits(&b), cops: s.cops + 1 })
}

/// Visits every state up to `cops` cops; returns the state count or the first bad state.
fn explore(cops: u8, width: usize, fixed: bool) -> Result<usize, Merged> {
    let mut all = Vec::new();
    for start in 0..=width {
        for end in start..=width {
            if start != end {
                all.push(Edit { start, end, rs: 0, re: 0 });
            }
            all.push(Edit { start, end, rs: 0, re: 1 });
        }
    }
    let first = Merged { edits: vec![], covered: 0, cops: 0 };
    let mut seen = HashSet::from([first.clone()]);
    let mut queue = VecDeque::from([first]);
    while let Some(s) = queue.pop_front() {
        if emitted(&s.edits) != s.covered {
            return Err(s);
        }
        if s.cops == cops {
            continue;
        }
        for i in 0..all.len() {
            for j in i..all.len() {
                if let Some(next) = advance(&s, all[i], all[j], fixed)
                    && seen.insert(next.clone())
                {
                    queue.push_back(next);
                }
            }
        }
    }
    Ok(seen.len())
}

#[test]
fn model_fixed() {
    println!("states {:?}", explore(3, 4, true).unwrap());
}

#[test]
fn model_today() {
    explore(3, 4, false).unwrap();
}

fn edit() -> impl Strategy<Value = Edit> {
    (0usize..9)
        .prop_flat_map(|start| (Just(start), start..9, 0usize..2))
        .prop_map(|(start, end, re)| Edit { start, end, rs: 0, re })
}

fn random_run(steps: &[(Edit, Edit)], fixed: bool) -> bool {
    let mut s = Merged { edits: vec![], covered: 0, cops: 0 };
    for (a, b) in steps {
        if let Some(next) = advance(&s, *a, *b, fixed) {
            s = next;
        }
    }
    emitted(&s.edits) == s.covered
}

proptest! {
    #[test]
    fn random_fixed(steps in prop::collection::vec((edit(), edit()), 5)) {
        prop_assert!(random_run(&steps, true));
    }

    #[test]
    fn random_today(steps in prop::collection::vec((edit(), edit()), 0..=5)) {
        prop_assert!(random_run(&steps, false));
    }
}
