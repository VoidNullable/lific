//! LIF-475: a project export over MCP returns the markdown itself.
//!
//! The bundle's file paths only mean something to the CLI that writes them to
//! disk; an agent cannot open them. So a project export hands back the
//! documents, one issue or page each (every one opens with frontmatter naming
//! its identifier), a page of documents at a time with the totals and the
//! offset to continue from.

use std::fmt::Write as _;

use crate::db::queries;
use crate::export::ProjectDocuments;

pub(super) const DEFAULT_DOCUMENTS: i64 = 20;
pub(super) const MAX_DOCUMENTS: i64 = 100;

/// A page also stops early once this much markdown is in it, so a limit of
/// 100 long documents cannot flood the agent's context. The first document
/// is always included, however long, or a large one could never be read.
const PAGE_BUDGET_BYTES: usize = 256 * 1024;

/// The offset and limit a call pages by.
pub(super) fn window(offset: Option<i64>, limit: Option<i64>) -> (usize, usize) {
    let (limit, offset) = queries::page_with(limit, offset, DEFAULT_DOCUMENTS, MAX_DOCUMENTS);
    (
        usize::try_from(offset).unwrap_or(usize::MAX),
        usize::try_from(limit).unwrap_or(1),
    )
}

/// `project` holds the documents from `offset` on; see [`window`].
pub(super) fn render_project_page(project: &ProjectDocuments, offset: usize) -> String {
    let (issues, pages) = (project.issues, project.pages);
    let total = issues + pages;
    let start = offset.min(total);

    let mut documents = String::new();
    let mut shown = 0;
    let mut budget_limited = false;
    for document in &project.documents {
        if shown > 0 && documents.len() + 1 + document.len() > PAGE_BUDGET_BYTES {
            budget_limited = true;
            break;
        }
        if shown > 0 {
            documents.push('\n');
        }
        documents.push_str(document);
        shown += 1;
    }

    let root = &project.root;
    let mut out = format!(
        "Project {root} export: {issues} issue(s) and {pages} page(s), {total} document(s)."
    );
    if shown == 0 {
        if total > 0 {
            let _ = write!(out, " Nothing at offset={offset}.");
        }
        return out;
    }
    let _ = write!(
        out,
        " Documents {}-{} follow.\n\n{documents}",
        start + 1,
        start + shown
    );
    let remaining = total - start - shown;
    if remaining > 0 {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        let reason = if budget_limited {
            " (this page stopped at the response size budget)"
        } else {
            ""
        };
        let _ = write!(
            out,
            "\n... {remaining} more document(s){reason}; call export with identifier=\"{root}\" and offset={}",
            start + shown
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(sizes: &[usize]) -> ProjectDocuments {
        ProjectDocuments {
            root: "BIG".into(),
            issues: sizes.len(),
            pages: 0,
            documents: sizes
                .iter()
                .enumerate()
                .map(|(i, size)| format!("doc{i}:{}\n", "x".repeat(*size)))
                .collect(),
        }
    }

    #[test]
    fn a_page_stops_at_the_size_budget_but_always_shows_one_document() {
        let rendered = render_project_page(&project(&[200_000, 200_000, 10]), 0);
        assert!(rendered.contains("doc0:"), "{}", &rendered[..200]);
        assert!(!rendered.contains("doc1:"));
        assert!(
            rendered.ends_with(
                "2 more document(s) (this page stopped at the response size budget); \
                 call export with identifier=\"BIG\" and offset=1"
            ),
            "{}",
            &rendered[rendered.len() - 200..]
        );

        let oversized = render_project_page(&project(&[400_000]), 0);
        assert!(oversized.contains("doc0:"));
        assert!(!oversized.contains("more document(s)"));
    }

    #[test]
    fn an_offset_past_the_end_says_so() {
        let past_the_end = ProjectDocuments {
            documents: Vec::new(),
            ..project(&[1, 1])
        };
        let rendered = render_project_page(&past_the_end, 5);
        assert_eq!(
            rendered,
            "Project BIG export: 2 issue(s) and 0 page(s), 2 document(s). Nothing at offset=5."
        );
    }
}
