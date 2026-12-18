//! Where a change landed: the verdicts of a base-against-head comparison,
//! counted per build (architecture, compiler, optimisation level).
//!
//! A sample spans several builds of the same sources, and a change to a
//! decompiler rarely moves them alike: a rule that helps `gcc -O2` code can
//! hurt `clang -Os` code, and a total over all builds averages that away. This
//! module only counts what `metric_delta` already decided, once per build:
//!
//! * the row verdicts (a function is *regressed* when any metric is proven
//!   worse, *improved* when one is proven better and none worse, *unproven*
//!   when only unproven moves are left, as in [`crate::metric_delta::Summary`]),
//!   so a build's numbers add up to the summary's, and
//! * the sum of the reported GED on the rows scored on both sides, so a mean
//!   can be shown. It is a mean of upper bounds where a GED is not exact, and
//!   it proves nothing; the verdict counts are what is proven.
//!
//! Nothing is weighed against anything else: a build with one regression and
//! five improvements is a build with a regression.
//!
//! NON_SCORING: reads rows and the verdicts of `metric_delta`; changes no row.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::metric_delta::V;
use crate::rows::Row;

/// One build's share of a comparison.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Cell {
    pub arch: String,
    pub compiler: String,
    pub config: String,
    /// rows (functions) of this build in the comparison
    pub rows: usize,
    /// functions with at least one metric proven worse (`mixed` ones included)
    pub regressed: usize,
    /// of those, the ones that also improved on another metric
    pub mixed: usize,
    /// functions with a proven improvement and nothing proven worse
    pub improved: usize,
    /// functions whose only moves are unproven
    pub uncertain: usize,
    pub unchanged: usize,
    /// rows with a GED on both sides, and the sum of that GED (upper bounds)
    /// on base and on head
    pub ged_rows: usize,
    pub ged_base_total: f64,
    pub ged_head_total: f64,
}

impl Cell {
    /// The build's name as the rows spell it (`gcc-O2`, `aarch64-clang-Os`).
    pub fn build(&self) -> String {
        crate::rows::build_name(&self.arch, &self.compiler, &self.config)
    }
    pub fn base_mean(&self) -> Option<f64> {
        (self.ged_rows > 0).then(|| self.ged_base_total / self.ged_rows as f64)
    }
    pub fn head_mean(&self) -> Option<f64> {
        (self.ged_rows > 0).then(|| self.ged_head_total / self.ged_rows as f64)
    }
}

/// The cells of the paired rows, ordered by (arch, compiler, config).
/// `verdicts[i]` is what `metric_delta` found for `pairs[i]` (empty: nothing
/// moved).
pub fn compute(pairs: &[(&Row, &Row)], verdicts: &[BTreeMap<String, V>]) -> Vec<Cell> {
    debug_assert_eq!(pairs.len(), verdicts.len());
    let mut by: BTreeMap<(String, String, String), Cell> = BTreeMap::new();
    for ((b, h), v) in pairs.iter().zip(verdicts) {
        let k = &b.key;
        let c = by
            .entry((k.arch.clone(), k.compiler.clone(), k.config.clone()))
            .or_insert_with(|| Cell {
                arch: k.arch.clone(),
                compiler: k.compiler.clone(),
                config: k.config.clone(),
                ..Cell::default()
            });
        c.rows += 1;
        let has = |x: V| v.values().any(|y| *y == x);
        match (has(V::Regressed), has(V::Improved), has(V::Uncertain)) {
            (true, imp, _) => {
                c.regressed += 1;
                c.mixed += imp as usize;
            }
            (false, true, _) => c.improved += 1,
            (false, false, true) => c.uncertain += 1,
            _ => c.unchanged += 1,
        }
        if let (Some(x), Some(y)) = (&b.ged, &h.ged) {
            c.ged_rows += 1;
            c.ged_base_total += x.value;
            c.ged_head_total += y.value;
        }
    }
    by.into_values().collect()
}

/// The order optimisation levels are read in: `O0 O1 O2 O3 Os Oz Ofast`, then
/// anything else (`O2-noinline`) by name, so a row of a map runs from the least
/// to the most optimised.
pub fn config_rank(config: &str) -> (usize, String) {
    const KNOWN: [&str; 7] = ["O0", "O1", "O2", "O3", "Os", "Oz", "Ofast"];
    let i = KNOWN
        .iter()
        .position(|k| *k == config)
        .unwrap_or(KNOWN.len());
    (i, config.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optimisation_levels_read_from_the_least_to_the_most_optimised() {
        let mut v = vec!["Os", "O2-noinline", "O3", "O0", "Ofast", "O1", "O2", "Oz"];
        v.sort_by_key(|c| config_rank(c));
        assert_eq!(
            v,
            ["O0", "O1", "O2", "O3", "Os", "Oz", "Ofast", "O2-noinline"]
        );
    }

    #[test]
    fn a_cell_spells_its_build_like_the_rows_do() {
        let c = Cell {
            arch: "aarch64".into(),
            compiler: "clang".into(),
            config: "Os".into(),
            ..Cell::default()
        };
        assert_eq!(c.build(), "aarch64-clang-Os");
        assert_eq!(c.base_mean(), None);
    }
}
