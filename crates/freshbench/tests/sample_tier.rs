//! The micro tier: a tool-blind subset derived from the pinned M1 sample.

use std::collections::BTreeSet;
use std::path::PathBuf;

use freshbench::sample::Sample;
use freshbench::sample_tier::{check_against_parent, micro, MICRO_BUILDS, MICRO_QUOTA};

fn corpus(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/m1")
        .join(name)
}

fn parent_text() -> String {
    std::fs::read_to_string(corpus("sample.jsonl")).unwrap()
}

#[test]
fn the_pinned_sample_still_renders_byte_for_byte() {
    // the optional `tier` header field must not change the parent's bytes
    let text = parent_text();
    let s = Sample::parse(&text).unwrap();
    assert!(s.header.tier.is_none());
    assert_eq!(s.render().unwrap(), text);
}

#[test]
fn committed_micro_is_the_derivation_of_the_committed_sample() {
    let text = parent_text();
    let committed = std::fs::read_to_string(corpus("sample-micro.jsonl")).unwrap();
    let have = Sample::parse(&committed).unwrap();
    check_against_parent(&have, &text).unwrap();
    let want = micro(&Sample::parse(&text).unwrap(), &text).unwrap();
    assert_eq!(
        committed,
        want.render().unwrap(),
        "regenerate with: freshbench sample subset --out corpus/m1/sample-micro.jsonl"
    );
}

#[test]
fn micro_is_a_small_subset_of_the_parent_that_covers_every_axis() {
    let text = parent_text();
    let parent = Sample::parse(&text).unwrap();
    let m = micro(&parent, &text).unwrap();

    let parent_rows: BTreeSet<_> = parent.rows.iter().collect();
    assert!(m.rows.iter().all(|r| parent_rows.contains(r)));
    assert_eq!(m.header.builds, MICRO_BUILDS);
    assert!(m.rows.len() <= MICRO_BUILDS * MICRO_QUOTA.iter().sum::<usize>());
    assert!(
        m.rows.len() * 8 < parent.rows.len(),
        "a micro sample is small"
    );

    let set = |f: fn(&freshbench::sample::SampleRow) -> &String| -> BTreeSet<String> {
        m.rows.iter().map(|r| f(r).clone()).collect()
    };
    assert_eq!(set(|r| &r.arch).len(), 4, "every architecture");
    assert_eq!(set(|r| &r.compiler).len(), 2, "both compilers");
    assert_eq!(set(|r| &r.config).len(), 6, "every optimisation level");
    assert_eq!(
        set(|r| &r.project).len(),
        MICRO_BUILDS,
        "a project per build"
    );
    // no compiler is left with a sliver: clang and gcc get equal builds
    let clang = m.rows.iter().filter(|r| r.compiler == "clang").count();
    assert!(clang * 3 > m.rows.len() && clang * 3 < 2 * m.rows.len());
}

#[test]
fn micro_does_not_depend_on_the_order_of_the_parent_rows() {
    let text = parent_text();
    let mut parent = Sample::parse(&text).unwrap();
    let a = micro(&parent, &text).unwrap();
    parent.rows.reverse();
    let b = micro(&parent, &text).unwrap();
    assert_eq!(a, b);
}

#[test]
fn a_tampered_or_stale_micro_is_detected() {
    let text = parent_text();
    let parent = Sample::parse(&text).unwrap();
    let good = micro(&parent, &text).unwrap();
    check_against_parent(&good, &text).unwrap();

    // a different parent file (one row less)
    let mut shorter = parent.clone();
    shorter.rows.pop();
    shorter.header.rows -= 1;
    let shorter_text = shorter.render().unwrap();
    assert!(check_against_parent(&good, &shorter_text).is_err());

    // a row swapped for another row of the same parent: still a valid sample
    // file, no longer the derivation
    let mut swapped = good.clone();
    let have: BTreeSet<_> = good.rows.iter().collect();
    let other = parent
        .rows
        .iter()
        .find(|r| !have.contains(r) && r.build() == swapped.rows[0].build())
        .unwrap()
        .clone();
    swapped.rows[0] = other;
    swapped.rows.sort_by_key(|r| r.key());
    let swapped = Sample::parse(&swapped.render().unwrap()).unwrap();
    assert!(check_against_parent(&swapped, &text).is_err());
}

