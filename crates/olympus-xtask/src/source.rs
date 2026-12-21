use crate::{Rules, Violation};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};
use syn::{
    spanned::Spanned,
    visit::{self, Visit},
};

pub fn scan_sources(root: &Path, rules: &Rules) -> Vec<Violation> {
    scan_source_findings(root, rules)
        .into_iter()
        .map(|f| f.violation)
        .collect()
}
pub fn scan_source_findings(root: &Path, rules: &Rules) -> Vec<SourceFinding> {
    fn module_refs(
        items: &[syn::Item],
        base: &Path,
        inherited_test: bool,
        test: &mut BTreeSet<PathBuf>,
        production: &mut BTreeSet<PathBuf>,
    ) {
        for item in items {
            let syn::Item::Mod(module) = item else {
                continue;
            };
            let is_test = inherited_test || skip(&module.attrs);
            let override_path = module.attrs.iter().find_map(|attr| {
                if let syn::Meta::NameValue(value) = &attr.meta
                    && attr.path().is_ident("path")
                    && let syn::Expr::Lit(expr) = &value.value
                    && let syn::Lit::Str(path) = &expr.lit
                {
                    Some(path.value())
                } else {
                    None
                }
            });
            if let Some((_, nested)) = &module.content {
                let nested_base =
                    base.join(override_path.unwrap_or_else(|| module.ident.to_string()));
                module_refs(nested, &nested_base, is_test, test, production);
            } else {
                let refs = if is_test {
                    &mut *test
                } else {
                    &mut *production
                };
                if let Some(path) = override_path {
                    refs.insert(base.join(path));
                } else {
                    refs.insert(base.join(format!("{}.rs", module.ident)));
                    refs.insert(base.join(module.ident.to_string()).join("mod.rs"));
                }
            }
        }
    }
    fn normalize(path: &Path) -> PathBuf {
        let mut result = PathBuf::new();
        for part in path.components() {
            match part {
                std::path::Component::ParentDir => {
                    result.pop();
                }
                std::path::Component::CurDir => {}
                other => result.push(other.as_os_str()),
            }
        }
        result
    }
    fn graph(dir: &Path, edges: &mut BTreeMap<PathBuf, (BTreeSet<PathBuf>, BTreeSet<PathBuf>)>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                graph(&path, edges);
                continue;
            }
            if path.extension().is_none_or(|x| x != "rs") {
                continue;
            }
            let mut test = BTreeSet::new();
            let mut production = BTreeSet::new();
            if let Ok(text) = fs::read_to_string(&path)
                && let Ok(file) = syn::parse_file(&text)
                && let Some(parent) = path.parent()
            {
                let stem = path.file_stem().and_then(|x| x.to_str()).unwrap_or("");
                let base = if ["lib", "main", "mod"].contains(&stem) {
                    parent.to_path_buf()
                } else {
                    parent.join(stem)
                };
                module_refs(&file.items, &base, false, &mut test, &mut production);
            }
            edges.insert(
                normalize(&path),
                (
                    test.iter().map(|p| normalize(p)).collect(),
                    production.iter().map(|p| normalize(p)).collect(),
                ),
            );
        }
    }
    fn exclusions(dir: &Path) -> BTreeSet<PathBuf> {
        let mut edges = BTreeMap::new();
        graph(dir, &mut edges);
        let referenced: BTreeSet<_> = edges
            .values()
            .flat_map(|(test, prod)| test.iter().chain(prod))
            .cloned()
            .collect();
        let mut production: BTreeSet<_> = edges
            .keys()
            .filter(|p| {
                !referenced.contains(*p)
                    || **p == normalize(&dir.join("lib.rs"))
                    || **p == normalize(&dir.join("main.rs"))
            })
            .cloned()
            .collect();
        let mut test = BTreeSet::new();
        loop {
            let before = (production.len(), test.len());
            for (file, (test_refs, prod_refs)) in &edges {
                if production.contains(file) {
                    test.extend(test_refs.iter().cloned());
                    production.extend(prod_refs.iter().cloned());
                }
                if test.contains(file) {
                    test.extend(test_refs.iter().chain(prod_refs).cloned());
                }
            }
            if before == (production.len(), test.len()) {
                break;
            }
        }
        test.retain(|p| !production.contains(p));
        test
    }
    fn walk(
        dir: &Path,
        root: &Path,
        krate: &str,
        rules: &Rules,
        out: &mut Vec<SourceFinding>,
        excluded: &BTreeSet<PathBuf>,
    ) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for path in paths {
            if excluded.contains(&normalize(&path)) {
                continue;
            }
            if path.is_dir() {
                walk(&path, root, krate, rules, out, excluded);
                continue;
            }
            if path.extension().is_none_or(|x| x != "rs") {
                continue;
            }
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            match syn::parse_file(&text) {
                Ok(file) => {
                    let mut v = Scanner {
                        rules,
                        krate,
                        path: &rel,
                        text: &text,
                        out,
                    };
                    if let Some(max) = rules.source.get("src-file-size").and_then(|r| r.max_lines) {
                        let mut test_lines = BTreeSet::new();
                        struct Tests<'a>(&'a mut BTreeSet<usize>);
                        impl<'ast> Visit<'ast> for Tests<'_> {
                            fn visit_item(&mut self, i: &'ast syn::Item) {
                                let attrs: &[syn::Attribute] = match i {
                                    syn::Item::Const(x) => &x.attrs,
                                    syn::Item::Enum(x) => &x.attrs,
                                    syn::Item::ExternCrate(x) => &x.attrs,
                                    syn::Item::Fn(x) => &x.attrs,
                                    syn::Item::ForeignMod(x) => &x.attrs,
                                    syn::Item::Impl(x) => &x.attrs,
                                    syn::Item::Macro(x) => &x.attrs,
                                    syn::Item::Mod(x) => &x.attrs,
                                    syn::Item::Static(x) => &x.attrs,
                                    syn::Item::Struct(x) => &x.attrs,
                                    syn::Item::Trait(x) => &x.attrs,
                                    syn::Item::TraitAlias(x) => &x.attrs,
                                    syn::Item::Type(x) => &x.attrs,
                                    syn::Item::Union(x) => &x.attrs,
                                    syn::Item::Use(x) => &x.attrs,
                                    _ => &[],
                                };
                                if skip(attrs) {
                                    self.0.extend(i.span().start().line..=i.span().end().line);
                                } else {
                                    visit::visit_item(self, i);
                                }
                            }
                        }
                        Tests(&mut test_lines).visit_file(&file);
                        let mut depth = 0usize;
                        let mut count = 0u32;
                        let mut string = false;
                        let mut raw_hashes: Option<usize> = None;
                        for (n, line) in text.lines().enumerate() {
                            let bytes = line.as_bytes();
                            let mut i = 0;
                            let mut code = false;
                            while i < bytes.len() {
                                if depth > 0 {
                                    if bytes.get(i..i + 2) == Some(b"/*") {
                                        depth += 1;
                                        i += 2;
                                    } else if bytes.get(i..i + 2) == Some(b"*/") {
                                        depth -= 1;
                                        i += 2;
                                    } else {
                                        i += 1;
                                    }
                                } else if let Some(hashes) = raw_hashes {
                                    code = true;
                                    if bytes[i] == b'"'
                                        && bytes
                                            .get(i + 1..i + 1 + hashes)
                                            .is_some_and(|tail| tail.iter().all(|b| *b == b'#'))
                                    {
                                        raw_hashes = None;
                                        i += 1 + hashes;
                                    } else {
                                        i += 1;
                                    }
                                } else if string {
                                    code = true;
                                    if bytes[i] == b'\\' {
                                        i = (i + 2).min(bytes.len());
                                    } else if bytes[i] == b'"' {
                                        string = false;
                                        i += 1;
                                    } else {
                                        i += 1;
                                    }
                                } else if bytes.get(i..i + 2) == Some(b"//") {
                                    break;
                                } else if bytes.get(i..i + 2) == Some(b"/*") {
                                    depth = 1;
                                    i += 2;
                                } else if bytes[i] == b'r'
                                    && (i == 0
                                        || !bytes[i - 1].is_ascii_alphanumeric()
                                            && bytes[i - 1] != b'_'
                                        || matches!(bytes[i - 1], b'b' | b'c')
                                            && (i == 1
                                                || !bytes[i - 2].is_ascii_alphanumeric()
                                                    && bytes[i - 2] != b'_'))
                                {
                                    let mut j = i + 1;
                                    while bytes.get(j) == Some(&b'#') {
                                        j += 1;
                                    }
                                    if bytes.get(j) == Some(&b'"') {
                                        raw_hashes = Some(j - i - 1);
                                        code = true;
                                        i = j + 1;
                                    } else {
                                        code = true;
                                        i += 1;
                                    }
                                } else if bytes[i] == b'\'' {
                                    // A character literal closes after one scalar or one escape. A lifetime does not.
                                    let tail = &line[i + 1..];
                                    let end = if tail.starts_with('\\') {
                                        if tail.starts_with("\\u{") {
                                            tail.find('}').map(|n| n + 1)
                                        } else if tail.starts_with("\\x") {
                                            Some(4)
                                        } else {
                                            Some(2)
                                        }
                                    } else {
                                        tail.chars().next().map(char::len_utf8)
                                    };
                                    if let Some(end) = end
                                        && tail.as_bytes().get(end) == Some(&b'\'')
                                    {
                                        i += end + 2;
                                    } else {
                                        i += 1;
                                    }
                                    code = true;
                                } else {
                                    if !bytes[i].is_ascii_whitespace() {
                                        code = true;
                                    }
                                    if bytes[i] == b'"' {
                                        string = true;
                                    }
                                    i += 1;
                                }
                            }
                            if code && !line.trim().is_empty() && !test_lines.contains(&(n + 1)) {
                                count += 1;
                            }
                        }
                        if count > max {
                            v.out.push(SourceFinding {
                                span: None,
                                violation: Violation {
                                    rule: "src-file-size".into(),
                                    path: rel.clone(),
                                    line: 1,
                                    message: format!("{count} code lines exceeds {max}"),
                                    detail: count.to_string(),
                                },
                            });
                        }
                    }
                    v.visit_file(&file);
                }
                Err(e) => out.push(SourceFinding {
                    span: None,
                    violation: Violation {
                        rule: "src-parse".into(),
                        path: rel,
                        line: e.span().start().line as u32,
                        message: format!("fix parse error: {e}"),
                        detail: String::new(),
                    },
                }),
            }
        }
    }
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir(root.join("crates")) {
        let mut dirs: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        dirs.sort();
        for dir in dirs {
            if let Some(name) = dir.file_name().and_then(|n| n.to_str()) {
                let excluded = exclusions(&dir.join("src"));
                walk(&dir.join("src"), root, name, rules, &mut out, &excluded);
            }
        }
    }
    out
}
struct Scanner<'a> {
    rules: &'a Rules,
    krate: &'a str,
    path: &'a str,
    text: &'a str,
    out: &'a mut Vec<SourceFinding>,
}
impl Scanner<'_> {
    fn enabled(&self, id: &str) -> bool {
        self.rules.source.get(id).is_some_and(|r| {
            !r.allowed_crates.iter().any(|x| x == self.krate)
                && !r
                    .allowed_files
                    .iter()
                    .any(|x| self.path == x || self.path.rsplit('/').next() == Some(x.as_str()))
        })
    }
    fn check_spawn(&mut self, names: &[&str], span: proc_macro2::Span) {
        if names.ends_with(&["tokio", "spawn"])
            || names.ends_with(&["task", "spawn"])
            || names.ends_with(&["thread", "spawn"])
            || names.last() == Some(&"spawn_blocking")
        {
            let line = span.start().line;
            let reason = line >= 2
                && self
                    .text
                    .lines()
                    .nth(line - 2)
                    .is_some_and(|l| l.trim_start().starts_with("// reason:"));
            let permit = self
                .rules
                .source
                .get("src-detached-spawn")
                .is_some_and(|r| r.permit.iter().any(|p| p.path == self.path));
            if !(reason && permit) {
                self.add("src-detached-spawn", span, "supervise spawned task");
            }
        }
    }
    fn add(&mut self, id: &str, span: proc_macro2::Span, message: &str) {
        if self.enabled(id) {
            self.out.push(SourceFinding {
                span: span_bytes(self.text, span),
                violation: Violation {
                    rule: id.into(),
                    path: self.path.into(),
                    line: span.start().line as u32,
                    message: message.into(),
                    detail: String::new(),
                },
            });
        }
    }
}
fn segments(p: &syn::Path) -> Vec<String> {
    p.segments.iter().map(|s| s.ident.to_string()).collect()
}
fn skip(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|a| {
        a.path().is_ident("cfg")
            && a.parse_args::<syn::Path>()
                .is_ok_and(|p| p.is_ident("test"))
    })
}
fn item_info(i: &syn::Item) -> Option<(&[syn::Attribute], &syn::Visibility)> {
    match i {
        syn::Item::Fn(x) => Some((&x.attrs, &x.vis)),
        syn::Item::Struct(x) => Some((&x.attrs, &x.vis)),
        syn::Item::Enum(x) => Some((&x.attrs, &x.vis)),
        syn::Item::Trait(x) => Some((&x.attrs, &x.vis)),
        syn::Item::Mod(x) => Some((&x.attrs, &x.vis)),
        syn::Item::Const(x) => Some((&x.attrs, &x.vis)),
        syn::Item::Static(x) => Some((&x.attrs, &x.vis)),
        syn::Item::Use(x) => Some((&x.attrs, &x.vis)),
        _ => None,
    }
}
fn weak(t: &syn::Type) -> bool {
    match t {
        syn::Type::Path(p) => {
            let Some(s) = p.path.segments.last() else {
                return false;
            };
            if s.ident == "String" {
                return true;
            }
            if s.ident == "Box"
                && let syn::PathArguments::AngleBracketed(a) = &s.arguments
            {
                return a.args.iter().any(|a| if let syn::GenericArgument::Type(syn::Type::TraitObject(o)) = a { o.bounds.iter().any(|b| matches!(b, syn::TypeParamBound::Trait(t) if t.path.segments.last().is_some_and(|s| s.ident == "Error"))) } else { false });
            }
            false
        }
        syn::Type::Reference(r) => matches!(&*r.elem, syn::Type::Path(p) if p.path.is_ident("str")),
        syn::Type::Tuple(t) => t.elems.is_empty(),
        _ => false,
    }
}
impl<'ast> Visit<'ast> for Scanner<'_> {
    fn visit_item(&mut self, i: &'ast syn::Item) {
        if self.krate != "olympus-testkit"
            && let Some((attrs, syn::Visibility::Public(_))) = item_info(i)
        {
            for a in attrs {
                if a.path().is_ident("cfg") {
                    fn testing(meta: &syn::Meta) -> bool {
                        matches!(meta, syn::Meta::NameValue(n) if n.path.is_ident("feature") && matches!(&n.value, syn::Expr::Lit(l) if matches!(&l.lit, syn::Lit::Str(s) if s.value() == "testing")))
                    }
                    let flagged = a.parse_args::<syn::Meta>().is_ok_and(|meta| {
                        if testing(&meta) { return true; }
                        if let syn::Meta::List(list) = meta && list.path.is_ident("any") {
                            use syn::parse::Parser;
                            let parser = syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated;
                            return parser.parse2(list.tokens).is_ok_and(|items| items.len() == 2 && items.iter().any(testing) && items.iter().any(|m| matches!(m, syn::Meta::Path(p) if p.is_ident("test"))));
                        }
                        false
                    });
                    if flagged {
                        self.add(
                            "src-test-api-in-prod",
                            a.span(),
                            "move testing API to testkit",
                        );
                    }
                }
            }
        }
        visit::visit_item(self, i);
    }
    fn visit_expr_await(&mut self, i: &'ast syn::ExprAwait) {
        if self.krate == "olympus-domain" {
            self.add("src-domain-purity", i.span(), "domain must be synchronous");
        }
        visit::visit_expr_await(self, i);
    }
    fn visit_signature(&mut self, i: &'ast syn::Signature) {
        if self.krate == "olympus-domain" && i.asyncness.is_some() {
            self.add("src-domain-purity", i.span(), "domain must be synchronous");
        }
        visit::visit_signature(self, i);
    }
    fn visit_macro(&mut self, m: &'ast syn::Macro) {
        if m.path.segments.last().is_some_and(|s| s.ident == "json")
            && m.tokens.to_string().contains("\"error\"")
        {
            self.add(
                "src-handmade-error-body",
                m.span(),
                "use centralized error body",
            );
        }
        visit::visit_macro(self, m);
    }
    fn visit_item_mod(&mut self, i: &'ast syn::ItemMod) {
        if !skip(&i.attrs) {
            visit::visit_item_mod(self, i);
        }
    }
    fn visit_item_fn(&mut self, i: &'ast syn::ItemFn) {
        if !skip(&i.attrs) {
            visit::visit_item_fn(self, i);
        }
    }
    fn visit_impl_item_fn(&mut self, i: &'ast syn::ImplItemFn) {
        if !skip(&i.attrs) {
            visit::visit_impl_item_fn(self, i);
        }
    }
    fn visit_item_use(&mut self, i: &'ast syn::ItemUse) {
        fn scan(
            v: &mut Scanner<'_>,
            t: &syn::UseTree,
            prefix: &mut Vec<String>,
            span: proc_macro2::Span,
        ) {
            match t {
                syn::UseTree::Path(p) => {
                    prefix.push(p.ident.to_string());
                    scan(v, &p.tree, prefix, span);
                    prefix.pop();
                }
                syn::UseTree::Group(g) => {
                    for t in &g.items {
                        scan(
                            v,
                            t,
                            prefix,
                            if prefix.first().is_some_and(|p| p == "sqlx" || p == "axum") {
                                span
                            } else {
                                t.span()
                            },
                        );
                    }
                }
                syn::UseTree::Name(n) => {
                    prefix.push(n.ident.to_string());
                    check(v, prefix, span);
                    prefix.pop();
                }
                syn::UseTree::Rename(n) => {
                    prefix.push(n.ident.to_string());
                    check(v, prefix, span);
                    prefix.pop();
                }
                syn::UseTree::Glob(_) => check(v, prefix, span),
            }
        }
        fn check(v: &mut Scanner<'_>, p: &[String], span: proc_macro2::Span) {
            let s: Vec<_> = p.iter().map(String::as_str).collect();
            v.check_spawn(&s, span);
            if matches!(s.first(), Some(&"olympus_postgres" | &"olympus_blobstore")) {
                v.add(
                    "src-adapter-use",
                    span,
                    "move adapter use to composition root",
                );
            }
            if v.krate == "olympus-domain"
                && (matches!(s.first(), Some(&"tokio" | &"futures"))
                    || (s.first() == Some(&"std")
                        && matches!(
                            s.get(1),
                            Some(&"fs" | &"net" | &"process" | &"thread" | &"env")
                        )))
            {
                v.add("src-domain-purity", span, "remove impure domain dependency");
            }
            if s.first() == Some(&"sqlx") {
                v.add("src-no-sqlx", span, "move sqlx use to an allowed crate");
            }
            if s.first() == Some(&"axum") {
                v.add(
                    "src-no-axum-outside-api",
                    span,
                    "move axum use to the API crate",
                );
            }
            if s.ends_with(&["Utc", "now"])
                || s.ends_with(&["SystemTime", "now"])
                || s.ends_with(&["Instant", "now"])
            {
                v.add("src-wall-clock", span, "use the platform clock");
            }
            if s.ends_with(&["env", "var"])
                || s.ends_with(&["env", "var_os"])
                || s.ends_with(&["env", "vars"])
            {
                v.add(
                    "src-env-read",
                    span,
                    "move environment reads to platform or wiring",
                );
            }
        }
        scan(self, &i.tree, &mut Vec::new(), i.tree.span());
        for a in &i.attrs {
            self.visit_attribute(a);
        }
    }
    fn visit_path(&mut self, p: &'ast syn::Path) {
        let s = segments(p);
        let names: Vec<_> = s.iter().map(String::as_str).collect();
        self.check_spawn(&names, p.span());
        if matches!(
            names.first(),
            Some(&"olympus_postgres" | &"olympus_blobstore")
        ) {
            self.add(
                "src-adapter-use",
                p.span(),
                "move adapter use to composition root",
            );
        }
        if self.krate == "olympus-domain"
            && (matches!(names.first(), Some(&"tokio" | &"futures"))
                || (names.first() == Some(&"std")
                    && matches!(
                        names.get(1),
                        Some(&"fs" | &"net" | &"process" | &"thread" | &"env")
                    )))
        {
            self.add(
                "src-domain-purity",
                p.span(),
                "remove impure domain dependency",
            );
        }
        if names.first() == Some(&"sqlx") {
            self.add("src-no-sqlx", p.span(), "move sqlx use to an allowed crate");
        }
        if names.first() == Some(&"axum") {
            self.add(
                "src-no-axum-outside-api",
                p.span(),
                "move axum use to the API crate",
            );
        }
        if names.ends_with(&["Utc", "now"])
            || names.ends_with(&["SystemTime", "now"])
            || names.ends_with(&["Instant", "now"])
        {
            self.add("src-wall-clock", p.span(), "use the platform clock");
        }
        if names.ends_with(&["env", "var"])
            || names.ends_with(&["env", "var_os"])
            || names.ends_with(&["env", "vars"])
        {
            self.add(
                "src-env-read",
                p.span(),
                "move environment reads to platform or wiring",
            );
        }
        visit::visit_path(self, p);
    }
    fn visit_expr_call(&mut self, c: &'ast syn::ExprCall) {
        if let syn::Expr::Path(p) = &*c.func {
            let s = segments(&p.path);
            if s.len() >= 2
                && s[s.len() - 2] == "sqlx"
                && s.last().is_some_and(|x| x.starts_with("query"))
                && matches!(
                    c.args.first(),
                    Some(syn::Expr::Lit(syn::ExprLit {
                        lit: syn::Lit::Str(_),
                        ..
                    }))
                )
            {
                self.add("src-inline-sql", c.span(), "move SQL into a file");
            }
        }
        visit::visit_expr_call(self, c);
    }
    fn visit_type_path(&mut self, p: &'ast syn::TypePath) {
        if let Some(s) = p.path.segments.last()
            && s.ident == "Result"
            && let syn::PathArguments::AngleBracketed(a) = &s.arguments
            && let Some(syn::GenericArgument::Type(t)) = a.args.iter().nth(1)
            && weak(t)
        {
            self.add("src-weak-error", p.span(), "use a typed error");
        }
        visit::visit_type_path(self, p);
    }
    fn visit_impl_item_type(&mut self, t: &'ast syn::ImplItemType) {
        if t.ident == "Error"
            && (matches!(&t.ty, syn::Type::Tuple(x) if x.elems.is_empty())
                || matches!(&t.ty, syn::Type::Path(x) if x.path.segments.last().is_some_and(|s| s.ident == "String")))
        {
            self.add("src-weak-error", t.span(), "use a typed error");
        }
        visit::visit_impl_item_type(self, t);
    }
    fn visit_attribute(&mut self, a: &'ast syn::Attribute) {
        if a.path().is_ident("sqlx") {
            self.add(
                "src-no-sqlx",
                a.span(),
                "move sqlx attribute to an allowed crate",
            );
        }
        if a.path().is_ident("derive") {
            let _ = a.parse_nested_meta(|m| {
                if m.path.segments.first().is_some_and(|s| s.ident == "sqlx") {
                    self.add(
                        "src-no-sqlx",
                        a.span(),
                        "move sqlx derive to an allowed crate",
                    );
                }
                Ok(())
            });
        }
        if a.path().is_ident("allow") {
            let _ = a.parse_nested_meta(|m| {
                let name = segments(&m.path).join("::");
                let flagged = name == "dead_code"
                    || name.starts_with("unused_")
                    || name.starts_with("clippy::disallowed_")
                    || [
                        "clippy::unwrap_used",
                        "clippy::expect_used",
                        "clippy::todo",
                        "clippy::unimplemented",
                        "clippy::dbg_macro",
                        "clippy::print_stdout",
                        "clippy::print_stderr",
                    ]
                    .contains(&name.as_str());
                let line = a.span().start().line;
                let reason = line >= 2
                    && self
                        .text
                        .lines()
                        .nth(line - 2)
                        .is_some_and(|l| l.trim_start().starts_with("// reason:"));
                let permit = self.rules.source.get("src-lint-escape").is_some_and(|r| {
                    r.permit
                        .iter()
                        .any(|p| p.path == self.path && p.lint.as_deref() == Some(&name))
                });
                if flagged && !(reason && permit) {
                    self.add(
                        "src-lint-escape",
                        a.span(),
                        "add a permit and reason or remove the allow",
                    );
                }
                Ok(())
            });
        }
        if !a.path().is_ident("sqlx") && !a.path().is_ident("derive") {
            visit::visit_attribute(self, a);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ByteSpan {
    pub start: usize,
    pub end: usize,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFinding {
    pub violation: Violation,
    pub span: Option<ByteSpan>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemSpanError {
    InvalidBounds,
    InvalidUtf8Boundary,
    UnsupportedItem,
    AmbiguousItem,
    OverlappingItems,
}
fn span_bytes(text: &str, span: proc_macro2::Span) -> Option<ByteSpan> {
    fn offset(text: &str, pos: proc_macro2::LineColumn) -> Option<usize> {
        let mut start = 0;
        for _ in 1..pos.line {
            start += text.get(start..)?.find('\n')? + 1;
        }
        let line = text.get(start..)?.split('\n').next()?;
        let column = line.char_indices().nth(pos.column).map_or_else(
            || {
                if pos.column == line.chars().count() {
                    Some(line.len())
                } else {
                    None
                }
            },
            |(i, _)| Some(i),
        )?;
        Some(start + column)
    }
    let (start, end) = (offset(text, span.start())?, offset(text, span.end())?);
    (start < end).then_some(ByteSpan { start, end })
}
fn select_boundary_candidate(mut candidates: Vec<ByteSpan>) -> Result<ByteSpan, ItemSpanError> {
    for (i, a) in candidates.iter().enumerate() {
        for b in &candidates[i + 1..] {
            if a == b {
                return Err(ItemSpanError::AmbiguousItem);
            }
            if a.start < b.end
                && b.start < a.end
                && !(a.start <= b.start && a.end >= b.end || b.start <= a.start && b.end >= a.end)
            {
                return Err(ItemSpanError::OverlappingItems);
            }
        }
    }
    candidates.sort_by_key(|s| s.end - s.start);
    candidates
        .into_iter()
        .next()
        .ok_or(ItemSpanError::UnsupportedItem)
}
pub fn extract_movable_item(source: &str, finding: ByteSpan) -> Result<ByteSpan, ItemSpanError> {
    if finding.start >= finding.end || finding.end > source.len() {
        return Err(ItemSpanError::InvalidBounds);
    }
    if !source.is_char_boundary(finding.start) || !source.is_char_boundary(finding.end) {
        return Err(ItemSpanError::InvalidUtf8Boundary);
    }
    let file = syn::parse_file(source).map_err(|_| ItemSpanError::UnsupportedItem)?;
    let mut candidates = Vec::new();
    let mut add = |span: proc_macro2::Span, attrs: &[syn::Attribute]| {
        if let Some(mut b) = span_bytes(source, span) {
            if let Some(first) = attrs.first().and_then(|a| span_bytes(source, a.span())) {
                b.start = first.start.min(b.start);
            }
            if b.start <= finding.start && b.end >= finding.end {
                candidates.push(b);
            }
        }
    };
    for item in &file.items {
        match item {
            syn::Item::Fn(x) => add(x.span(), &x.attrs),
            syn::Item::Struct(x) => add(x.span(), &x.attrs),
            syn::Item::Enum(x) => {
                add(x.span(), &x.attrs);
                for variant in &x.variants {
                    add(variant.span(), &variant.attrs);
                }
            }
            syn::Item::Impl(x) => add(x.span(), &x.attrs),
            _ => {}
        }
    }
    select_boundary_candidate(candidates)
}
#[cfg(test)]
mod tests;
