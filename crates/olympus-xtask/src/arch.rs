use crate::Violation;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    process::Command,
};
#[derive(Default)]
pub struct Rules {
    pub ci: CiRules,
    pub meta_rules: Vec<String>,
    pub source: BTreeMap<String, SourceRule>,
    pub crates: BTreeMap<String, CrateRules>,
}
#[derive(Default, Deserialize)]
pub struct SourceRule {
    #[serde(default)]
    pub allowed_crates: Vec<String>,
    #[serde(default)]
    pub allowed_files: Vec<String>,
    #[serde(default)]
    pub permit: Vec<Permit>,
    pub max_lines: Option<u32>,
}
#[derive(Default, Deserialize)]
pub struct Permit {
    pub path: String,
    pub lint: Option<String>,
}
#[derive(Default, Deserialize)]
pub struct CiRules {
    pub max_timeout_minutes: Option<u64>,
    #[serde(default)]
    pub permit_write: Vec<CiPermit>,
}
#[derive(Deserialize)]
pub struct CiPermit {
    pub workflow: String,
    pub job: String,
    pub scope: String,
}
#[derive(Default, Deserialize)]
struct RulesFile {
    #[serde(rename = "crate", default)]
    crates: BTreeMap<String, CrateRules>,
    #[serde(default)]
    ci: CiRules,
    #[serde(default)]
    meta: Meta,
    #[serde(default)]
    source: BTreeMap<String, SourceRule>,
}
#[derive(Default, Deserialize)]
struct Meta {
    #[serde(default)]
    rules: Vec<String>,
}
#[derive(Default, Deserialize)]
pub struct CrateRules {
    #[serde(default)]
    pub workspace: Vec<String>,
    #[serde(default)]
    pub external: Vec<String>,
    #[serde(default)]
    pub dev_workspace: Vec<String>,
    #[serde(default)]
    pub dev_external: Vec<String>,
    #[serde(default)]
    pub legacy: bool,
}
#[derive(Default, Deserialize, Serialize)]
pub struct Baseline {
    #[serde(default)]
    pub allow: Vec<Allow>,
}
#[derive(Clone, Deserialize, Serialize)]
pub struct Allow {
    pub rule: String,
    pub path: String,
    #[serde(default)]
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}
#[derive(Deserialize)]
pub struct Metadata {
    pub packages: Vec<Package>,
}
#[derive(Deserialize)]
pub struct Package {
    pub name: String,
    pub manifest_path: String,
    pub dependencies: Vec<Dependency>,
}
#[derive(Deserialize)]
pub struct Dependency {
    pub name: String,
    pub kind: Option<String>,
}
#[derive(Debug, thiserror::Error)]
pub enum ArchError {
    #[error("{path}: {source}")]
    Io {
        path: String,
        source: std::io::Error,
    },
    #[error("{path}: {source}")]
    Toml {
        path: String,
        source: toml::de::Error,
    },
    #[error("{0}")]
    Json(#[from] serde_json::Error),
    #[error("{message}")]
    Git { reference: String, message: String },
    #[error("{0}")]
    Metadata(String),
}
const RULES: &str = "tools/arch/rules.toml";
const BASE: &str = "tools/arch/baseline.toml";
pub fn load_rules(text: &str) -> Result<Rules, ArchError> {
    let r: RulesFile = toml::from_str(text).map_err(|source| ArchError::Toml {
        path: RULES.into(),
        source,
    })?;
    Ok(Rules {
        ci: r.ci,
        meta_rules: r.meta.rules,
        crates: r.crates,
        source: r.source,
    })
}
pub fn load_baseline(text: &str) -> Result<Baseline, ArchError> {
    let b: Baseline = toml::from_str(text).map_err(|source| ArchError::Toml {
        path: BASE.into(),
        source,
    })?;
    let mut keys = BTreeSet::new();
    for a in &b.allow {
        if a.count.is_some() == a.limit.is_some() || !keys.insert((&a.rule, &a.path, &a.detail)) {
            return Err(ArchError::Toml {
                path: BASE.into(),
                source: toml::de::Error::custom("invalid or duplicate baseline entry"),
            });
        }
    }
    Ok(b)
}
use serde::de::Error as _;
fn violation(rule: &str, path: String, detail: String, message: String) -> Violation {
    Violation {
        rule: rule.into(),
        path,
        line: 1,
        message,
        detail,
    }
}
pub fn check_dependencies(meta: &Metadata, rules: &Rules, root: &Path) -> Vec<Violation> {
    let mut out = vec![];
    let names: BTreeSet<_> = meta.packages.iter().map(|p| p.name.as_str()).collect();
    for p in &meta.packages {
        let path = Path::new(&p.manifest_path)
            .strip_prefix(root)
            .unwrap_or(Path::new(&p.manifest_path))
            .to_string_lossy()
            .replace('\\', "/");
        let Some(r) = rules.crates.get(&p.name) else {
            if rules.meta_rules.iter().any(|x| x == "dep-unlisted-crate") {
                out.push(violation(
                    "dep-unlisted-crate",
                    path,
                    String::new(),
                    format!("crate {} has no rules", p.name),
                ));
            }
            continue;
        };
        if !rules.meta_rules.iter().any(|x| x == "dep-allowlist") {
            continue;
        }
        for d in &p.dependencies {
            let kind = d.kind.as_deref().unwrap_or("normal");
            let workspace = names.contains(d.name.as_str());
            let list = match (workspace, kind == "dev") {
                (true, true) => &r.dev_workspace,
                (true, false) => &r.workspace,
                (false, true) => &r.dev_external,
                (false, false) => &r.external,
            };
            if (!workspace && r.legacy) || !list.contains(&d.name) {
                out.push(violation(
                    "dep-allowlist",
                    path.clone(),
                    format!("{}/{kind}", d.name),
                    format!("depends on {} ({kind}), not in the allow-list", d.name),
                ));
            }
        }
    }
    out
}
fn key(a: &Allow) -> (&str, &str, &str) {
    (&a.rule, &a.path, &a.detail)
}
pub fn apply_baseline(found: Vec<Violation>, base: &Baseline) -> Vec<Violation> {
    let mut used = vec![0u32; base.allow.len()];
    let mut out = vec![];
    for v in found {
        if v.rule == "src-file-size" {
            if let Some((i, a)) = base
                .allow
                .iter()
                .enumerate()
                .find(|(_, a)| a.rule == v.rule && a.path == v.path && a.limit.is_some())
            {
                let size = v.detail.parse::<u32>().unwrap_or(u32::MAX);
                used[i] = size;
                if size <= a.limit.unwrap_or(0) {
                    continue;
                }
            }
            out.push(v);
            continue;
        }
        if let Some((i, a)) = base.allow.iter().enumerate().find(|(_, a)| {
            key(a) == (v.rule.as_str(), v.path.as_str(), v.detail.as_str()) && a.count.is_some()
        }) {
            used[i] += 1;
            if used[i] <= a.count.unwrap_or(0) {
                continue;
            }
        }
        out.push(v)
    }
    for (i, a) in base.allow.iter().enumerate() {
        if let Some(limit) = a.limit
            && used[i] < limit
        {
            out.push(violation(
                "baseline-stale",
                BASE.into(),
                String::new(),
                format!("{} {}: limit {limit}, current {}", a.rule, a.path, used[i]),
            ));
        }
        if let Some(n) = a.count
            && (used[i] == 0 || used[i] < n)
        {
            out.push(violation(
                "baseline-stale",
                BASE.into(),
                String::new(),
                format!(
                    "{} {} {}: found {} of {n}",
                    a.rule, a.path, a.detail, used[i]
                ),
            ));
        }
    }
    out
}
pub fn check_growth(old: &Baseline, ids: &[String], new: &Baseline) -> Vec<Violation> {
    new.allow
        .iter()
        .filter(|a| match old.allow.iter().find(|b| key(a) == key(b)) {
            Some(b) => {
                a.count.unwrap_or(0) > b.count.unwrap_or(0)
                    || a.limit.unwrap_or(0) > b.limit.unwrap_or(0)
            }
            None => ids.contains(&a.rule),
        })
        .map(|a| {
            violation(
                "baseline-grown",
                BASE.into(),
                String::new(),
                format!("{} {} {} grew", a.rule, a.path, a.detail),
            )
        })
        .collect()
}
fn read(root: &Path, path: &str) -> Result<String, ArchError> {
    match fs::read_to_string(root.join(path)) {
        Ok(s) => Ok(s),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(source) => Err(ArchError::Io {
            path: path.into(),
            source,
        }),
    }
}
fn historical(root: &Path, reference: &str, path: &str) -> Result<String, ArchError> {
    let output = Command::new("git")
        .current_dir(root)
        .args(["cat-file", "-e", &format!("{reference}:{path}")])
        .output()
        .map_err(|source| ArchError::Io {
            path: "git".into(),
            source,
        })?;
    if !output.status.success() {
        let tree = Command::new("git")
            .current_dir(root)
            .args(["ls-tree", "-r", "--name-only", reference, "--", path])
            .output()
            .map_err(|source| ArchError::Io {
                path: "git".into(),
                source,
            })?;
        if tree.status.success() && tree.stdout.is_empty() {
            return Ok(String::new());
        }
        return Err(ArchError::Git {
            reference: reference.into(),
            message: String::from_utf8_lossy(&output.stderr).into_owned(),
        });
    }
    let o = Command::new("git")
        .current_dir(root)
        .args(["show", &format!("{reference}:{path}")])
        .output()
        .map_err(|source| ArchError::Io {
            path: "git".into(),
            source,
        })?;
    if !o.status.success() {
        return Err(ArchError::Git {
            reference: reference.into(),
            message: String::from_utf8_lossy(&o.stderr).into_owned(),
        });
    }
    Ok(String::from_utf8_lossy(&o.stdout).into_owned())
}
#[derive(Default)]
pub struct ArchOptions {
    pub against: Option<String>,
}
pub fn evaluate(root: &Path) -> Result<(Vec<Violation>, Baseline, Rules), ArchError> {
    let rules = load_rules(&read(root, RULES)?)?;
    let baseline = load_baseline(&read(root, BASE)?)?;
    let o = Command::new("cargo")
        .current_dir(root)
        .env("CARGO_NET_OFFLINE", "true")
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .output()
        .map_err(|source| ArchError::Io {
            path: "cargo".into(),
            source,
        })?;
    if !o.status.success() {
        return Err(ArchError::Metadata(
            String::from_utf8_lossy(&o.stderr).into_owned(),
        ));
    }
    let meta: Metadata = serde_json::from_slice(&o.stdout)?;
    let canonical = fs::canonicalize(root).map_err(|source| ArchError::Io {
        path: root.display().to_string(),
        source,
    })?;
    let mut found = check_dependencies(&meta, &rules, &canonical);
    found.extend(crate::scan_sources(&canonical, &rules));
    found.extend(crate::check_workflows(&canonical, &rules));
    Ok((found, baseline, rules))
}
pub fn run_arch(root: &Path, options: &ArchOptions) -> Result<Vec<Violation>, ArchError> {
    let (found, base, mut rules) = evaluate(root)?;
    let mut result = apply_baseline(found, &base);
    if result.iter().any(|v| v.rule == "baseline-stale")
        && let Some(size) = rules.source.get_mut("src-file-size")
    {
        size.max_lines = Some(0);
        let sizes = crate::scan_sources(root, &rules);
        for entry in base
            .allow
            .iter()
            .filter(|a| a.rule == "src-file-size" && a.limit.is_some())
        {
            let current = sizes
                .iter()
                .find(|v| v.rule == "src-file-size" && v.path == entry.path)
                .and_then(|v| v.detail.parse::<u32>().ok())
                .unwrap_or(0);
            for v in result.iter_mut().filter(|v| {
                v.rule == "baseline-stale"
                    && v.message
                        .starts_with(&format!("{} {}:", entry.rule, entry.path))
            }) {
                v.message = format!(
                    "{} {}: limit {}, current {current}",
                    entry.rule,
                    entry.path,
                    entry.limit.unwrap_or(0)
                );
            }
        }
    }
    if let Some(reference) = &options.against {
        let o = Command::new("git")
            .current_dir(root)
            .args(["rev-parse", "--verify", &format!("{reference}^{{commit}}")])
            .output()
            .map_err(|source| ArchError::Io {
                path: "git".into(),
                source,
            })?;
        if !o.status.success() {
            return Err(ArchError::Git {
                reference: reference.clone(),
                message: format!("cannot resolve {reference}"),
            });
        }
        let old = load_baseline(&historical(root, reference, BASE)?)?;
        let rules = load_rules(&historical(root, reference, RULES)?)?;
        result.extend(check_growth(&old, &rules.meta_rules, &base));
    }
    Ok(result)
}
pub fn write_baseline(root: &Path, init: bool) -> Result<bool, ArchError> {
    let path = root.join(BASE);
    if init && path.exists() {
        return Err(ArchError::Metadata("baseline already exists".into()));
    }
    let (found, old, _) = evaluate(root)?;
    let mut counts: BTreeMap<(String, String, String), u32> = BTreeMap::new();
    for v in found {
        if v.rule == "src-file-size" {
            counts.insert(
                (v.rule, v.path, String::new()),
                v.detail.parse().unwrap_or(0),
            );
        } else {
            *counts.entry((v.rule, v.path, v.detail)).or_default() += 1;
        }
    }
    let mut b = Baseline {
        allow: counts
            .into_iter()
            .map(|((rule, path, detail), count)| Allow {
                count: (rule != "src-file-size").then_some(count),
                limit: (rule == "src-file-size").then_some(count),
                rule,
                path,
                detail,
            })
            .collect(),
    };
    if !init {
        b.allow.extend(
            old.allow
                .iter()
                .filter(|a| a.limit.is_some() && a.rule != "src-file-size")
                .cloned(),
        );
        let ids = b.allow.iter().map(|a| a.rule.clone()).collect::<Vec<_>>();
        if !check_growth(&old, &ids, &b).is_empty() {
            return Ok(false);
        }
    }
    fs::create_dir_all(root.join("tools/arch")).map_err(|source| ArchError::Io {
        path: BASE.into(),
        source,
    })?;
    fs::write(
        path,
        toml::to_string_pretty(&b).map_err(|e| ArchError::Metadata(e.to_string()))?,
    )
    .map_err(|source| ArchError::Io {
        path: BASE.into(),
        source,
    })?;
    Ok(true)
}

pub fn init_baseline_for(root: &Path, ids: &[String]) -> Result<(), ArchError> {
    let (found, mut base, rules) = evaluate(root)?;
    if ids.is_empty()
        || ids
            .iter()
            .any(|id| !rules.meta_rules.contains(id) || base.allow.iter().any(|a| &a.rule == id))
    {
        return Err(ArchError::Metadata(
            "unknown rule or baseline entry already exists".into(),
        ));
    }
    let mut counts = BTreeMap::new();
    for v in found.into_iter().filter(|v| ids.contains(&v.rule)) {
        if v.rule == "src-file-size" {
            counts.insert(
                (v.rule, v.path, String::new()),
                v.detail.parse().unwrap_or(0),
            );
        } else {
            *counts.entry((v.rule, v.path, v.detail)).or_insert(0u32) += 1;
        }
    }
    base.allow.extend(
        counts
            .into_iter()
            .map(|((rule, path, detail), count)| Allow {
                count: (rule != "src-file-size").then_some(count),
                limit: (rule == "src-file-size").then_some(count),
                rule,
                path,
                detail,
            }),
    );
    fs::write(
        root.join(BASE),
        toml::to_string_pretty(&base).map_err(|e| ArchError::Metadata(e.to_string()))?,
    )
    .map_err(|source| ArchError::Io {
        path: BASE.into(),
        source,
    })?;
    Ok(())
}
