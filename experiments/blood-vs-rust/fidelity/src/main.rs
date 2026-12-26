//! Checks the Rust port against the linter's real merging code.
use ruby_fast_cop::{Correction, Edit, Location, Offense, Severity, try_apply_corrections_detailed};

fn main() {
    let data = std::fs::read(std::env::args().nth(1).unwrap()).unwrap();
    let (mut same, mut errors, mut bad) = (0, 0, 0);
    for (n, c) in merge::parse_cases(&data).iter().enumerate() {
        // The port takes incompatibilities as data; production has them built in.
        if !c.bans.is_empty() {
            continue;
        }
        let src = std::str::from_utf8(&c.src).unwrap();
        let offenses: Vec<Offense> = c
            .groups
            .iter()
            .map(|g| {
                let edits = g.edits.iter().map(|e| Edit {
                    start_offset: e.start,
                    end_offset: e.end,
                    replacement: String::from_utf8(c.pool[e.rs..e.re].to_vec()).unwrap(),
                });
                Offense::new(format!("Test/C{}", g.cop), "m", Severity::Convention, Location::new(1, 0, 1, 1), "f.rb")
                    .with_correction(Correction { edits: edits.collect() })
            })
            .collect();
        let real = try_apply_corrections_detailed(src, &offenses);
        let port = merge::apply(&c.src, &c.pool, &c.groups, &c.bans);
        let ok = match (&real, &port) {
            (Ok(r), Ok(p)) => {
                r.output.as_bytes() == p.output
                    && r.applied_count == p.applied
                    && r.skipped_count == p.skipped
                    && r.applied_offense_indices == p.indices
            }
            (Err(_), Err(_)) => {
                errors += 1;
                true
            }
            _ => false,
        };
        if ok {
            same += 1;
        } else {
            bad += 1;
            if bad < 4 {
                println!("case {n}: real {real:?}\n port {port:?}");
            }
        }
    }
    println!("same {same} (of which errors {errors}), different {bad}");
    std::process::exit((bad > 0) as i32);
}
