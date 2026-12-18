//! Where a GED comes from, read off the rows alone.
//!
//! The cost model of `ged.rs` is unit cost: a node or an edge inserted or
//! deleted costs 1, a node relabelled costs 1 when its label differs. So a
//! graph with `d_n` more or fewer nodes and `d_e` more or fewer edges than the
//! source cannot be closer than `|d_n| + |d_e|`, and the engine uses exactly
//! that as its lower bound. A reported GED `g` therefore splits into
//!
//! * the **node gap** `|d_n|` and the **edge gap** `|d_e|`: edits the size
//!   difference alone forces, and
//! * **beyond the gap** `g - |d_n| - |d_e|` (never negative): edits the sizes do
//!   not explain, relabelled nodes and rewired edges (a block that is the
//!   right size but the wrong shape).
//!
//! The sign of the gap says which way the output is wrong: more nodes than the
//! source (a block split or duplicated), fewer (blocks merged or dropped).
//!
//! This is a decomposition of the number, not the edit path: the path is not
//! in a row, and recording it would change the scorer (and so every published
//! score's identity), which a developer view must not do. When a GED is not
//! exact it is an upper bound, and so is the part beyond the gap; the gaps are
//! exact either way.
//!
//! NON_SCORING: reads the size fields rows already carry; no row changes.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::bands::BANDS;
use crate::rows::{GedScore, Outcome, Row};

/// One GED split into its parts.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Parts {
    /// output nodes minus source nodes (positive: the output has more)
    pub node_gap: i64,
    /// output edges minus source edges
    pub edge_gap: i64,
    /// the reported GED (an upper bound unless `exact`)
    pub value: f64,
    pub exact: bool,
}

impl Parts {
    pub fn node_floor(&self) -> f64 {
        self.node_gap.unsigned_abs() as f64
    }
    pub fn edge_floor(&self) -> f64 {
        self.edge_gap.unsigned_abs() as f64
    }
    /// edits the size gap does not explain
    pub fn beyond(&self) -> f64 {
        (self.value - self.node_floor() - self.edge_floor()).max(0.0)
    }
}

/// Why a GED has no split.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skip {
    /// a graph size is missing (an older scorer's row)
    NoSizes,
    /// the GED is below the size floor, which a valid GED never is: the row is
    /// not trusted for a split and is counted, never silently dropped
    BelowFloor,
}

impl Skip {
    pub fn key(self) -> &'static str {
        match self {
            Skip::NoSizes => "no_sizes",
            Skip::BelowFloor => "below_size_floor",
        }
    }
}

pub fn decompose(g: &GedScore) -> Result<Parts, Skip> {
    let (Some(sn), Some(se), Some(on), Some(oe)) = (
        g.source_nodes,
        g.source_edges,
        g.output_nodes,
        g.output_edges,
    ) else {
        return Err(Skip::NoSizes);
    };
    let p = Parts {
        node_gap: on as i64 - sn as i64,
        edge_gap: oe as i64 - se as i64,
        value: g.value,
        exact: g.exact,
    };
    if p.value + 1e-9 < p.node_floor() + p.edge_floor() {
        return Err(Skip::BelowFloor);
    }
    Ok(p)
}

/// The sums and counts of one side over the rows both sides have.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Side {
    pub rows: usize,
    pub ged: f64,
    pub node_gap_total: f64,
    pub edge_gap_total: f64,
    pub beyond_total: f64,
    /// rows whose output has more / fewer / as many nodes as the source
    pub nodes_more: usize,
    pub nodes_fewer: usize,
    pub nodes_same: usize,
    /// the same for edges
    pub edges_more: usize,
    pub edges_fewer: usize,
    pub edges_same: usize,
    /// mean signed gaps: positive means the output is larger on average
    pub mean_node_gap: Option<f64>,
    pub mean_edge_gap: Option<f64>,
    /// rows whose GED is exact
    pub exact_rows: usize,
}

impl Side {
    fn add(&mut self, p: &Parts) {
        self.rows += 1;
        self.ged += p.value;
        self.node_gap_total += p.node_floor();
        self.edge_gap_total += p.edge_floor();
        self.beyond_total += p.beyond();
        let tally = |gap: i64, more: &mut usize, fewer: &mut usize, same: &mut usize| match gap {
            g if g > 0 => *more += 1,
            g if g < 0 => *fewer += 1,
            _ => *same += 1,
        };
        tally(
            p.node_gap,
            &mut self.nodes_more,
            &mut self.nodes_fewer,
            &mut self.nodes_same,
        );
        tally(
            p.edge_gap,
            &mut self.edges_more,
            &mut self.edges_fewer,
            &mut self.edges_same,
        );
        self.exact_rows += p.exact as usize;
        // running sums of the signed gaps, turned into means by `finish`
        *self.mean_node_gap.get_or_insert(0.0) += p.node_gap as f64;
        *self.mean_edge_gap.get_or_insert(0.0) += p.edge_gap as f64;
    }

