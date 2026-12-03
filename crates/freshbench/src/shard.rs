//! A shard of a job's binaries: `--shard K/N` keeps the binaries whose identity
//! hashes to K modulo N.
//!
//! A CI job that decompiles every build of a project (or every binary of a
//! 12-build project) can take longer than the job's deadline for a slow tool
//! (rev.ng on armv7). The sweep plan then runs N jobs for it, each with one
//! shard. The shard of a binary depends on nothing but its name (build, project,
//! binary), so `decompile`, `boundaries` and `rescore` of one job agree on it
//! without sharing a list, and the N jobs together hold every binary once.
//! Reuse keys are per binary and do not mention the shard.

use std::str::FromStr;

use anyhow::{bail, Context as _};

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
    /// Whether this shard holds the binary.
    pub fn keeps(&self, build: &str, project: &str, binary: &str) -> bool {
        if self.count == 1 {
            return true;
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
}
