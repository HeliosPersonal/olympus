use super::*;

#[test]
fn boundary_candidates_reject_ties_and_overlap() {
    assert_eq!(
        select_boundary_candidate(vec![
            ByteSpan { start: 1, end: 4 },
            ByteSpan { start: 1, end: 4 }
        ]),
        Err(ItemSpanError::AmbiguousItem)
    );
    assert_eq!(
        select_boundary_candidate(vec![
            ByteSpan { start: 1, end: 5 },
            ByteSpan { start: 3, end: 7 }
        ]),
        Err(ItemSpanError::OverlappingItems)
    );
}