#[test]
fn a_tier_header_is_validated_without_the_parent() {
    let text = parent_text();
    let parent = Sample::parse(&text).unwrap();
    let good = micro(&parent, &text).unwrap();

    let mut bad = good.clone();
    bad.header
        .tier
        .as_mut()
        .unwrap()
        .quota
        .insert("3-5".into(), 9);
    assert!(Sample::parse(&bad.render().unwrap()).is_err());

    let mut bad = good.clone();
    bad.header.tier.as_mut().unwrap().rule = "mini-v9".into();
    assert!(Sample::parse(&bad.render().unwrap()).is_err());

    let mut bad = good.clone();
    bad.header.unbanded_functions = 4;
    assert!(Sample::parse(&bad.render().unwrap()).is_err());
}

#[test]
fn tiers_do_not_stack() {
    let text = parent_text();
    let parent = Sample::parse(&text).unwrap();
    let m = micro(&parent, &text).unwrap();
    let m_text = m.render().unwrap();
    assert!(micro(&m, &m_text).is_err());
}

#[test]
fn a_tier_says_what_it_is() {
    let text = parent_text();
    let parent = Sample::parse(&text).unwrap();
    let m = micro(&parent, &text).unwrap();
    let l = m.label();
    assert!(l.contains("micro") && l.contains("smoke signal") && l.contains("not the leaderboard"));
    assert!(!parent.label().contains("micro"));
}

mod cli {
    use std::process::Command;

    fn fb(args: &[&str]) -> std::process::Output {
        Command::new(env!("CARGO_BIN_EXE_freshbench"))
            .args(args)
            .output()
            .unwrap()
    }
    fn micro_path() -> String {
        super::corpus("sample-micro.jsonl").display().to_string()
    }
    fn sample_path() -> String {
        super::corpus("sample.jsonl").display().to_string()
    }

    #[test]
    fn subset_check_accepts_the_committed_tier_and_refuses_another_file() {
        let ok = fb(&[
            "sample",
            "subset",
            "--from",
            &sample_path(),
            "--check",
            &micro_path(),
        ]);
        assert!(
            ok.status.success(),
            "{}",
            String::from_utf8_lossy(&ok.stderr)
        );

        // a tier file compared with itself as the parent is not a derivation
        let bad = fb(&[
            "sample",
            "subset",
            "--from",
            &micro_path(),
            "--check",
            &micro_path(),
        ]);
        assert!(!bad.status.success());
        assert!(String::from_utf8_lossy(&bad.stderr).contains("already a tier"));
    }

    #[test]
    fn subset_needs_somewhere_to_write_or_something_to_check() {
        let o = fb(&["sample", "subset", "--from", &sample_path()]);
        assert!(!o.status.success());
        assert!(String::from_utf8_lossy(&o.stderr).contains("--out"));
    }

    #[test]
    fn subset_writes_a_byte_identical_file() {
        let d = tempfile::tempdir().unwrap();
        let out = d.path().join("m.jsonl");
        let o = fb(&[
            "sample",
            "subset",
            "--from",
            &sample_path(),
            "--out",
            out.to_str().unwrap(),
        ]);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(
            std::fs::read_to_string(out).unwrap(),
            std::fs::read_to_string(micro_path()).unwrap()
        );
    }

    #[test]
    fn the_site_is_never_built_from_a_tier() {
        let d = tempfile::tempdir().unwrap();
        let info = d.path().join("info.json");
        std::fs::write(&info, "{}").unwrap();
        let o = fb(&[
            "sample",
            "site",
            d.path().to_str().unwrap(),
            "--sample",
            &micro_path(),
            "--info",
            info.to_str().unwrap(),
            "--out",
            d.path().join("out").to_str().unwrap(),
        ]);
        assert!(!o.status.success());
        assert!(String::from_utf8_lossy(&o.stderr).contains("tier"));
        assert!(!d.path().join("out").exists());
    }
}