    fn finish(mut self) -> Self {
        let n = self.rows as f64;
        self.mean_node_gap = self.mean_node_gap.filter(|_| self.rows > 0).map(|s| s / n);
        self.mean_edge_gap = self.mean_edge_gap.filter(|_| self.rows > 0).map(|s| s / n);
        self
    }

    /// The part of the GED beyond the size gap, as a share of the GED.
    pub fn beyond_share(&self) -> Option<f64> {
        (self.ged > 0.0).then(|| self.beyond_total / self.ged)
    }
}

/// One source-size band, base against head, on the rows both sides have.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BandRow {
    pub band: String,
    pub rows: usize,
    pub base_mean_ged: f64,
    pub head_mean_ged: f64,
    pub base_beyond_share: Option<f64>,
    pub head_beyond_share: Option<f64>,
}

/// The split of one graph kind's GED, base against head.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GraphBreakdown {
    /// rows scored on both sides with a split on both
    pub common: usize,
    /// rows left out and why (`no_sizes`, `below_size_floor`, `source_differs`)
    pub skipped: BTreeMap<String, usize>,
    pub base: Side,
    pub head: Side,
    /// by the source graph's node count, in `bands::BANDS` order, bands with
    /// no row left out
    pub bands: Vec<BandRow>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Breakdown {
    pub cfg: GraphBreakdown,
    pub joern: GraphBreakdown,
}

fn graph(pairs: &[(&Row, &Row)], pick: fn(&Row) -> Option<&GedScore>) -> GraphBreakdown {
    let mut out = GraphBreakdown::default();
    // per band: (rows, base ged, head ged, base beyond, head beyond)
    let mut bands: BTreeMap<&'static str, (usize, f64, f64, f64, f64)> = BTreeMap::new();
    for (b, h) in pairs {
        let (Some(bg), Some(hg)) = (pick(b), pick(h)) else {
            continue;
        };
        if b.outcome != Outcome::Scored || h.outcome != Outcome::Scored {
            continue;
        }
        let skip = |out: &mut GraphBreakdown, why: &str| {
            *out.skipped.entry(why.to_string()).or_default() += 1;
        };
        let (bp, hp) = match (decompose(bg), decompose(hg)) {
            (Ok(x), Ok(y)) => (x, y),
            (Err(e), _) | (_, Err(e)) => {
                skip(&mut out, e.key());
                continue;
            }
        };
        // one source function: its size is the same on both sides
        if bg.source_nodes != hg.source_nodes || bg.source_edges != hg.source_edges {
            skip(&mut out, "source_differs");
            continue;
        }
        out.common += 1;
        out.base.add(&bp);
        out.head.add(&hp);
        let band = crate::bands::band(bg.source_nodes);
        let e = bands.entry(band).or_default();
        e.0 += 1;
        e.1 += bp.value;
        e.2 += hp.value;
        e.3 += bp.beyond();
        e.4 += hp.beyond();
    }
    out.base = std::mem::take(&mut out.base).finish();
    out.head = std::mem::take(&mut out.head).finish();
    let share = |beyond: f64, ged: f64| (ged > 0.0).then(|| beyond / ged);
    for (name, _, _) in BANDS {
        if let Some(&(n, bg, hg, bb, hb)) = bands.get(name) {
            out.bands.push(BandRow {
                band: name.to_string(),
                rows: n,
                base_mean_ged: bg / n as f64,
                head_mean_ged: hg / n as f64,
                base_beyond_share: share(bb, bg),
                head_beyond_share: share(hb, hg),
            });
        }
    }
    out
}

