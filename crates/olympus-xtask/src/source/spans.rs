use crate::Violation;
use syn::{
    spanned::Spanned,
    visit::{self, Visit},
};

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
pub(super) fn span_bytes(text: &str, span: proc_macro2::Span) -> Option<ByteSpan> {
    fn offset(text: &str, pos: proc_macro2::LineColumn) -> Option<usize> {
        if pos.line == 0 {
            return None;
        }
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
pub(super) fn select_boundary_candidate(
    mut candidates: Vec<ByteSpan>,
) -> Result<ByteSpan, ItemSpanError> {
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
    struct Nested<'a> {
        source: &'a str,
        finding: ByteSpan,
        depth: usize,
        found: bool,
    }
    impl<'ast> Visit<'ast> for Nested<'_> {
        fn visit_item(&mut self, item: &'ast syn::Item) {
            if self.depth > 0
                && span_bytes(self.source, item.span())
                    .is_none_or(|s| s.start <= self.finding.start && s.end >= self.finding.end)
            {
                self.found = true;
            }
            self.depth += 1;
            visit::visit_item(self, item);
            self.depth -= 1;
        }
    }
    let mut nested = Nested {
        source,
        finding,
        depth: 0,
        found: false,
    };
    nested.visit_file(&file);
    if nested.found {
        return Err(ItemSpanError::UnsupportedItem);
    }
    let mut candidates = Vec::new();
    let mut add = |span: proc_macro2::Span,
                   attrs: &[syn::Attribute]|
     -> Result<(), ItemSpanError> {
        let mut b = span_bytes(source, span).ok_or(ItemSpanError::UnsupportedItem)?;
        if let Some(first) = attrs.first() {
            let first = span_bytes(source, first.span()).ok_or(ItemSpanError::UnsupportedItem)?;
            b.start = first.start.min(b.start);
        }
        if b.start <= finding.start && b.end >= finding.end {
            candidates.push(b);
        }
        Ok(())
    };
    for item in &file.items {
        match item {
            syn::Item::Fn(x) => add(x.span(), &x.attrs)?,
            syn::Item::Struct(x) => add(x.span(), &x.attrs)?,
            syn::Item::Enum(x) => {
                add(x.span(), &x.attrs)?;
                for variant in &x.variants {
                    add(variant.span(), &variant.attrs)?;
                }
            }
            syn::Item::Impl(x) => add(x.span(), &x.attrs)?,
            _ => {}
        }
    }
    select_boundary_candidate(candidates)
}
pub(super) fn weak(t: &syn::Type) -> bool {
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
