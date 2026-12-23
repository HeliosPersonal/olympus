//! Whether a stored verdict still counts.

use uuid::Uuid;

use super::verdict::VerdictRow;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvalidationReason {
    CriteriaSuperseded {
        current_revision: i32,
    },
    DeveloperShaChanged {
        current: String,
    },
    QaShaChanged {
        current: String,
    },
    TreeChanged {
        recomputed: Option<String>,
    },
    /// `found` is the commit that the ref points to.
    RefMoved {
        found: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerdictStatus {
    Current,
    /// Every reason, in the order of the enum.
    Invalidated(Vec<InvalidationReason>),
}

/// What the mirror holds now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitFacts {
    /// `None` when the two heads conflict.
    pub recomputed_tree: Option<String>,
    /// The commit and tree of the verify ref.
    pub pinned: Option<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusFacts {
    pub brief_id: Uuid,
    pub brief_revision: i32,
    pub developer_head: String,
    pub qa_head: String,
    /// `None` when only the database is read.
    pub git: Option<GitFacts>,
}

pub fn verdict_status(verdict: &VerdictRow, facts: &StatusFacts) -> VerdictStatus {
    use InvalidationReason::{
        CriteriaSuperseded, DeveloperShaChanged, QaShaChanged, RefMoved, TreeChanged,
    };
    let mut reasons = Vec::new();
    if facts.brief_id != verdict.analyst_brief_id {
        reasons.push(CriteriaSuperseded {
            current_revision: facts.brief_revision,
        });
    }
    if facts.developer_head != verdict.developer_sha {
        reasons.push(DeveloperShaChanged {
            current: facts.developer_head.clone(),
        });
    }
    if facts.qa_head != verdict.qa_sha {
        reasons.push(QaShaChanged {
            current: facts.qa_head.clone(),
        });
    }
    if let Some(git) = &facts.git {
        if git.recomputed_tree.as_ref() != Some(&verdict.composed_tree_sha) {
            reasons.push(TreeChanged {
                recomputed: git.recomputed_tree.clone(),
            });
        }
        let kept = git.pinned.as_ref().is_some_and(|(commit, tree)| {
            *commit == verdict.composed_commit_sha && *tree == verdict.composed_tree_sha
        });
        if !kept {
            reasons.push(RefMoved {
                found: git.pinned.as_ref().map(|(commit, _)| commit.clone()),
            });
        }
    }
    if reasons.is_empty() {
        VerdictStatus::Current
    } else {
        VerdictStatus::Invalidated(reasons)
    }
}
