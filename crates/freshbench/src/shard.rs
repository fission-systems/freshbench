//! A shard of a job's binaries: `--shard K/N` runs one of N jobs that
//! together hold every binary of the job once.
//!
//! A CI job that decompiles every build of a project (or every binary of a
//! 12-build project) can take longer than the job's deadline for a slow tool
//! (rev.ng). The sweep plan then runs N jobs for it, each with one shard.
//!
//! Which shard holds a binary is decided by cost (owner decision 2026-12-03,
//! "cost-balanced assignment"): [`balance`] sorts the job's binaries by their
//! pinned past cost (`ci/shard_costs.json`, embedded at build time, written
//! by `ci/shard_costs.py` from a sweep's `timing.jsonl`), most expensive
//! first with ties by (project, binary, build), so the copies of one binary
//! in several builds go to different shards, and gives each to the shard
//! with the least cost so far (the lowest index on a tie). The binaries
//! that use up their whole time budget are spread over the shards instead of
//! falling where a hash puts them. A binary without a recorded cost counts as
//! the median recorded cost of its tool on its architecture (else of its
//! tool, else 1). The plan depends only on the job's binaries and the table,
//! so `decompile`, `boundaries` and `rescore` of one job, each calling
//! [`balance`] first, agree on it, and the N jobs together hold every binary
//! once. A binary the installed plan does not hold, or a shard count other
//! than the plan's, is a caller's mistake and stops the process; only a
//! process that never called [`balance`] (none of the commands) falls back
//! to a hash of the binary's name. Reuse keys are per binary and do not
//! mention the shard.

use std::collections::BTreeMap;
use std::path::Path;
use std::str::FromStr;
use std::sync::OnceLock;

use anyhow::{bail, Context as _};
use serde::Deserialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shard {
    pub index: u32,
    pub count: u32,
}

impl FromStr for Shard {
    type Err = anyhow::Error;

    /// `K/N` with 0 <= K < N; `KofN` is the same (a workflow matrix value, and
    /// an artifact name, cannot hold a slash).
    fn from_str(s: &str) -> anyhow::Result<Self> {
        let (k, n) = s
            .split_once('/')
            .or_else(|| s.split_once("of"))
            .context("a shard is K/N")?;
        let (index, count): (u32, u32) = (k.parse()?, n.parse()?);
        if count == 0 || index >= count {
            bail!("shard {s}: K must be below N, and N at least 1");
        }
        Ok(Shard { index, count })
    }
}

impl Shard {
    /// Whether this shard holds the binary: by the plan [`balance`]
    /// installed for this process ([`Plan::holds`], which refuses a binary
    /// or a count the plan does not know), else by a hash of its name.
    pub fn keeps(&self, build: &str, project: &str, binary: &str) -> bool {
        if self.count == 1 {
            return true;
        }
        if let Some(p) = PLAN.get() {
            return p.holds(self, build, project, binary);
        }
        let h = crate::manifest::sha256_bytes(format!("{build}\0{project}\0{binary}").as_bytes());
        let n = u64::from_str_radix(&h[..16], 16).expect("hex digest");
        n % u64::from(self.count) == u64::from(self.index)
    }
}

/// [`Shard::keeps`] for an optional shard: no shard keeps everything.
pub fn keeps(shard: Option<&Shard>, build: &str, project: &str, binary: &str) -> bool {
    shard.is_none_or(|s| s.keeps(build, project, binary))
}

/// The pinned per-binary costs (`ci/shard_costs.json`).
#[derive(Debug, Deserialize)]
pub struct Costs {
    /// the sweep and files the costs were read from
    pub source: String,
    /// tool -> arch -> `build/project/binary` -> seconds the binary occupied
    /// its job (its run, and a first run beside others before a solo rerun)
    pub costs: BTreeMap<String, BTreeMap<String, BTreeMap<String, f64>>>,
}

const PINNED: &str = include_str!("../../../ci/shard_costs.json");

/// The checked-in table, read once.
pub fn pinned() -> &'static Costs {
    static C: OnceLock<Costs> = OnceLock::new();
    C.get_or_init(|| serde_json::from_str(PINNED).expect("ci/shard_costs.json is a cost table"))
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    v.sort_by(f64::total_cmp);
    (!v.is_empty()).then(|| v[(v.len() - 1) / 2])
}

