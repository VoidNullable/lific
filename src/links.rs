use std::fmt::{self, Display, Formatter};

use reqwest::Url;

pub(crate) fn parse_http_authority(host_header: &str) -> Option<axum::http::uri::Authority> {
    let authority = host_header.parse::<axum::http::uri::Authority>().ok()?;
    if authority.as_str() != host_header {
        return None;
    }
    if authority.as_str().contains('@') {
        return None;
    }
    Some(authority)
}

pub(crate) fn authority_is_allowlisted(
    authority: &axum::http::uri::Authority,
    allowed_hosts: &[String],
) -> bool {
    let host = authority
        .host()
        .trim_start_matches('[')
        .trim_end_matches(']');
    allowed_hosts
        .iter()
        .any(|allowed| allowed.eq_ignore_ascii_case(host))
}

#[derive(Debug, Clone)]
pub(crate) struct IssueLinkContext {
    base_url: Url,
    /// Print issue identifiers bare; see [`Self::for_issue_rows`].
    bare_issues: bool,
}

#[derive(Clone, Copy)]
enum ResourcePath<'a> {
    Issue {
        project: &'a str,
        identifier: &'a str,
    },
    Project(&'a str),
    Page {
        project: &'a str,
        id: i64,
    },
    Attachment(i64),
    Plan {
        project: &'a str,
        id: i64,
    },
    Module {
        project: &'a str,
        id: i64,
    },
    Feature {
        project: &'a str,
        identifier: &'a str,
    },
    Milestone {
        project: &'a str,
        identifier: &'a str,
        check: Option<i64>,
    },
}

#[derive(Clone, Copy)]
pub(crate) struct ResourceUrl<'a> {
    base_url: &'a str,
    path: ResourcePath<'a>,
    comment_id: Option<i64>,
}

impl Display for ResourceUrl<'_> {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.base_url)?;
        if !self.base_url.ends_with('/') {
            formatter.write_str("/")?;
        }
        match self.path {
            ResourcePath::Issue {
                project,
                identifier,
            } => write!(formatter, "{project}/issues/{identifier}")?,
            ResourcePath::Project(project) => write!(formatter, "{project}/overview")?,
            ResourcePath::Page { project, id } => write!(formatter, "{project}/pages/{id}")?,
            ResourcePath::Attachment(id) => write!(formatter, "api/attachments/{id}")?,
            ResourcePath::Plan { project, id } => write!(formatter, "{project}/plans/{id}")?,
            ResourcePath::Module { project, id } => write!(formatter, "{project}/modules/{id}")?,
            ResourcePath::Feature {
                project,
                identifier,
            } => write!(formatter, "{project}/features/{identifier}")?,
            ResourcePath::Milestone {
                project,
                identifier,
                check,
            } => {
                write!(formatter, "{project}/milestones/{identifier}")?;
                if let Some(number) = check {
                    write!(formatter, "?check={number}")?;
                }
            }
        }
        if let Some(comment_id) = self.comment_id {
            write!(formatter, "#comment-{comment_id}")?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum LinkLabel<'a> {
    Text(&'a str),
    Escaped(&'a str),
    Comment(i64),
}

impl LinkLabel<'_> {
    fn fmt(self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text(label) => formatter.write_str(label),
            Self::Escaped(label) => {
                for character in label.chars() {
                    if matches!(character, '\\' | '[' | ']') {
                        formatter.write_str("\\")?;
                    }
                    write!(formatter, "{character}")?;
                }
                Ok(())
            }
            Self::Comment(comment_id) => write!(formatter, "comment #{comment_id}"),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct MarkdownReference<'a> {
    label: LinkLabel<'a>,
    url: Option<ResourceUrl<'a>>,
}

impl<'a> MarkdownReference<'a> {
    pub(crate) fn plain(label: &'a str) -> Self {
        Self {
            label: LinkLabel::Text(label),
            url: None,
        }
    }

    pub(crate) fn linked(label: &'a str, url: ResourceUrl<'a>) -> Self {
        Self {
            label: LinkLabel::Text(label),
            url: Some(url),
        }
    }
}

impl Display for MarkdownReference<'_> {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        if let Some(url) = self.url {
            formatter.write_str("[")?;
            self.label.fmt(formatter)?;
            write!(formatter, "]({url})")
        } else {
            match self.label {
                LinkLabel::Escaped(label) => formatter.write_str(label),
                label => label.fmt(formatter),
            }
        }
    }
}

