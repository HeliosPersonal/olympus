#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SemanticsVersion(pub i32);
pub const CURRENT: SemanticsVersion = SemanticsVersion(1);
pub const SUPPORTED: &[SemanticsVersion] = &[SemanticsVersion(1)];
