//! Selection and source truth on the real C++ pilot corpus, when it is in hand.
//!
//! The pilot (`pilot-cpp/` of the dataset, not in this repository) is read
//! from `FRESHBENCH_PILOT_X`, a directory with the layout
//! `<build>/<project>/{build.json,tu_log.jsonl,ii/*.ii}` (the preprocessed
//! TUs extracted) and `FRESHBENCH_PILOT_BIN` with `<build>/<project>/<binary>`
//! (the unstripped binaries). Without them the test does nothing.

use std::collections::BTreeMap;
use std::path::PathBuf;

use freshbench::lang::cpp_select::{read_tus, select};

#[test]
fn the_pilot_selects_and_builds_a_graph_for_every_row() {
    let (Some(x), Some(bin)) = (
        std::env::var_os("FRESHBENCH_PILOT_X").map(PathBuf::from),
        std::env::var_os("FRESHBENCH_PILOT_BIN").map(PathBuf::from),
    ) else {
        return;
    };
    let mut total: BTreeMap<String, u64> = BTreeMap::new();
    let mut builds: Vec<_> = std::fs::read_dir(&x)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    builds.sort();
    for b in builds {
        let mut projects: Vec<_> = std::fs::read_dir(&b)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        projects.sort();
        for p in projects {
            let meta: serde_json::Value =
                serde_json::from_slice(&std::fs::read(p.join("build.json")).unwrap()).unwrap();
            let (compiler, config, work) = (
                meta["compiler"].as_str().unwrap(),
                meta["config"].as_str().unwrap(),
                meta["work_dir"].as_str().unwrap(),
            );
            let tus = read_tus(
                &std::fs::read_to_string(p.join("tu_log.jsonl")).unwrap(),
                &p.join("ii"),
            );
            let bdir = bin
                .join(b.file_name().unwrap())
                .join(p.file_name().unwrap());
            let mut binaries: Vec<(String, Vec<u8>)> = std::fs::read_dir(&bdir)
                .unwrap()
                .map(|e| e.unwrap())
                .map(|e| {
                    (
                        e.file_name().to_string_lossy().into_owned(),
                        std::fs::read(e.path()).unwrap(),
                    )
                })
                .collect();
            binaries.sort();
            let sel = select(&binaries, &tus, work, compiler, config).unwrap();
            let (rows, stats) = (&sel.rows, sel.stats);
            let mut nodes: Vec<u32> = rows.iter().map(|r| r.nodes).collect();
            nodes.sort();
            if !nodes.is_empty() {
                println!(
                    "  graph nodes: min {} median {} max {}; {} are a single block",
                    nodes[0],
                    nodes[nodes.len() / 2],
                    nodes[nodes.len() - 1],
                    nodes.iter().filter(|n| **n == 2).count()
                );
            }
            for r in rows.iter().filter(|r| r.nodes > 25).take(2) {
                println!(
                    "  big: {} {} nodes {}",
                    r.inst.source, r.inst.qualified, r.nodes
                );
            }
            for r in &sel.refused {
                println!(
                    "  refused {}:{} {} {}",
                    r.source, r.line, r.qualified, r.reason
                );
            }
            println!(
                "{}/{}: rows {} {:?}",
                b.file_name().unwrap().to_string_lossy(),
                p.file_name().unwrap().to_string_lossy(),
                rows.len(),
                stats
            );
            for (k, v) in stats {
                *total.entry(k).or_default() += v;
            }
        }
    }
    println!("TOTAL {total:?}");
}