/// Fill the project `named` into `patterns` whose rows can't name it.
pub(crate) fn name_project(patterns: &mut std::collections::BTreeMap<String, String>, named: &str) {
    for pattern in patterns.values_mut() {
        *pattern = pattern.replace("{project}", named);
    }
}

impl IssueLinkContext {
    #[must_use]
    pub(crate) fn parse(base_url: &str) -> Option<Self> {
        let base_url = Url::parse(base_url).ok()?;
        valid_base_url(&base_url).then_some(Self {
            base_url,
            bare_issues: false,
        })
    }

    /// The same links for a reply that lists many issues. A link on every row
    /// costs an agent more tokens than the row itself, and an issue's URL
    /// follows from its identifier. So identifiers print bare and the reply
    /// gives the pattern once, with [`Self::issue_links_note`]. Pages, plans
    /// and comments keep their links: those need a number the row lacks.
    #[must_use]
    pub(crate) fn for_issue_rows(&self) -> Self {
        Self {
            bare_issues: true,
            ..self.clone()
        }
    }

    /// One line giving the URL of the first of `identifiers` as the pattern
    /// for the rest, or nothing when no issue is listed.
    #[must_use]
    pub(crate) fn issue_links_note<'a>(
        &self,
        identifiers: impl IntoIterator<Item = &'a str>,
    ) -> String {
        identifiers
            .into_iter()
            .find_map(|identifier| self.issue_url(identifier))
            .map_or_else(String::new, |url| format!("Issue links look like {url}\n"))
    }

    /// The URL patterns a structured result gives once for its rows, by kind
    /// of row (LIF-682). The row fills in `{identifier}` and `{id}`, and
    /// `{project}` is its identifier up to the first `-`. A kind whose rows
    /// can't do that has no pattern; its rows carry their URLs.
    #[must_use]
    pub(crate) fn row_patterns<'a>(
        &self,
        kinds: impl IntoIterator<Item = &'a str>,
    ) -> std::collections::BTreeMap<String, String> {
        kinds
            .into_iter()
            .filter_map(|kind| {
                let route = match kind {
                    "issue" => "{project}/issues/{identifier}",
                    "page" => "{project}/pages/{id}",
                    "plan" => "{project}/plans/{id}",
                    "project" => "{identifier}/overview",
                    "module" => "{project}/modules/{id}",
                    _ => return None,
                };
                Some((kind.to_owned(), self.absolute(route)))
            })
            .collect()
    }

    #[must_use]
    pub(crate) fn for_http_request(
        public_url: Option<&str>,
        host_header: Option<&str>,
        allowed_hosts: &[String],
    ) -> Option<Self> {
        match public_url {
            Some(public_url) => Self::parse(public_url),
            None => {
                let authority = parse_http_authority(host_header?)?;
                if !authority_is_allowlisted(&authority, allowed_hosts) {
                    return None;
                }
                Self::parse(&format!("http://{authority}"))
            }
        }
    }

    #[must_use]
    pub(crate) fn issue_markdown<'a>(&'a self, identifier: &'a str) -> MarkdownReference<'a> {
        MarkdownReference {
            label: LinkLabel::Text(identifier),
            url: self.issue_url(identifier).filter(|_| !self.bare_issues),
        }
    }

    #[must_use]
    pub(crate) fn issue_url<'a>(&'a self, identifier: &'a str) -> Option<ResourceUrl<'a>> {
        let (project, sequence) = identifier.rsplit_once('-')?;
        if !valid_issue_identifier(project, sequence) {
            return None;
        }
        Some(self.url(ResourcePath::Issue {
            project,
            identifier,
        }))
    }

    #[must_use]
    pub(crate) fn project_markdown<'a>(&'a self, identifier: &'a str) -> MarkdownReference<'a> {
        MarkdownReference {
            label: LinkLabel::Text(identifier),
            url: self.project_url(identifier),
        }
    }

    #[must_use]
    pub(crate) fn project_url<'a>(&'a self, identifier: &'a str) -> Option<ResourceUrl<'a>> {
        valid_project_identifier(identifier).then(|| self.url(ResourcePath::Project(identifier)))
    }

    #[must_use]
    pub(crate) fn page_markdown<'a>(
        &'a self,
        identifier: &'a str,
        page_id: i64,
    ) -> MarkdownReference<'a> {
        MarkdownReference {
            label: LinkLabel::Text(identifier),
            url: self.page_url(identifier, page_id),
        }
    }

    #[must_use]
    pub(crate) fn page_url<'a>(
        &'a self,
        identifier: &'a str,
        page_id: i64,
    ) -> Option<ResourceUrl<'a>> {
        let project = valid_page_identifier(identifier)?;
        (page_id > 0).then(|| {
            self.url(ResourcePath::Page {
                project,
                id: page_id,
            })
        })
    }

    /// The absolute URL of an upload ticket's path on this server.
    #[must_use]
    pub(crate) fn absolute(&self, path: &str) -> String {
        let base = self.base_url.as_str().trim_end_matches('/');
        format!("{base}/{}", path.trim_start_matches('/'))
    }

    #[must_use]
    pub(crate) fn attachment_url<'a>(&'a self, id: i64) -> Option<ResourceUrl<'a>> {
        (id > 0).then(|| self.url(ResourcePath::Attachment(id)))
    }

    #[must_use]
    pub(crate) fn plan_markdown<'a>(
        &'a self,
        identifier: &'a str,
        plan_id: i64,
    ) -> MarkdownReference<'a> {
        MarkdownReference {
            label: LinkLabel::Text(identifier),
            url: self.plan_url(identifier, plan_id),
        }
    }

    #[must_use]
    pub(crate) fn plan_url<'a>(
        &'a self,
        identifier: &'a str,
        plan_id: i64,
    ) -> Option<ResourceUrl<'a>> {
        let (project, suffix) = identifier.split_once("-PLAN-")?;
        (valid_project_identifier(project)
            && suffix.chars().all(|c| c.is_ascii_digit())
            && !suffix.is_empty()
            && plan_id > 0)
            .then(|| {
                self.url(ResourcePath::Plan {
                    project,
                    id: plan_id,
                })
            })
    }

    #[must_use]
    pub(crate) fn feature_markdown<'a>(&'a self, identifier: &'a str) -> MarkdownReference<'a> {
        MarkdownReference {
            label: LinkLabel::Text(identifier),
            url: self.feature_url(identifier),
        }
    }

    /// `/{PROJECT}/features/{PROJECT}-FEAT-{n}`, the web route of a Feature.
    #[must_use]
    pub(crate) fn feature_url<'a>(&'a self, identifier: &'a str) -> Option<ResourceUrl<'a>> {
        let project = planning_project(identifier, "-FEAT-")?;
        Some(self.url(ResourcePath::Feature {
            project,
            identifier,
        }))
    }

    #[must_use]
    pub(crate) fn milestone_markdown<'a>(
        &'a self,
        identifier: &'a str,
        check: Option<i64>,
        label: &'a str,
    ) -> MarkdownReference<'a> {
        MarkdownReference {
            label: LinkLabel::Text(label),
            url: self.milestone_url(identifier, check),
        }
    }

    /// `/{PROJECT}/milestones/{PROJECT}-MS-{n}`, opened at check `n` when
    /// one is given.
    #[must_use]
    pub(crate) fn milestone_url<'a>(
        &'a self,
        identifier: &'a str,
        check: Option<i64>,
    ) -> Option<ResourceUrl<'a>> {
        let project = planning_project(identifier, "-MS-")?;
        if check.is_some_and(|number| number <= 0) {
            return None;
        }
        Some(self.url(ResourcePath::Milestone {
            project,
            identifier,
            check,
        }))
    }

    #[must_use]
    pub(crate) fn module_markdown<'a>(
        &'a self,
        project: &'a str,
        module_id: i64,
        label: &'a str,
    ) -> MarkdownReference<'a> {
        MarkdownReference {
            label: LinkLabel::Escaped(label),
            url: self.module_url(project, module_id),
        }
    }

    #[must_use]
    pub(crate) fn module_url<'a>(
        &'a self,
        project: &'a str,
        module_id: i64,
    ) -> Option<ResourceUrl<'a>> {
        (valid_project_identifier(project) && module_id > 0).then(|| {
            self.url(ResourcePath::Module {
                project,
                id: module_id,
            })
        })
    }

    #[must_use]
    pub(crate) fn issue_comment_markdown<'a>(
        &'a self,
        identifier: &'a str,
        comment_id: i64,
    ) -> MarkdownReference<'a> {
        MarkdownReference {
            label: LinkLabel::Comment(comment_id),
            url: self.issue_comment_url(identifier, comment_id),
        }
    }

    #[must_use]
    pub(crate) fn issue_comment_url<'a>(
        &'a self,
        identifier: &'a str,
        comment_id: i64,
    ) -> Option<ResourceUrl<'a>> {
        (comment_id > 0)
            .then(|| self.issue_url(identifier))
            .flatten()
            .map(|url| url.with_comment(comment_id))
    }

    #[must_use]
    pub(crate) fn page_comment_markdown<'a>(
        &'a self,
        identifier: &'a str,
        page_id: i64,
        comment_id: i64,
    ) -> MarkdownReference<'a> {
        MarkdownReference {
            label: LinkLabel::Comment(comment_id),
            url: self.page_comment_url(identifier, page_id, comment_id),
        }
    }

    #[must_use]
    pub(crate) fn page_comment_url<'a>(
        &'a self,
        identifier: &'a str,
        page_id: i64,
        comment_id: i64,
    ) -> Option<ResourceUrl<'a>> {
        (comment_id > 0)
            .then(|| self.page_url(identifier, page_id))
            .flatten()
            .map(|url| url.with_comment(comment_id))
    }

    fn url<'a>(&'a self, path: ResourcePath<'a>) -> ResourceUrl<'a> {
        ResourceUrl {
            base_url: self.base_url.as_str(),
            path,
            comment_id: None,
        }
    }
}

