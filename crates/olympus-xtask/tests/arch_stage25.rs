use olympus_xtask::{
    ByteSpan, check_growth, extract_movable_item, load_baseline, load_rules, scan_source_findings,
    scan_sources,
};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Fixture(PathBuf);
impl Fixture {
    fn new(src: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "stage25-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let p = root.join("crates/domain/src/lib.rs");
        fs::create_dir_all(
            p.parent()
                .unwrap_or_else(|| panic!("fixture path has no parent")),
        )
        .unwrap_or_else(|error| panic!("fixture operation failed: {error}"));
        fs::write(p, src).unwrap_or_else(|error| panic!("fixture operation failed: {error}"));
        Self(root)
    }
    fn rules() -> olympus_xtask::Rules {
        load_rules("[source.src-no-sqlx]\nallowed_crates=['olympus-postgres']\n")
            .unwrap_or_else(|error| panic!("fixture operation failed: {error}"))
    }
    fn findings(&self) -> Vec<olympus_xtask::SourceFinding> {
        scan_source_findings(&self.0, &Self::rules())
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
#[test]
fn finding_exact_bytes() {
    let f = Fixture::new("use sqlx::Pool;\n");
    let x = f.findings();
    let v = x
        .iter()
        .find(|x| x.violation.rule == "src-no-sqlx")
        .unwrap();
    assert_eq!(
        &"use sqlx::Pool;\n"[v.span.unwrap().start..v.span.unwrap().end],
        "sqlx::Pool"
    );
}
#[test]
fn attributes_included() {
    let s = "#[derive(Debug)]\npub struct S;\n";
    let b = extract_movable_item(
        s,
        ByteSpan {
            start: s.find("struct").unwrap(),
            end: s.find("struct").unwrap() + 6,
        },
    )
    .unwrap();
    assert_eq!(&s[b.start..b.end], "#[derive(Debug)]\npub struct S;");
}
#[test]
fn variant_is_smallest() {
    let s = "enum E { A, B(u8), }";
    let n = s.find("B(u8)").unwrap();
    let b = extract_movable_item(
        s,
        ByteSpan {
            start: n,
            end: n + 1,
        },
    )
    .unwrap();
    assert_eq!(&s[b.start..b.end], "B(u8)");
}
#[test]
fn variant_excludes_comma() {
    let s = "enum E { A, B(u8), }";
    let n = s.find("B(u8)").unwrap();
    let b = extract_movable_item(
        s,
        ByteSpan {
            start: n,
            end: n + 1,
        },
    )
    .unwrap();
    assert!(!s[b.start..b.end].ends_with(','));
}
#[test]
fn unsupported_item_rejected() {
    assert_eq!(
        extract_movable_item("const X: i32 = 1;", ByteSpan { start: 0, end: 5 }),
        Err(olympus_xtask::ItemSpanError::UnsupportedItem)
    );
}
#[test]
fn nested_function_item_rejected() {
    let source = "fn outer() { fn inner() {} }";
    let start = source
        .find("inner")
        .unwrap_or_else(|| panic!("missing fixture token"));
    assert_eq!(
        extract_movable_item(
            source,
            ByteSpan {
                start,
                end: start + 5
            }
        ),
        Err(olympus_xtask::ItemSpanError::UnsupportedItem)
    );
}
#[test]
fn invalid_utf8_boundary_rejected() {
    let s = "// é\nfn f() {}";
    assert_eq!(
        extract_movable_item(s, ByteSpan { start: 4, end: 5 }),
        Err(olympus_xtask::ItemSpanError::InvalidUtf8Boundary)
    );
}
#[test]
fn ambiguous_or_overlapping_rejected() {
    assert_eq!(
        extract_movable_item("", ByteSpan { start: 0, end: 0 }),
        Err(olympus_xtask::ItemSpanError::InvalidBounds)
    );
    assert_eq!(
        extract_movable_item("fn f() {}", ByteSpan { start: 0, end: 100 }),
        Err(olympus_xtask::ItemSpanError::InvalidBounds)
    );
}
#[test]
fn existing_findings_unchanged() {
    let f = Fixture::new("use sqlx::Pool;\n");
    let old = scan_sources(&f.0, &Fixture::rules());
    assert_eq!(
        f.findings()
            .into_iter()
            .map(|x| x.violation)
            .collect::<Vec<_>>(),
        old
    );
}
#[test]
fn multibyte_newline_offsets() {
    let f = Fixture::new("// é\nuse sqlx::Pool;\n");
    let x = f
        .findings()
        .into_iter()
        .find(|x| x.violation.rule == "src-no-sqlx")
        .unwrap();
    let b = x.span.unwrap();
    assert_eq!(&"// é\nuse sqlx::Pool;\n"[b.start..b.end], "sqlx::Pool");
}
#[test]
fn file_size_and_parse_have_no_span() {
    let parse = Fixture::new("fn broken( {");
    let parse_findings = parse.findings();
    let diagnostic = parse_findings
        .iter()
        .find(|x| x.violation.rule == "src-parse")
        .unwrap_or_else(|| panic!("missing parse diagnostic"));
    assert_eq!(diagnostic.span, None);

    let size = Fixture::new("fn a() {}\nfn b() {}\n");
    let rules = load_rules("[source.src-file-size]\nmax_lines=1\n")
        .unwrap_or_else(|error| panic!("fixture operation failed: {error}"));
    let findings = scan_source_findings(&size.0, &rules);
    let diagnostic = findings
        .iter()
        .find(|x| x.violation.rule == "src-file-size")
        .unwrap_or_else(|| panic!("missing file-size diagnostic"));
    assert_eq!(diagnostic.span, None);
}
#[test]
fn ordinary_growth_unchanged() {
    let o = load_baseline("[[allow]]\nrule='x'\npath='p'\ndetail=''\ncount=1\n").unwrap();
    let n = load_baseline("[[allow]]\nrule='x'\npath='p'\ndetail=''\ncount=2\n").unwrap();
    assert!(!check_growth(&o, &["x".into()], &n).is_empty());
}
#[test]
fn stale_baseline_unchanged() {
    let o = load_baseline("[[allow]]\nrule='x'\npath='p'\ndetail=''\ncount=1\n").unwrap();
    let stale = olympus_xtask::apply_baseline(Vec::new(), &o);
    assert_eq!(stale.len(), 1);
    assert_eq!(stale[0].rule, "baseline-stale");
    assert!(stale[0].message.contains("found 0 of 1"));
}

#[test]
fn attributed_variant_includes_attribute_and_excludes_comma() {
    let source = "enum E { A, #[allow(dead_code)] B(u8), }";
    let start = source
        .find("B(u8)")
        .unwrap_or_else(|| panic!("missing fixture token"));
    let finding = ByteSpan {
        start,
        end: start + 1,
    };
    let item = extract_movable_item(source, finding)
        .unwrap_or_else(|error| panic!("variant extraction failed: {error:?}"));
    assert_eq!(&source[item.start..item.end], "#[allow(dead_code)] B(u8)");
    assert!(!source[item.start..item.end].ends_with(','));
}

#[test]
fn nested_finding_span_is_unlocatable() {
    let source = "fn outer() { fn inner() { use sqlx::Pool; } }";
    let finding_start = source
        .find("sqlx::Pool")
        .unwrap_or_else(|| panic!("missing fixture token"));
    assert_eq!(
        extract_movable_item(
            source,
            ByteSpan {
                start: finding_start,
                end: finding_start + "sqlx::Pool".len()
            }
        ),
        Err(olympus_xtask::ItemSpanError::UnsupportedItem)
    );
}
