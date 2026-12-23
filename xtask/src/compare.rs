//! `cargo xtask compare <C tree> [runs]`: the C build's speed and memory beside this one's and Rosetta's.
//!
//! Prints the tables of docs/rust-vs-c.md: wall-clock medians of interleaved runs, whose order turns around every
//! time so that a warming machine favours nobody, then peak memory.  Leave the Mac alone meanwhile.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Instant;

const XBENCH: &str = "tests/guest/benchbin/xbench";

/// The kernels and how much work each does, about half a second.
const KERNELS: [(&str, &str); 17] = [
    ("icall", "50000000"),
    ("jtab", "50000000"),
    ("depchain", "100000000"),
    ("brmiss", "50000000"),
    ("memcpy", "9419374"),
    ("str", "57327629"),
    ("hash", "69779"),
    ("idiv", "250000000"),
    ("fpsse", "110048531"),
    ("fpvec", "488508"),
    ("chase", "107695501"),
    ("qsort", "143"),
    ("leafcall", "115176611"),
    ("mixed", "312576"),
    ("vm", "500000"),
    ("x87", "20000"),
    ("x87pc24", "20000"),
];

/// What is run for memory: a name and the program with its arguments.
const MEMORY: [(&str, &[&str]); 7] = [
    ("hello, static", &["tests/guest/bin/hello"]),
    ("xbench hash", &[XBENCH, "hash", "20000"]),
    ("xbench chase", &[XBENCH, "chase", "30000000"]),
    ("xbench vm", &[XBENCH, "vm", "100000"]),
    ("xbench mixed", &[XBENCH, "mixed", "20000"]),
    (
        "xbench_dyn hash, dynamically linked",
        &["tests/guest/benchbin/xbench_dyn", "hash", "20000"],
    ),
    ("/bin/ls, a system program", &["/bin/ls", "/"]),
];

/// Under which program each column runs: the C build, this one, and Rosetta, which is none.
struct Engines([Option<String>; 3]);

impl Engines {
    fn command(&self, engine: usize, before: &[&str], program: &[&str]) -> Command {
        let mut words: Vec<&str> = before.to_vec();
        words.extend(self.0[engine].as_deref());
        if self.0[engine].is_none() {
            words.extend(["/usr/bin/arch", "-x86_64"]);
        }
        words.extend(program);
        let mut c = Command::new(words[0]);
        c.args(&words[1..]).stdin(Stdio::null());
        c
    }
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    match v.len() {
        0 => f64::NAN,
        n if n % 2 == 0 => (v[n / 2 - 1] + v[n / 2]) / 2.0,
        n => v[n / 2],
    }
}

/// Medians of `measure` for each engine, and whether the C and the Rust build printed the same every time.
fn measure<const N: usize>(
    engines: &Engines,
    runs: usize,
    before: &[&str],
    program: &[&str],
    read: impl Fn(f64, &str) -> [f64; N],
) -> Option<([[f64; N]; 3], bool)> {
    let mut all: [Vec<[f64; N]>; 3] = Default::default();
    let mut said: [Vec<u8>; 3] = Default::default();
    let mut same = true;
    for run in 0..runs {
        for turn in 0..3 {
            let engine = if run % 2 == 0 { turn } else { 2 - turn };
            let from = Instant::now();
            let out = engines.command(engine, before, program).output();
            let took = from.elapsed().as_secs_f64();
            let out = out.ok().filter(|o| o.status.success());
            let Some(out) = out else {
                eprintln!("xtask: compare: {program:?} failed under engine {engine}");
                return None;
            };
            all[engine].push(read(took, &String::from_utf8_lossy(&out.stderr)));
            said[engine] = out.stdout;
        }
        same &= said[0] == said[1];
    }
    let medians = all.map(|v| std::array::from_fn(|k| median(v.iter().map(|r| r[k]).collect())));
    Some((medians, same))
}

/// The number before `what` in what `/usr/bin/time -l` prints, in MB.
fn megabytes(text: &str, what: &str) -> f64 {
    let line = text.lines().find(|l| l.contains(what));
    line.and_then(|l| l.split_whitespace().next()?.parse::<f64>().ok())
        .map_or(f64::NAN, |b| b / 1048576.0)
}

pub fn compare(root: &Path, c_tree: &Path, runs: usize) -> bool {
    let builds = [c_tree.join("ocerz"), root.join("ocerz")];
    for b in &builds {
        match std::fs::metadata(b) {
            Ok(m) => println!("{}: {:.1} MB", b.display(), m.len() as f64 / 1e6),
            Err(e) => {
                eprintln!("xtask: compare: {}: {e}", b.display());
                return false;
            }
        }
    }
    let [c, rust] = builds.map(|b| Some(b.to_string_lossy().into_owned()));
    let engines = Engines([c, rust, None]);
    let mut alike = true;
    let answer = |same: bool| if same { "same" } else { "DIFFERENT" };

    println!("\n| workload | C (s) | Rust (s) | Rust/C | Rosetta (s) | C and Rust output |");
    println!("|---|---|---|---|---|---|");
    let kernels = KERNELS
        .iter()
        .map(|(k, n)| (format!("xbench {k} {n}"), vec![XBENCH, k, n], runs));
    let hello = ("hello (startup)".to_string(), vec!["tests/guest/bin/hello"], runs * 5);
    for (name, program, runs) in kernels.chain([hello]) {
        let Some(([[c], [rust], [rosetta]], same)) = measure(&engines, runs, &[], &program, |t, _| [t]) else {
            return false;
        };
        alike &= same;
        let ratio = rust / c;
        println!(
            "| {name} | {c:.3} | {rust:.3} | {ratio:.2} | {rosetta:.3} | {} |",
            answer(same)
        );
    }

    println!(
        "\n| workload | C footprint | Rust footprint | Rosetta footprint | C resident | Rust resident | Rosetta resident |"
    );
    println!("|---|---|---|---|---|---|---|");
    for (name, program) in MEMORY {
        let read = |_, text: &str| {
            [
                megabytes(text, "peak memory footprint"),
                megabytes(text, "maximum resident set size"),
            ]
        };
        let Some(([c, rust, rosetta], same)) = measure(&engines, runs, &["/usr/bin/time", "-l"], program, read) else {
            return false;
        };
        alike &= same;
        let cells = [c[0], rust[0], rosetta[0], c[1], rust[1], rosetta[1]].map(|v| format!("{v:.1}"));
        println!("| {name} | {} |", cells.join(" | "));
    }
    alike
}