impl Costs {
    /// The cost of one binary of `tool` on `arch`: recorded, else the median
    /// recorded cost of the tool on that arch, else of the tool, else 1.
    pub fn of(&self, tool: &str, arch: &str, build: &str, project: &str, binary: &str) -> f64 {
        let t = self.costs.get(tool);
        let a = t.and_then(|t| t.get(arch));
        if let Some(c) = a.and_then(|a| a.get(&format!("{build}/{project}/{binary}"))) {
            return *c;
        }
        a.and_then(|a| median(a.values().copied().collect()))
            .or_else(|| {
                t.and_then(|t| median(t.values().flat_map(|a| a.values().copied()).collect()))
            })
            .unwrap_or(1.0)
    }
}

/// (build, project, binary)
pub type Key = (String, String, String);

/// Longest processing time first: binaries by cost, highest first (ties by
/// project, binary, build), each to the shard with the least cost so far (ties: lowest index).
/// Every binary gets exactly one shard below `count`; the result depends on
/// the set given, not on its order.
pub fn assign(binaries: &[(Key, f64)], count: u32) -> BTreeMap<Key, u32> {
    let mut order: Vec<&(Key, f64)> = binaries.iter().collect();
    // ties by (project, binary, build): a binary's copies in several builds,
    // often alike in cost, take turns over the shards instead of striding
    // onto the same one as (build, ...) order would put them
    let tie = |k: &Key| (k.1.clone(), k.2.clone(), k.0.clone());
    order.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| tie(&a.0).cmp(&tie(&b.0))));
    let mut load = vec![0f64; count.max(1) as usize];
    let mut out = BTreeMap::new();
    for (key, cost) in order {
        let k = (0..load.len())
            .min_by(|&i, &j| load[i].total_cmp(&load[j]).then(i.cmp(&j)))
            .expect("at least one shard");
        load[k] += cost;
        out.insert(key.clone(), k as u32);
    }
    out
}

/// One job's assignment of its binaries to `count` shards.
pub struct Plan {
    count: u32,
    of: BTreeMap<Key, u32>,
}

impl Plan {
    pub fn new(count: u32, of: BTreeMap<Key, u32>) -> Plan {
        Plan { count, of }
    }

    /// Whether `shard` holds the binary. A binary the plan does not hold, or
    /// a shard of another count, means a caller sharded a set other than the
    /// one balanced: a silent fallback would put binaries in no shard or in
    /// two, so it stops the process instead.
    pub fn holds(&self, shard: &Shard, build: &str, project: &str, binary: &str) -> bool {
        assert_eq!(
            shard.count, self.count,
            "shard {}/{} against a plan of {} shards",
            shard.index, shard.count, self.count
        );
        let key = (build.to_string(), project.to_string(), binary.to_string());
        match self.of.get(&key) {
            Some(&k) => k == shard.index,
            None => panic!("{build}/{project}/{binary} is not in this job's shard plan"),
        }
    }
}

static PLAN: OnceLock<Plan> = OnceLock::new();