impl ResourceUrl<'_> {
    fn with_comment(mut self, comment_id: i64) -> Self {
        self.comment_id = Some(comment_id);
        self
    }
}

fn valid_base_url(base_url: &Url) -> bool {
    matches!(base_url.scheme(), "http" | "https")
        && base_url.has_authority()
        && base_url.username().is_empty()
        && base_url.password().is_none()
        && base_url.query().is_none()
        && base_url.fragment().is_none()
        && markdown_safe_path(base_url.path())
}

/// A configured base path is written verbatim into a Markdown link
/// destination. `Url` percent-encodes whitespace and angle brackets there, but
/// it leaves parentheses alone, so a base path of `/)[x](javascript:0` would
/// close our destination and open an attacker-chosen second link. Fail closed
/// to plain text instead, which is how every other malformed input in this
/// module already degrades.
///
/// Only the path is inspected: IPv6 authorities legitimately carry square
/// brackets (`http://[::1]:8080`), and those never reach a position where they
/// can terminate the destination.
fn markdown_safe_path(path: &str) -> bool {
    !path
        .chars()
        .any(|c| matches!(c, '(' | ')' | '[' | ']') || c.is_whitespace() || c.is_control())
}

fn valid_issue_identifier(project: &str, sequence: &str) -> bool {
    valid_project_identifier(project)
        && !sequence.is_empty()
        && sequence.chars().all(|c| c.is_ascii_digit())
}

