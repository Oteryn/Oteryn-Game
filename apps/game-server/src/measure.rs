//! Measurement only: samples the CPU of the running server and prints the busiest functions.
use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

fn short(name: &str) -> String {
    let mut out = String::new();
    let mut depth = 0_i32;
    for c in name.chars() {
        match c {
            '<' => depth += 1,
            '>' => depth -= 1,
            _ if depth <= 0 => out.push(c),
            _ => {}
        }
    }
    let name = if out.trim_matches(':').len() < 4 { name.to_owned() } else { out };
    name.replace("oteryn_gameplay_", "").chars().rev().take(110).collect::<String>().chars().rev().collect()
}

pub fn start() {
    std::thread::spawn(|| {
        loop {
            let Ok(guard) = pprof::ProfilerGuardBuilder::default()
                .frequency(250)
                .blocklist(&["libc", "libgcc", "pthread", "vdso"])
                .build()
            else {
                eprintln!("CPU refused");
                return;
            };
            std::thread::sleep(Duration::from_secs(15));
            let Ok(report) = guard.report().build() else { continue };
            let (mut own, mut all, mut tails) = (HashMap::new(), HashMap::new(), HashMap::new());
            let mut total = 0;
            for (frames, count) in &report.data {
                total += count;
                let names: Vec<String> = frames
                    .frames
                    .iter()
                    .flatten()
                    .map(|symbol| short(&symbol.name()))
                    .collect();
                if let Some(leaf) = names.first() {
                    *own.entry(leaf.clone()).or_insert(0) += count;
                }
                for name in names.iter().collect::<BTreeSet<_>>() {
                    *all.entry(name.clone()).or_insert(0) += count;
                }
                let mut tail: Vec<&str> = Vec::new();
                for name in &names {
                    if !(name.starts_with("core::") || name.starts_with("alloc::") || name.starts_with("std::") || name.starts_with("tokio::"))
                        && tail.last() != Some(&name.as_str())
                    {
                        tail.push(name);
                    }
                    if tail.len() == 7 {
                        break;
                    }
                }
                *tails.entry(tail.join(" < ")).or_insert(0) += count;
            }
            eprintln!("CPU total={total}");
            for (what, map, most) in [("own", own, 50), ("all", all, 220), ("tail", tails, 90)] {
                let mut rows: Vec<_> = map.into_iter().collect();
                rows.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
                for (name, count) in rows.into_iter().take(most) {
                    eprintln!("CPU {what} {count} {name}");
                }
            }
        }
    });
}