/// Balance the binaries of the job under `root` (its `builds`; all when
/// empty) over `shard`'s count by `tool`'s pinned costs ([`assign`]), for
/// every [`Shard::keeps`] of this process. Nothing without a shard. A second
/// call must give the same plan.
pub fn balance(
    root: &Path,
    builds: &[String],
    tool: &str,
    shard: Option<&Shard>,
) -> anyhow::Result<()> {
    let Some(s) = shard.filter(|s| s.count > 1) else {
        return Ok(());
    };
    let costs = pinned();
    let mut binaries = Vec::new();
    for u in crate::corpus::units(root)? {
        if !builds.is_empty() && !builds.contains(&u.build) {
            continue;
        }
        for b in u.targets.binaries.keys() {
            let c = costs.of(tool, &u.targets.arch, &u.build, &u.targets.project, b);
            binaries.push(((u.build.clone(), u.targets.project.clone(), b.clone()), c));
        }
    }
    let of = assign(&binaries, s.count);
    let mine = of.values().filter(|&&k| k == s.index).count();
    eprintln!(
        "shard {}/{}: {mine} of {} binaries, balanced by pinned cost",
        s.index,
        s.count,
        of.len()
    );
    let plan = Plan::new(s.count, of);
    if let Err(plan) = PLAN.set(plan) {
        let p = PLAN.get().expect("set");
        anyhow::ensure!(
            p.count == plan.count && p.of == plan.of,
            "two shard plans in one process"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Vec<(String, String, String)> {
        let mut v = Vec::new();
        for b in ["gcc-O0", "armv7-clang-O2", "armv7-gcc-Os"] {
            for p in ["ComposersDesktop__CDP8", "syoyo__tinydng"] {
                for i in 0..140 {
                    v.push((b.to_string(), p.to_string(), format!("_fbbuild__bin_{i}")));
                }
            }
        }
        v
    }

    #[test]
    fn parses_k_of_n_and_refuses_the_rest() {
        assert_eq!(
            "2/4".parse::<Shard>().unwrap(),
            Shard { index: 2, count: 4 }
        );
        assert_eq!(
            "2of4".parse::<Shard>().unwrap(),
            Shard { index: 2, count: 4 }
        );
        for bad in [
            "4/4", "0/0", "a/b", "3", "-1/2", "1/2/3", "4of4", "of", "1of",
        ] {
            assert!(bad.parse::<Shard>().is_err(), "{bad}");
        }
    }

    #[test]
    fn the_shards_hold_every_binary_exactly_once_and_roughly_evenly() {
        for count in 1..=8u32 {
            let mut sizes = vec![0usize; count as usize];
            for (b, p, n) in names() {
                let mine: Vec<u32> = (0..count)
                    .filter(|&k| Shard { index: k, count }.keeps(&b, &p, &n))
                    .collect();
                assert_eq!(mine.len(), 1, "{b} {p} {n} in {mine:?} of {count}");
                sizes[mine[0] as usize] += 1;
            }
            let total: usize = sizes.iter().sum();
            assert_eq!(total, names().len());
            let ideal = total as f64 / f64::from(count);
            for s in sizes {
                assert!(
                    (s as f64 - ideal).abs() <= ideal * 0.25,
                    "{s} vs {ideal} of {count}"
                );
            }
        }
    }

    #[test]
    fn a_binary_stays_in_its_shard_whatever_else_is_there() {
        let s = Shard { index: 1, count: 3 };
        let a = s.keeps("gcc-O0", "p", "b");
        assert_eq!(a, s.keeps("gcc-O0", "p", "b"));
        assert!(keeps(None, "x", "y", "z"));
        assert!(keeps(Some(&Shard { index: 0, count: 1 }), "x", "y", "z"));
    }

    fn key(b: &str, p: &str, n: &str) -> Key {
        (b.to_string(), p.to_string(), n.to_string())
    }

    /// Every binary in exactly one shard, for any count and costs.
    #[test]
    fn the_balanced_shards_hold_every_binary_exactly_once() {
        let bins: Vec<(Key, f64)> = names()
            .into_iter()
            .enumerate()
            .map(|(i, (b, p, n))| (key(&b, &p, &n), ((i * 37) % 11) as f64 * 600.0))
            .collect();
        for count in 1..=8u32 {
            let of = assign(&bins, count);
            assert_eq!(of.len(), bins.len());
            for (k, _) in &bins {
                assert!(of[k] < count, "{k:?} {count}");
            }
        }
    }

    /// The same binaries and costs give the same shards in any order, ties
    /// included; one more binary does not reorder by chance.
    #[test]
    fn the_balanced_shards_are_deterministic() {
        let mut bins: Vec<(Key, f64)> = (0..30)
            .map(|i| {
                (
                    key("gcc-O0", "p", &format!("b{i:02}")),
                    if i % 3 == 0 { 3600.0 } else { 60.0 },
                )
            })
            .collect();
        let a = assign(&bins, 4);
        bins.reverse();
        assert_eq!(assign(&bins, 4), a);
        bins.swap(3, 17);
        assert_eq!(assign(&bins, 4), a);
        // equal costs: in (project, binary, build) order, round robin
        let same: Vec<(Key, f64)> = (0..8)
            .map(|i| (key("gcc-O0", "p", &format!("b{i}")), 1.0))
            .collect();
        let of = assign(&same, 4);
        for i in 0..8u32 {
            assert_eq!(of[&key("gcc-O0", "p", &format!("b{i}"))], i % 4);
        }
    }

    /// The expensive binaries are spread: 11 that use their whole budget and
    /// one cheap one over 4 shards hold at most 3 each (a hash put 5 in one).
    #[test]
    fn expensive_binaries_are_spread_over_the_shards() {
        let mut bins: Vec<(Key, f64)> = (0..11)
            .map(|i| (key(&format!("b{i:02}"), "p", "x"), 3600.0))
            .collect();
        bins.push((key("b99", "p", "x"), 30.0));
        let of = assign(&bins, 4);
        let mut heavy = [0; 4];
        for (k, c) in &bins {
            if *c > 1000.0 {
                heavy[of[k] as usize] += 1;
            }
        }
        heavy.sort();
        assert_eq!(heavy, [2, 3, 3, 3]);
    }

    /// The shards' total costs are what longest-processing-time first gives,
    /// not what an even count of binaries gives: 10 6 5 4 3 2 over two
    /// shards is 16 / 14 (one each in turn would be 18 / 12).
    #[test]
    fn the_shards_are_balanced_by_cost_not_by_count() {
        let bins: Vec<(Key, f64)> = [10.0, 6.0, 5.0, 4.0, 3.0, 2.0]
            .iter()
            .enumerate()
            .map(|(i, c)| (key("gcc-O0", "p", &format!("b{i}")), *c))
            .collect();
        let of = assign(&bins, 2);
        let mut load = [0.0; 2];
        for (k, c) in &bins {
            load[of[k] as usize] += c;
        }
        assert_eq!(load, [16.0, 14.0]);
    }

    #[test]
    fn a_binary_without_a_recorded_cost_counts_as_the_median() {
        let c: Costs = serde_json::from_str(
            r#"{"source": "t", "costs": {"t": {"x86_64": {"gcc-O0/p/a": 10, "gcc-O0/p/b": 30, "gcc-O0/p/c": 3600}}}}"#,
        )
        .unwrap();
        assert_eq!(c.of("t", "x86_64", "gcc-O0", "p", "c"), 3600.0);
        assert_eq!(c.of("t", "x86_64", "gcc-O0", "p", "new"), 30.0);
        assert_eq!(c.of("t", "armv7", "armv7-gcc-O0", "p", "a"), 30.0);
        assert_eq!(c.of("other", "x86_64", "gcc-O0", "p", "a"), 1.0);
        // an arch with costs of its own uses its own median, not the tool's
        let two: Costs = serde_json::from_str(
            r#"{"source": "t", "costs": {"t": {
                "x86_64": {"gcc-O0/p/a": 10, "gcc-O0/p/b": 20, "gcc-O0/p/c": 30},
                "armv7": {"armv7-gcc-O0/p/a": 1000, "armv7-gcc-O0/p/b": 2000, "armv7-gcc-O0/p/c": 3000}}}}"#,
        )
        .unwrap();
        assert_eq!(two.of("t", "x86_64", "gcc-O0", "p", "new"), 20.0);
        assert_eq!(two.of("t", "armv7", "armv7-gcc-O0", "p", "new"), 2000.0);
        // an arch without any: the median of all the tool's costs
        assert_eq!(two.of("t", "i686", "i686-gcc-O0", "p", "new"), 30.0);
    }

    /// A binary's copies in several builds, equal in cost, take turns over
    /// the shards (ties by project, binary, build), not one shard each build.
    #[test]
    fn copies_of_a_binary_across_builds_are_spread() {
        let mut bins = Vec::new();
        for b in ["clang-O0", "clang-O2", "gcc-O0", "gcc-O2"] {
            for n in ["x", "y"] {
                bins.push((key(b, "p", n), 100.0));
            }
        }
        let of = assign(&bins, 4);
        for n in ["x", "y"] {
            let mut shards: Vec<u32> = ["clang-O0", "clang-O2", "gcc-O0", "gcc-O2"]
                .iter()
                .map(|b| of[&key(b, "p", n)])
                .collect();
            shards.sort();
            assert_eq!(shards, [0, 1, 2, 3], "{n}");
        }
    }

    /// The installed plan refuses what it was not built for: a binary it does
    /// not hold, and a shard of another count. A silent fallback would let a
    /// binary land in no shard or in two.
    #[test]
    fn a_plan_refuses_a_binary_or_a_count_it_does_not_hold() {
        let plan = Plan::new(2, [(key("gcc-O0", "p", "a"), 1)].into());
        let s1 = Shard { index: 1, count: 2 };
        assert!(plan.holds(&s1, "gcc-O0", "p", "a"));
        assert!(!plan.holds(&Shard { index: 0, count: 2 }, "gcc-O0", "p", "a"));
        let missing = std::panic::catch_unwind(|| plan.holds(&s1, "gcc-O0", "p", "b"));
        assert!(missing.is_err());
        let other = std::panic::catch_unwind(|| {
            plan.holds(&Shard { index: 1, count: 4 }, "gcc-O0", "p", "a")
        });
        assert!(other.is_err());
    }

    /// The checked-in table parses, and names only tools the registry shards.
    #[test]
    fn the_pinned_table_reads() {
        let c = pinned();
        assert!(!c.source.is_empty());
        let reg: serde_json::Value =
            serde_json::from_str(include_str!("../../../ci/tools.json")).unwrap();
        for (tool, arches) in &c.costs {
            for arch in arches.keys() {
                assert!(
                    reg[tool]["shards"][arch].as_u64().is_some_and(|n| n > 1),
                    "{tool} {arch} is not sharded"
                );
            }
        }
    }
}