fn valid_page_identifier(identifier: &str) -> Option<&str> {
    let (project, sequence) = identifier
        .strip_prefix("DOC-")
        .map(|sequence| ("DOC", sequence))
        .or_else(|| identifier.split_once("-DOC-"))?;
    ((project == "DOC" || valid_project_identifier(project))
        && !sequence.is_empty()
        && sequence.chars().all(|c| c.is_ascii_digit()))
    .then_some(project)
}

/// The project of a `PROJ{infix}n` identifier such as `PAY-FEAT-3` or
/// `PAY-MS-1`, when the whole identifier is well formed.
fn planning_project<'a>(identifier: &'a str, infix: &str) -> Option<&'a str> {
    let (project, sequence) = identifier.split_once(infix)?;
    (valid_project_identifier(project)
        && !sequence.is_empty()
        && sequence.chars().all(|c| c.is_ascii_digit()))
    .then_some(project)
}

fn valid_project_identifier(project: &str) -> bool {
    project != "DOC"
        && project.len() <= 5
        && project
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_uppercase())
        && project
            .chars()
            .skip(1)
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::IssueLinkContext;

    #[test]
    fn issue_markdown_preserves_base_path() {
        for base_url in [
            "https://tracker.example/lific",
            "https://tracker.example/lific/",
        ] {
            let context = IssueLinkContext::parse(base_url).unwrap();
            assert_eq!(
                context.issue_markdown("LIF-42").to_string(),
                "[LIF-42](https://tracker.example/lific/LIF/issues/LIF-42)"
            );
        }
    }

    #[test]
    fn issue_rows_print_bare_identifiers_and_the_pattern_once() {
        let rows = IssueLinkContext::parse("https://tracker.example/lific")
            .unwrap()
            .for_issue_rows();
        assert_eq!(rows.issue_markdown("LIF-42").to_string(), "LIF-42");
        assert_eq!(
            rows.issue_links_note(["not an issue", "LIF-42", "LIF-43"]),
            "Issue links look like https://tracker.example/lific/LIF/issues/LIF-42\n"
        );
        assert_eq!(rows.issue_links_note([]), "");
        // What an identifier can't give keeps its link.
        assert_eq!(
            rows.page_markdown("LIF-DOC-3", 7).to_string(),
            "[LIF-DOC-3](https://tracker.example/lific/LIF/pages/7)"
        );
        assert_eq!(
            rows.issue_comment_markdown("LIF-42", 9).to_string(),
            "[comment #9](https://tracker.example/lific/LIF/issues/LIF-42#comment-9)"
        );
        // Structured results still carry every URL.
        assert!(rows.issue_url("LIF-43").is_some());
    }

    #[test]
    fn a_row_pattern_filled_in_is_the_rows_own_url() {
        let context = IssueLinkContext::parse("https://tracker.example/lific").unwrap();
        let patterns =
            context.row_patterns(["issue", "page", "plan", "project", "module", "label"]);
        assert_eq!(patterns.len(), 5, "{patterns:?}");
        for (kind, named, url) in [
            ("issue", "LIF-42", context.issue_url("LIF-42")),
            ("page", "LIF-DOC-3", context.page_url("LIF-DOC-3", 7)),
            ("page", "DOC-3", context.page_url("DOC-3", 7)),
            ("plan", "LIF-PLAN-2", context.plan_url("LIF-PLAN-2", 7)),
            ("project", "LIF", context.project_url("LIF")),
            ("module", "LIF", context.module_url("LIF", 7)),
        ] {
            let filled = patterns[kind]
                .replace("{project}", named.split('-').next().unwrap())
                .replace("{identifier}", named)
                .replace("{id}", "7");
            assert_eq!(filled, url.unwrap().to_string());
        }
    }

    #[test]
    fn base_path_cannot_break_out_of_the_markdown_destination() {
        // Parentheses survive `Url::parse` unescaped, so without the path
        // guard this base renders as
        // `[LIF-42](https://tracker.example/)[evil](javascript:...)`
        // and smuggles a second, attacker-chosen link past the reader.
        for hostile in [
            "https://tracker.example/)[evil](javascript:alert(1",
            "https://tracker.example/a(b",
            "https://tracker.example/a[b]c",
        ] {
            assert!(
                IssueLinkContext::parse(hostile).is_none(),
                "expected {hostile} to be rejected"
            );
        }
    }

    #[test]
    fn feature_and_milestone_links_use_the_web_routes() {
        let context = IssueLinkContext::parse("https://tracker.example").unwrap();
        assert_eq!(
            context.feature_markdown("PAY-FEAT-3").to_string(),
            "[PAY-FEAT-3](https://tracker.example/PAY/features/PAY-FEAT-3)"
        );
        assert_eq!(
            context
                .milestone_markdown("PAY-MS-1", None, "PAY-MS-1")
                .to_string(),
            "[PAY-MS-1](https://tracker.example/PAY/milestones/PAY-MS-1)"
        );
        assert_eq!(
            context
                .milestone_markdown("PAY-MS-1", Some(2), "PAY-MS-1-C2")
                .to_string(),
            "[PAY-MS-1-C2](https://tracker.example/PAY/milestones/PAY-MS-1?check=2)"
        );
        for malformed in ["PAY-FEAT-", "pay-FEAT-1", "PAY-FEAT-1x", "PAY-1"] {
            assert_eq!(context.feature_markdown(malformed).to_string(), malformed);
        }
        assert!(context.milestone_url("PAY-MS-1", Some(0)).is_none());
        assert!(context.milestone_url("PAY-PLAN-1", None).is_none());
    }

    #[test]
    fn ipv6_authorities_still_produce_links() {
        // The path guard must not reject the square brackets an IPv6
        // authority legitimately carries.
        let context = IssueLinkContext::parse("http://[::1]:8080").unwrap();
        assert_eq!(
            context.issue_markdown("LIF-42").to_string(),
            "[LIF-42](http://[::1]:8080/LIF/issues/LIF-42)"
        );
    }

    #[test]
    fn issue_markdown_keeps_malformed_identifiers_plain() {
        let context = IssueLinkContext::parse("https://tracker.example").unwrap();

        for identifier in ["DOC-1", "lif-1", "LIF", "LIF-nope", "TOOLONG-1"] {
            assert_eq!(context.issue_markdown(identifier).to_string(), identifier);
        }
    }

    #[test]
    fn resource_markdown_uses_detail_routes() {
        let context = IssueLinkContext::parse("https://tracker.example/lific").unwrap();

        assert_eq!(
            context.project_markdown("LIF").to_string(),
            "[LIF](https://tracker.example/lific/LIF/overview)"
        );
        assert_eq!(
            context.page_markdown("LIF-DOC-3", 17).to_string(),
            "[LIF-DOC-3](https://tracker.example/lific/LIF/pages/17)"
        );
        assert_eq!(
            context.page_markdown("DOC-3", 18).to_string(),
            "[DOC-3](https://tracker.example/lific/DOC/pages/18)"
        );
        assert_eq!(
            context.plan_markdown("LIF-PLAN-4", 19).to_string(),
            "[LIF-PLAN-4](https://tracker.example/lific/LIF/plans/19)"
        );
        assert_eq!(
            context.module_markdown("LIF", 23, "Backend").to_string(),
            "[Backend](https://tracker.example/lific/LIF/modules/23)"
        );
    }

    #[test]
    fn reserved_doc_identifier_only_links_workspace_pages() {
        let context = IssueLinkContext::parse("https://tracker.example/lific").unwrap();

        assert_eq!(context.project_markdown("DOC").to_string(), "DOC");
        assert_eq!(
            context.plan_markdown("DOC-PLAN-1", 19).to_string(),
            "DOC-PLAN-1"
        );
        assert_eq!(
            context.module_markdown("DOC", 23, "Backend").to_string(),
            "Backend"
        );
        assert_eq!(
            context.page_markdown("DOC-3", 18).to_string(),
            "[DOC-3](https://tracker.example/lific/DOC/pages/18)"
        );
    }

    #[test]
    fn module_markdown_escapes_link_label_delimiters() {
        let context = IssueLinkContext::parse("https://tracker.example/lific").unwrap();

        assert_eq!(
            context
                .module_markdown("LIF", 23, r"API [v2]\stable")
                .to_string(),
            r"[API \[v2\]\\stable](https://tracker.example/lific/LIF/modules/23)"
        );
    }

    #[test]
    fn comment_markdown_points_at_comment_anchor() {
        let context = IssueLinkContext::parse("https://tracker.example/lific").unwrap();

        assert_eq!(
            context.issue_comment_markdown("LIF-42", 7).to_string(),
            "[comment #7](https://tracker.example/lific/LIF/issues/LIF-42#comment-7)"
        );
        assert_eq!(
            context
                .page_comment_markdown("LIF-DOC-3", 17, 8)
                .to_string(),
            "[comment #8](https://tracker.example/lific/LIF/pages/17#comment-8)"
        );
        assert_eq!(
            context.page_comment_markdown("DOC-3", 18, 9).to_string(),
            "[comment #9](https://tracker.example/lific/DOC/pages/18#comment-9)"
        );
    }

    #[test]
    fn attachment_url_preserves_base_path_and_rejects_invalid_ids() {
        for base_url in [
            "https://tracker.example/lific",
            "https://tracker.example/lific/",
        ] {
            let context = IssueLinkContext::parse(base_url).unwrap();
            assert_eq!(
                context.attachment_url(12).unwrap().to_string(),
                "https://tracker.example/lific/api/attachments/12"
            );
        }
        let context = IssueLinkContext::parse("https://tracker.example").unwrap();
        assert!(context.attachment_url(0).is_none());
        assert!(context.attachment_url(-1).is_none());
    }

    #[test]
    fn parse_rejects_ambiguous_or_credential_bearing_bases() {
        for base_url in [
            "file:///tmp/lific",
            "https://user:password@tracker.example",
            "https://tracker.example?tenant=one",
            "https://tracker.example#fragment",
        ] {
            assert!(IssueLinkContext::parse(base_url).is_none(), "{base_url}");
        }
    }

    #[test]
    fn http_request_origin_prefers_public_url_and_falls_back_to_allowlisted_host() {
        let allowed_hosts = vec!["localhost".into(), "tracker.example".into()];
        let public = IssueLinkContext::for_http_request(
            Some("https://tracker.example/lific"),
            Some("localhost:3456"),
            &allowed_hosts,
        )
        .unwrap();
        assert_eq!(
            public.issue_markdown("LIF-1").to_string(),
            "[LIF-1](https://tracker.example/lific/LIF/issues/LIF-1)"
        );

        let direct =
            IssueLinkContext::for_http_request(None, Some("localhost:3456"), &allowed_hosts)
                .unwrap();
        assert_eq!(
            direct.issue_markdown("LIF-1").to_string(),
            "[LIF-1](http://localhost:3456/LIF/issues/LIF-1)"
        );
        assert!(
            IssueLinkContext::for_http_request(None, Some("spoofed.example"), &allowed_hosts,)
                .is_none()
        );
        assert!(
            IssueLinkContext::for_http_request(None, Some(" localhost:3456 "), &allowed_hosts,)
                .is_none()
        );
        assert!(
            IssueLinkContext::for_http_request(
                None,
                Some("evil.example@localhost:3456"),
                &allowed_hosts,
            )
            .is_none()
        );
    }
}
