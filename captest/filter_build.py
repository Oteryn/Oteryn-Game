"""Keep only the PostgreSQL test files named in CAP_KEEP (test selection only, no product code)."""
import pathlib, sys
p = pathlib.Path("crates/gameplay/dispatch/build.rs")
s = p.read_text()
mark = "    build_pg_shards::configure(&root, &out)?;\n"
if "CAP_KEEP" in s:
    sys.exit(0)
if s.count(mark) != 1:
    sys.exit("build.rs differs from what this script expects")
add = '''    build_mechanics::emit_cargo_directive("rerun-if-env-changed", "CAP_KEEP");
    let keep = std::env::var("CAP_KEEP")?;
    let keep: Vec<String> = keep.split(',').map(|name| format!("mod {name};")).collect();
    let mounts = out.join("postgres_tests_mounts.rs");
    let all = std::fs::read_to_string(&mounts)?;
    let lines: Vec<&str> = all.lines().collect();
    let kept: String = lines
        .chunks(2)
        .filter(|pair| pair.len() == 2 && keep.iter().any(|name| name == pair[1]))
        .map(|pair| format!("{}\\n{}\\n", pair[0], pair[1]))
        .collect();
    std::fs::write(&mounts, kept)?;
'''
p.write_text(s.replace(mark, add + mark))
