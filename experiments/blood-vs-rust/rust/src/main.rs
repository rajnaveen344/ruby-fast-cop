use merge::*;
use std::time::Instant;

fn once(cases: &[Case]) -> usize {
    let mut total = 0;
    for c in cases {
        if let Ok(o) = apply(&c.src, &c.pool, &c.groups, &c.bans) {
            total += o.output.len() + o.applied;
        }
    }
    total
}

fn once_parallel(cases: &[Case], threads: usize) -> usize {
    std::thread::scope(|s| {
        let parts: Vec<_> = cases
            .chunks(cases.len().div_ceil(threads))
            .map(|part| s.spawn(move || once(part)))
            .collect();
        parts.into_iter().map(|p| p.join().unwrap()).sum()
    })
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let data = std::fs::read(&args[1]).unwrap();
    let runs = args.get(2).map_or(1, |n| n.parse().unwrap());
    let threads = std::env::var("THREADS").map_or(1, |n| n.parse().unwrap());
    if args[0] == "scan" {
        for _ in 0..runs {
            let t = Instant::now();
            let (count, hash) = trailing(&data);
            println!("{} {count} {hash}", t.elapsed().as_nanos());
        }
        return;
    }
    let cases = parse_cases(&data);
    if args[0] == "verify" {
        for c in &cases {
            match apply(&c.src, &c.pool, &c.groups, &c.bans) {
                Err(EditError::Range) => println!("err range"),
                Err(EditError::Boundary) => println!("err boundary"),
                Ok(o) => {
                    print!("ok {} {} {}", o.applied, o.skipped, digest(&o.output));
                    for i in &o.indices {
                        print!(" {i}");
                    }
                    println!();
                }
            }
        }
        return;
    }
    for _ in 0..runs {
        let t = Instant::now();
        let total = if args[0] == "parallel" { once_parallel(&cases, threads) } else { once(&cases) };
        println!("{} {total}", t.elapsed().as_nanos());
    }
}