/// The split of both GEDs over the rows scored on both sides.
pub fn compute(pairs: &[(&Row, &Row)]) -> Breakdown {
    Breakdown {
        cfg: graph(pairs, |r| r.ged.as_ref()),
        joern: graph(pairs, |r| r.joern_ged.as_ref()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ged(value: f64, exact: bool, src: (u32, u32), out: (u32, u32)) -> GedScore {
        GedScore {
            value,
            exact,
            source_nodes: Some(src.0),
            source_edges: Some(src.1),
            output_nodes: Some(out.0),
            output_edges: Some(out.1),
            ..Default::default()
        }
    }

    fn row(f: &str, g: GedScore) -> Row {
        let mut v = serde_json::json!({
            "project": "p", "arch": "x86_64", "compiler": "gcc", "config": "O2",
            "binary": "b", "function": f, "tool": "t", "scorer": "s", "outcome": "scored",
        });
        v["ged"] = serde_json::to_value(&g).unwrap();
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn a_ged_splits_into_its_size_gap_and_what_the_sizes_do_not_explain() {
        // 3 more nodes, 1 fewer edge: at least 4 edits whatever the shape
        let p = decompose(&ged(9.0, true, (5, 6), (8, 5))).unwrap();
        assert_eq!((p.node_gap, p.edge_gap), (3, -1));
        assert_eq!(
            (p.node_floor(), p.edge_floor(), p.beyond()),
            (3.0, 1.0, 5.0)
        );
        // the right size, the wrong shape: all of it is beyond the gap
        let p = decompose(&ged(4.0, true, (5, 6), (5, 6))).unwrap();
        assert_eq!((p.node_floor() + p.edge_floor(), p.beyond()), (0.0, 4.0));
        // a GED that is exactly the size gap has nothing beyond it
        assert_eq!(
            decompose(&ged(4.0, true, (5, 6), (8, 5))).unwrap().beyond(),
            0.0
        );
    }

    #[test]
    fn a_row_that_cannot_be_split_says_why() {
        let mut g = ged(4.0, true, (5, 6), (5, 6));
        g.output_edges = None;
        assert_eq!(decompose(&g), Err(Skip::NoSizes));
        // below the engine's own lower bound: not a GED this cost model gives
        assert_eq!(
            decompose(&ged(2.0, true, (5, 6), (8, 5))),
            Err(Skip::BelowFloor)
        );
    }

    #[test]
    fn the_floor_is_the_engines_own_lower_bound() {
        // the claim in the module docs, checked against ged.rs on real graphs
        use crate::cfg::{Graph, Label};
        let g = |n: usize, edges: Vec<(u32, u32)>| Graph {
            labels: vec![Label::Block; n],
            edges,
        };
        let (a, b) = (
            g(4, vec![(0, 1), (1, 2), (2, 3)]),
            g(6, vec![(0, 1), (1, 2)]),
        );
        let d = crate::ged::distance(&a, &b);
        let floor = (6i64 - 4).unsigned_abs() + (2i64 - 3).unsigned_abs();
        assert_eq!(crate::ged::lower_bound(&a, &b), floor);
        assert!(d.value >= floor);
    }

    #[test]
    fn totals_say_which_way_outputs_are_wrong_and_bands_split_by_source_size() {
        let (a0, a1) = (
            row("a", ged(6.0, true, (5, 6), (8, 6))),
            row("a", ged(2.0, true, (5, 6), (5, 6))),
        );
        let (b0, b1) = (
            row("b", ged(5.0, false, (30, 40), (28, 40))),
            row("b", ged(5.0, false, (30, 40), (28, 40))),
        );
        let pairs = vec![(&a0, &a1), (&b0, &b1)];
        let bd = compute(&pairs).cfg;
        assert_eq!(bd.common, 2);
        // base: a has 3 more nodes, b has 2 fewer
        assert_eq!(
            (bd.base.nodes_more, bd.base.nodes_fewer, bd.base.nodes_same),
            (1, 1, 0)
        );
        assert_eq!(bd.base.mean_node_gap, Some(0.5));
        assert_eq!(
            (bd.base.ged, bd.base.node_gap_total, bd.base.beyond_total),
            (11.0, 5.0, 6.0)
        );
        // head: a is the right size now
        assert_eq!((bd.head.nodes_more, bd.head.nodes_same), (0, 1));
        assert_eq!(bd.head.exact_rows, 1);
        // the parts always add up to the GED
        for s in [&bd.base, &bd.head] {
            assert_eq!(s.node_gap_total + s.edge_gap_total + s.beyond_total, s.ged);
        }
        let names: Vec<_> = bd.bands.iter().map(|b| b.band.as_str()).collect();
        assert_eq!(names, ["3-5", "21-50"]);
        assert_eq!(
            (bd.bands[0].base_mean_ged, bd.bands[0].head_mean_ged),
            (6.0, 2.0)
        );
        // a Joern GED is absent here: its split is empty, not an error
        assert_eq!(compute(&pairs).joern, GraphBreakdown::default());
    }

    #[test]
    fn rows_left_out_are_counted_by_reason() {
        let (a0, a1) = (
            row("a", ged(6.0, true, (5, 6), (8, 6))),
            row("a", ged(6.0, true, (7, 6), (8, 6))), // another source on head
        );
        let (b0, b1) = (
            row("b", ged(1.0, true, (5, 6), (8, 6))), // below the floor
            row("b", ged(5.0, true, (5, 6), (8, 6))),
        );
        let bd = compute(&[(&a0, &a1), (&b0, &b1)]).cfg;
        assert_eq!(bd.common, 0);
        assert_eq!(bd.skipped["source_differs"], 1);
        assert_eq!(bd.skipped["below_size_floor"], 1);
        assert!(bd.bands.is_empty());
    }
}
