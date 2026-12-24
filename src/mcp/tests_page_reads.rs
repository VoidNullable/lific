//! Bounded page reads (LIF-479).

use rmcp::handler::server::wrapper::Parameters;

use super::super::page_reads::{Chars, PAGE_READ_BUDGET, headings};
use super::super::schemas::*;
use super::LificMcp;
use super::tests::{mcp, seed_project};
use crate::db::queries;

fn seed_page(m: &LificMcp, project: &str, content: &str) -> String {
    let result = m.create_page(Parameters(CreatePageInput {
        project: Some(project.into()),
        title: "Working notes".into(),
        content: Some(content.into()),
        ..Default::default()
    }));
    assert!(result.starts_with("Created "), "got: {result}");
    format!("{project}-DOC-1")
}

fn read(m: &LificMcp, identifier: &str, section: Option<&str>, outline: bool) -> String {
    m.get_page(Parameters(GetPageInput {
        identifier: identifier.into(),
        section: section.map(Into::into),
        outline: outline.then_some(true),
        ..Default::default()
    }))
}

fn page_seq(m: &LificMcp, identifier: &str) -> i64 {
    m.read(|conn| {
        let id = queries::resolve_page_identifier(conn, identifier)?;
        Ok(queries::get_page(conn, id)?.seq)
    })
    .unwrap()
}

const NESTED: &str = "Intro line.\n\n## Alpha\nalpha body\n\n### Alpha one\nfirst child\n\n### Alpha two\nsecond child\n\n## Beta\nbeta body\n";

#[test]
fn a_page_within_the_budget_reads_exactly_as_before() {
    let (m, _guard) = mcp();
    seed_project(&m, "Test", "SML");
    // Exactly at the budget still counts as within it.
    let content = format!("## Heading\n{}", "x".repeat(PAGE_READ_BUDGET - 11));
    assert_eq!(content.chars().count(), PAGE_READ_BUDGET);
    let identifier = seed_page(&m, "SML", &content);
    let page = m
        .read(|conn| {
            let id = queries::resolve_page_identifier(conn, &identifier)?;
            queries::get_page(conn, id)
        })
        .unwrap();

    let expected = format!(
        "SML-DOC-1 — Working notes\nStatus: draft | Folder: none | seq: {}\nCreated: {} | Updated: {}\n\n{content}\n",
        page.seq, page.created_at, page.updated_at
    );
    assert_eq!(read(&m, &identifier, None, false), expected);
}

#[test]
fn section_returns_one_heading_and_nothing_after_it() {
    let (m, _guard) = mcp();
    seed_project(&m, "Test", "SEC");
    let identifier = seed_page(&m, "SEC", NESTED);

    let result = read(&m, &identifier, Some("Beta"), false);

    assert!(result.contains("Section: ("), "got: {result}");
    assert_eq!(result.matches("## Beta").count(), 1);
    assert!(!result.contains("Created:") && !result.contains("Updated:"));
    assert!(result.ends_with("## Beta\nbeta body\n"), "got: {result}");
    assert!(!result.contains("alpha body"), "got: {result}");
    assert!(!result.contains("Intro line"), "got: {result}");
}

#[test]
fn section_includes_nested_subsections_until_a_sibling_heading() {
    let (m, _guard) = mcp();
    seed_project(&m, "Test", "NST");
    let identifier = seed_page(&m, "NST", NESTED);

    let alpha = read(&m, &identifier, Some("alpha"), false);
    assert!(alpha.contains("alpha body"), "got: {alpha}");
    assert!(alpha.contains("first child"), "got: {alpha}");
    assert!(alpha.contains("second child"), "got: {alpha}");
    assert!(!alpha.contains("beta body"), "got: {alpha}");

    let first = read(&m, &identifier, Some("Alpha one"), false);
    assert!(
        first.ends_with("### Alpha one\nfirst child\n"),
        "got: {first}"
    );
    assert!(!first.contains("second child"), "got: {first}");
}

#[test]
fn section_matches_an_anchor_or_the_heading_text_in_any_case() {
    let (m, _guard) = mcp();
    seed_project(&m, "Test", "ANC");
    let identifier = seed_page(
        &m,
        "ANC",
        "## Current state (v2)\nnow\n\n## History\nthen\n",
    );

    for query in [
        "current-state-v2",
        "#current-state-v2",
        "CURRENT STATE (V2)",
        "## Current state (v2)",
    ] {
        let result = read(&m, &identifier, Some(query), false);
        assert!(
            result.ends_with("## Current state (v2)\nnow\n"),
            "{query}: {result}"
        );
    }
}

#[test]
fn an_ambiguous_section_lists_each_candidate_with_its_anchor() {
    let (m, _guard) = mcp();
    seed_project(&m, "Test", "AMB");
    let identifier = seed_page(
        &m,
        "AMB",
        "## Week 1\n### Notes\nmonday\n\n## Week 2\n### Notes\ntuesday\n",
    );

    let result = read(&m, &identifier, Some("Notes"), false);
    assert!(
        result.starts_with("Error: 'Notes' matches 2 headings"),
        "got: {result}"
    );
    assert!(
        result.contains("- ### Notes [notes] under \"Week 1\""),
        "got: {result}"
    );
    assert!(
        result.contains("- ### Notes [notes-1] under \"Week 2\""),
        "got: {result}"
    );
    assert!(
        !result.contains("monday"),
        "no content on ambiguity: {result}"
    );

    let second = read(&m, &identifier, Some("notes-1"), false);
    assert!(second.ends_with("### Notes\ntuesday\n"), "got: {second}");
}

#[test]
fn scoped_outlines_and_continuations_use_the_same_anchors_as_the_whole_page() {
    let (m, _guard) = mcp();
    seed_project(&m, "Test", "SCP");
    let text = format!(
        "## Archive\n### notes\nObsolete\n### Next steps\nold\n\
         ## Current\n### notes\nLive\n### next-steps\n{}\nNew ending\n\
         ## Appendix\n### notes\nOther\n",
        "é".repeat(PAGE_READ_BUDGET + 100)
    );
    let id = seed_page(&m, "SCP", &text);
    for outline in [true, false] {
        let result = read(&m, &id, Some("Current"), outline);
        assert!(result.contains("### notes [notes-1] (15)"), "{result}");
        assert!(result.contains("### next-steps [next-steps-1]"), "{result}");
        assert!(!result.contains("Obsolete") && !result.contains("Appendix"));
    }
    let notes = read(&m, &id, Some("notes-1"), false);
    assert!(notes.ends_with("### notes\nLive\n"), "{notes}");
    let long = read(&m, &id, Some("next-steps-1"), false);
    assert!(long.contains("section=\"next-steps-1\", offset="));
    let (_, offset) = shown_after(&long, "Start of the section:\n");
    let rest = read_at(&m, &id, Some("next-steps-1"), offset.unwrap());
    assert!(rest.ends_with("New ending\n\n"));
}

#[test]
fn an_unknown_section_is_an_error_that_points_at_the_outline() {
    let (m, _guard) = mcp();
    seed_project(&m, "Test", "UNK");
    let identifier = seed_page(&m, "UNK", NESTED);

    let result = read(&m, &identifier, Some("Gamma"), false);
    assert!(result.starts_with("Error: no heading"), "got: {result}");
    assert!(!result.contains("Try section"), "got: {result}");
    assert!(result.contains("outline=true"), "got: {result}");
}

#[test]
fn a_missing_section_suggests_up_to_three_usable_anchors_without_reading_the_bodies() {
    let (m, _guard) = mcp();
    seed_project(&m, "Test", "HNT");
    let text = format!(
        "```\n## Rollback code\n```\n## Rollback {}\n## Rollback checklist\nold body\n\
         ## Rollback checklist\nnew body\n## Rollback (manual)\nmanual body\n## Rollback plan\n",
        "x".repeat(100)
    );
    let id = seed_page(&m, "HNT", &text);
    let miss = read(&m, &id, Some("## Rollback"), false);
    assert!(miss.starts_with("Error: no heading"), "{miss}");
    assert!(
        !miss.contains("body") && miss.contains("outline=true"),
        "{miss}"
    );
    let suggestions: Vec<_> = miss
        .split("section=\"")
        .skip(1)
        .map(|s| s.split_once('"').unwrap().0)
        .collect();
    assert_eq!(
        suggestions,
        [
            "rollback-checklist",
            "rollback-checklist-1",
            "rollback-manual"
        ]
    );
    let result = read(&m, &id, Some(suggestions[1]), false);
    assert!(
        result.ends_with("## Rollback checklist\nnew body\n"),
        "{result}"
    );
}

#[test]
fn outline_lists_headings_with_levels_section_sizes_and_the_seq() {
    let (m, _guard) = mcp();
    seed_project(&m, "Test", "OUT");
    let identifier = seed_page(&m, "OUT", NESTED);
    let seq = page_seq(&m, &identifier);

    let result = read(&m, &identifier, None, true);

    let size = |heading: &str, until: Option<&str>| {
        let start = NESTED.find(heading).unwrap();
        let end = until.map_or(NESTED.len(), |next| NESTED.find(next).unwrap());
        NESTED[start..end].chars().count()
    };
    let expected = format!(
        "\nOutline (seq {seq}, {} chars; sizes include subsections):\n## Alpha ({})\n  ### Alpha one ({})\n  ### Alpha two ({})\n## Beta ({})\n",
        NESTED.chars().count(),
        size("## Alpha", Some("## Beta")),
        size("### Alpha one", Some("### Alpha two")),
        size("### Alpha two", Some("## Beta")),
        size("## Beta", None),
    );
    assert!(result.ends_with(&expected), "got: {result}");
    assert!(!result.contains("alpha body"), "outline only: {result}");
    assert!(!result.contains("Created:") && !result.contains("Updated:"));
}

#[test]
fn sizes_count_characters_not_bytes() {
    let content = "## Café\néé\n";
    let parsed = headings(content);
    assert_eq!(parsed.len(), 1);
    let section = &content[parsed[0].start..parsed[0].end];
    assert_eq!(section.chars().count(), 11);
    assert_eq!(Chars(1_234_567).to_string(), "1,234,567");
}

#[test]
fn headings_inside_fenced_code_blocks_are_not_headings() {
    let content = "## Real\n```bash\n# a shell comment\n```\n~~~~\n## also code\n~~~\n## still code\n~~~~\n    # indented code\n### After #\n# C#\n";
    let parsed = headings(content);
    let texts: Vec<&str> = parsed.iter().map(|h| h.text.as_str()).collect();
    assert_eq!(texts, ["Real", "After", "C#"]);
    // The fenced lines belong to the section they sit in.
    assert!(content[parsed[0].start..parsed[0].end].contains("# a shell comment"));
}

#[test]
fn an_oversized_page_returns_its_outline_and_opening_with_the_section_call() {
    let (m, _guard) = mcp();
    seed_project(&m, "Test", "BIG");
    let mut content = String::from("Opening paragraph.\n\n");
    for week in 1..=40 {
        content.push_str(&format!("## Week {week}\n"));
        for line in 0..100 {
            content.push_str(&format!("week {week} entry {line}\n"));
        }
        content.push('\n');
    }
    assert!(content.chars().count() > 2 * PAGE_READ_BUDGET);
    let identifier = seed_page(&m, "BIG", &content);
    let seq = page_seq(&m, &identifier);

    let result = read(&m, &identifier, None, false);

    assert!(
        result.contains(&format!(
            "chars, over the {}-char read budget",
            Chars(PAGE_READ_BUDGET)
        )),
        "got: {result}"
    );
    assert!(
        result.contains("Next: get_page(identifier=\"BIG-DOC-1\", offset="),
        "got: {result}"
    );
    assert!(
        result.contains("Or read one section by heading instead"),
        "got: {result}"
    );
    assert!(
        result.contains(&format!("Outline (seq {seq};")),
        "got: {result}"
    );
    assert!(result.contains("\n## Week 40 ("), "full outline: {result}");
    assert!(
        result.contains("\nStart of the page:\nOpening paragraph."),
        "got: {result}"
    );
    assert!(!result.contains("week 40 entry 99"), "the tail stays out");
    assert!(result.contains("\n[Chars 0 to "), "got: {result}");
    assert!(
        result.chars().count() < PAGE_READ_BUDGET + 1_000,
        "{} chars",
        result.chars().count()
    );

    // And the tail is one section read away.
    let tail = read(&m, &identifier, Some("Week 40"), false);
    assert!(tail.ends_with("week 40 entry 99\n"), "got: {tail}");
}

#[test]
fn an_oversized_page_without_headings_says_it_cannot_be_sectioned() {
    let (m, _guard) = mcp();
    seed_project(&m, "Test", "FLT");
    let identifier = seed_page(&m, "FLT", &"flat line\n".repeat(PAGE_READ_BUDGET / 5));

    let result = read(&m, &identifier, None, false);
    assert!(result.contains("so only its first "), "got: {result}");
    assert!(!result.contains("by heading"), "got: {result}");
    assert!(!result.contains("Outline"), "got: {result}");
    assert!(result.contains("\n[Chars 0 to "), "got: {result}");
}

#[test]
fn an_oversized_section_is_itself_outlined() {
    let (m, _guard) = mcp();
    seed_project(&m, "Test", "BSC");
    let mut content = String::from("## Log\n");
    for day in 1..=3 {
        content.push_str(&format!(
            "### Day {day}\n{}\n",
            "entry\n".repeat(PAGE_READ_BUDGET / 5)
        ));
    }
    let identifier = seed_page(&m, "BSC", &content);

    let result = read(&m, &identifier, Some("Log"), false);
    assert!(result.contains("This section is "), "got: {result}");
    assert!(result.contains("\n  ### Day 3 ("), "got: {result}");
    assert!(result.chars().count() < PAGE_READ_BUDGET + 1_000);

    let outline = read(&m, &identifier, Some("Log"), true);
    assert!(outline.contains("\n  ### Day 2 ("), "got: {outline}");
    assert!(!outline.contains("entry"), "got: {outline}");
}

#[test]
fn an_oversized_page_with_a_huge_outline_drops_deeper_headings_first() {
    let (m, _guard) = mcp();
    seed_project(&m, "Test", "DEP");
    let mut content = String::new();
    for part in 1..=300 {
        content.push_str(&format!("## Part {part}\n"));
        for sub in 1..=5 {
            content.push_str(&format!("### Part {part} detail {sub}\nsome text\n"));
        }
    }
    let identifier = seed_page(&m, "DEP", &content);

    let result = read(&m, &identifier, None, false);
    assert!(
        result.contains("Deeper headings are omitted"),
        "got: {result}"
    );
    assert!(result.contains("\n## Part 300 ("), "got: {result}");
    assert!(!result.contains("  ### Part"), "got: {result}");
    assert!(result.chars().count() < PAGE_READ_BUDGET + 1_000);

    let outline = read(&m, &identifier, None, true);
    assert!(
        outline.contains("  ### Part 300 detail 5 ("),
        "got: {outline}"
    );
}

// ── LIF-480: get_page(since_seq) ──

fn read_since(m: &LificMcp, identifier: &str, since_seq: i64) -> String {
    m.get_page(Parameters(GetPageInput {
        identifier: identifier.into(),
        since_seq: Some(since_seq),
        ..Default::default()
    }))
}

fn edit(m: &LificMcp, identifier: &str, old: &str, new: &str) {
    let result = m.update_page(Parameters(UpdatePageInput {
        identifier: identifier.into(),
        old_string: Some(old.into()),
        new_string: Some(new.into()),
        ..Default::default()
    }));
    assert!(result.starts_with("Edited "), "got: {result}");
}

fn revision_count(m: &LificMcp, identifier: &str) -> i64 {
    m.read(|conn| {
        let id = queries::resolve_page_identifier(conn, identifier)?;
        Ok(conn.query_row(
            "SELECT count(*) FROM page_revisions WHERE page_id = ?1",
            [id],
            |row| row.get(0),
        )?)
    })
    .unwrap()
}

fn numbered_lines(count: usize) -> String {
    let mut lines = String::new();
    for n in 1..=count {
        lines.push_str(&format!("line {n}\n"));
    }
    lines
}

#[test]
fn since_seq_returns_only_the_changed_hunks_and_the_current_seq() {
    let (m, _guard) = mcp();
    seed_project(&m, "Test", "DIF");
    let identifier = seed_page(&m, "DIF", &numbered_lines(30));
    let created = page_seq(&m, &identifier);
    edit(&m, &identifier, "line 5\n", "line five\n");
    let first = page_seq(&m, &identifier);
    edit(&m, &identifier, "line 25\n", "line twenty-five\n");
    let now = page_seq(&m, &identifier);
    assert!(created < first && first < now);

    let result = read_since(&m, &identifier, first);

    assert!(
        result.contains(&format!(
            "Content changes since seq {first} (now seq {now}):"
        )),
        "got: {result}"
    );
    assert!(
        result.contains("\n-line 25\n+line twenty-five\n"),
        "got: {result}"
    );
    assert!(result.contains("@@ -23,5 +23,5 @@"), "got: {result}");
    assert!(
        result.contains(" line 23\n"),
        "two lines of context: {result}"
    );
    assert!(!result.contains("line 22\n"), "no more context: {result}");
    assert!(
        !result.contains("line five"),
        "the earlier edit is not repeated: {result}"
    );
    assert!(
        !result.contains("line 15"),
        "unchanged content stays out: {result}"
    );

    // From the page's first version, both edits show.
    let both = read_since(&m, &identifier, created);
    assert!(both.contains("-line 5\n+line five\n"), "got: {both}");
    assert!(
        both.contains("-line 25\n+line twenty-five\n"),
        "got: {both}"
    );
}

#[test]
fn since_seq_between_versions_diffs_from_the_version_current_then() {
    let (m, _guard) = mcp();
    seed_project(&m, "Test", "MID");
    seed_project(&m, "Other", "OTH");
    let identifier = seed_page(&m, "MID", &numbered_lines(10));
    edit(&m, &identifier, "line 2\n", "line two\n");
    // Seq is instance-wide: a seq read from another entity is a point in
    // time between this page's versions.
    let elsewhere = seed_page(&m, "OTH", "unrelated");
    let between = page_seq(&m, &elsewhere);
    edit(&m, &identifier, "line 8\n", "line eight\n");

    let result = read_since(&m, &identifier, between);
    assert!(result.contains("+line eight"), "got: {result}");
    assert!(!result.contains("line two"), "got: {result}");
}

#[test]
fn since_seq_reports_unchanged_content_when_only_metadata_moved() {
    let (m, _guard) = mcp();
    seed_project(&m, "Test", "SAM");
    let identifier = seed_page(&m, "SAM", "body\n");
    let before = page_seq(&m, &identifier);
    m.update_page(Parameters(UpdatePageInput {
        identifier: identifier.clone(),
        title: Some("Renamed".into()),
        status: Some("active".into()),
        ..Default::default()
    }));
    let now = page_seq(&m, &identifier);
    assert!(now > before);

    let result = read_since(&m, &identifier, before);
    assert!(
        result.ends_with(&format!(
            "\nContent unchanged since seq {before} (now seq {now}).\n"
        )),
        "got: {result}"
    );
    assert_eq!(
        revision_count(&m, &identifier),
        1,
        "no row without a content change"
    );
}

#[test]
fn an_unknown_since_seq_falls_back_to_the_full_page_with_a_note() {
    let (m, _guard) = mcp();
    seed_project(&m, "Test", "FBK");
    let identifier = seed_page(&m, "FBK", "first\n");
    let created = page_seq(&m, &identifier);
    edit(&m, &identifier, "first", "second");

    for unknown in [created - 1, 1_000_000] {
        let result = read_since(&m, &identifier, unknown);
        assert!(
            result.contains(&format!(
                "Note: seq {unknown} is outside this page's recorded history"
            )),
            "got: {result}"
        );
        assert!(
            result.ends_with("follows.\n\nsecond\n\n"),
            "the normal response follows: {result}"
        );
    }
}

#[test]
fn since_seq_cannot_be_combined_with_a_section_or_outline() {
    let (m, _guard) = mcp();
    seed_project(&m, "Test", "CMB");
    let identifier = seed_page(&m, "CMB", NESTED);
    let result = m.get_page(Parameters(GetPageInput {
        identifier,
        section: Some("Beta".into()),
        since_seq: Some(1),
        ..Default::default()
    }));
    assert!(
        result.starts_with("Error: since_seq cannot be combined"),
        "got: {result}"
    );
}

#[test]
fn page_history_keeps_the_latest_fifty_versions() {
    let (m, _guard) = mcp();
    seed_project(&m, "Test", "CAP");
    let identifier = seed_page(&m, "CAP", "version 0\n");
    let created = page_seq(&m, &identifier);
    for version in 1..=60 {
        edit(
            &m,
            &identifier,
            &format!("version {}\n", version - 1),
            &format!("version {version}\n"),
        );
    }
    assert_eq!(revision_count(&m, &identifier), 50);
    assert!(read_since(&m, &identifier, created).contains("outside this page's recorded history"));
}

#[test]
fn page_history_drops_old_versions_past_the_size_cap() {
    let (m, _guard) = mcp();
    seed_project(&m, "Test", "SZC");
    let big = "x".repeat(400_000);
    let identifier = seed_page(&m, "SZC", &format!("v0\n{big}"));
    for version in 1..=6 {
        edit(
            &m,
            &identifier,
            &format!("v{}\n", version - 1),
            &format!("v{version}\n"),
        );
    }
    // Each version is just over 400,000 characters, so the newest four fit
    // in 2,000,000 and the older three are dropped.
    assert_eq!(revision_count(&m, &identifier), 4);
}

#[test]
fn page_history_is_deleted_with_the_page() {
    let (m, _guard) = mcp();
    seed_project(&m, "Test", "DEL");
    let identifier = seed_page(&m, "DEL", "one\n");
    edit(&m, &identifier, "one", "two");
    assert_eq!(revision_count(&m, &identifier), 2);
    let id = m
        .read(|conn| queries::resolve_page_identifier(conn, &identifier))
        .unwrap();

    let conn = m.db.write().unwrap();
    conn.execute("DELETE FROM pages WHERE id = ?1", [id])
        .unwrap();
    let left: i64 = conn
        .query_row(
            "SELECT count(*) FROM page_revisions WHERE page_id = ?1",
            [id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(left, 0);
}

// ── LIF-481: page writes warn above the read budget ──

const OVERSIZE_NOTE: &str = "over the 30,000-char read budget. get_page returns the outline and opening. Consider splitting.";

#[test]
fn create_page_warns_only_when_the_content_exceeds_the_read_budget() {
    let (m, _guard) = mcp();
    seed_project(&m, "Test", "WCR");
    let create = |content: String| {
        m.create_page(Parameters(CreatePageInput {
            project: Some("WCR".into()),
            title: "Notes".into(),
            content: Some(content),
            ..Default::default()
        }))
    };

    let small = create("x".repeat(PAGE_READ_BUDGET));
    assert_eq!(small, "Created WCR-DOC-1: Notes");

    let big = create("x".repeat(PAGE_READ_BUDGET + 1));
    assert_eq!(
        big,
        format!("Created WCR-DOC-2: Notes\nNote: 30,001 chars, {OVERSIZE_NOTE}")
    );
}

#[test]
fn update_page_warns_only_when_the_resulting_content_exceeds_the_read_budget() {
    let (m, _guard) = mcp();
    seed_project(&m, "Test", "WUP");
    let identifier = seed_page(&m, "WUP", "short");
    let update = |content: Option<String>, title: Option<&str>| {
        m.update_page(Parameters(UpdatePageInput {
            identifier: identifier.clone(),
            overwrite: content.as_ref().map(|_| true),
            expected_seq: content.as_ref().map(|_| page_seq(&m, &identifier)),
            content,
            title: title.map(Into::into),
            ..Default::default()
        }))
    };

    assert_eq!(
        update(Some("still short".into()), None),
        format!(
            "Updated WUP-DOC-1: Working notes | seq: {}",
            page_seq(&m, &identifier)
        )
    );
    let grown = update(Some("y".repeat(40_000)), None);
    assert!(
        grown.ends_with(&format!("40,000 chars, {OVERSIZE_NOTE}")),
        "got: {grown}"
    );
    // The warning follows the stored content, not just this write's fields.
    let renamed = update(None, Some("Renamed"));
    assert!(
        renamed.starts_with(&format!(
            "Updated WUP-DOC-1: Renamed | seq: {}\nNote: ",
            page_seq(&m, &identifier)
        )),
        "got: {renamed}"
    );
}

#[test]
fn edit_page_warns_only_when_the_edited_content_exceeds_the_read_budget() {
    let (m, _guard) = mcp();
    seed_project(&m, "Test", "WED");
    let identifier = seed_page(
        &m,
        "WED",
        &format!("head\n{}", "z".repeat(PAGE_READ_BUDGET - 10)),
    );
    let edit_to = |old: &str, new: &str| {
        m.update_page(Parameters(UpdatePageInput {
            identifier: identifier.clone(),
            old_string: Some(old.into()),
            new_string: Some(new.into()),
            ..Default::default()
        }))
    };

    assert_eq!(
        edit_to("head", "top"),
        format!(
            "Edited WED-DOC-1: content | 1 replaced | seq: {}",
            page_seq(&m, &identifier)
        )
    );
    let over = edit_to("top", "top line that pushes the page over");
    assert!(
        over.starts_with(&format!(
            "Edited WED-DOC-1: content | 1 replaced | seq: {}\nNote: ",
            page_seq(&m, &identifier)
        )),
        "got: {over}"
    );
    assert!(over.ends_with(OVERSIZE_NOTE), "got: {over}");
}

// ── LIF-479 follow-up: `offset` continues a cut read ──

fn read_at(m: &LificMcp, identifier: &str, section: Option<&str>, offset: usize) -> String {
    m.get_page(Parameters(GetPageInput {
        identifier: identifier.into(),
        section: section.map(Into::into),
        offset: Some(offset),
        ..Default::default()
    }))
}

/// The slice a response shows after `marker`, and the offset its
/// continuation line names (None on the last slice).
fn shown_after<'a>(result: &'a str, marker: &str) -> (&'a str, Option<usize>) {
    let start = result
        .find(marker)
        .unwrap_or_else(|| panic!("no {marker:?} in {result}"))
        + marker.len();
    match result[start..].rfind("\n[Chars ") {
        Some(end) => {
            let rest = &result[start + end..];
            let next = rest
                .split_once(", offset=")
                .and_then(|(_, tail)| tail.split_once(')'))
                .map(|(number, _)| number.parse().unwrap());
            (&result[start..start + end], next)
        }
        None => (
            result[start..]
                .strip_suffix('\n')
                .expect("slice ends the response"),
            None,
        ),
    }
}

fn amendment_log() -> (String, String) {
    let mut section = String::from("# 4. Amendment log\n");
    for entry in 1..=1_500 {
        section.push_str(&format!(
            "- 2026-09-{:02}: entry {entry} amends the current state of the plan.\n",
            entry % 28 + 1
        ));
    }
    let page = format!("# 3. State\nnow\n\n{section}# 5. Next\nlater\n");
    (page, section)
}

#[test]
fn a_headingless_oversized_section_can_be_walked_to_the_end_by_offset() {
    let (m, _guard) = mcp();
    seed_project(&m, "Test", "WLK");
    let (page, section) = amendment_log();
    assert!(section.chars().count() > 3 * PAGE_READ_BUDGET);
    let identifier = seed_page(&m, "WLK", &page);
    let seq = page_seq(&m, &identifier);

    let first = read(&m, &identifier, Some("4. Amendment log"), false);
    assert!(
        !first.contains("by heading"),
        "no subsection to offer: {first}"
    );
    assert!(!first.contains("Outline"), "nothing to outline: {first}");
    let (text, mut next) = shown_after(&first, "Start of the section:\n");
    let mut walked = text.to_string();
    let mut calls = 0;
    while let Some(offset) = next {
        assert!(walked.ends_with('\n'), "every cut is at a line end");
        assert_eq!(
            walked.chars().count(),
            offset,
            "offsets match what was shown"
        );
        assert!(first.contains(
            "Next: get_page(identifier=\"WLK-DOC-1\", section=\"4. Amendment log\", offset="
        ));
        let result = read_at(&m, &identifier, Some("4. Amendment log"), offset);
        assert!(!result.contains("Outline"), "no outline repeated: {result}");
        let (text, after) = shown_after(
            &result,
            &format!("of section \"4. Amendment log\" (seq {seq}):\n"),
        );
        next = after;
        assert!(
            result.contains(&format!("\nChars {} to ", Chars(offset))),
            "got: {result}"
        );
        walked.push_str(text);
        calls += 1;
        assert!(calls < 10);
    }
    assert!(calls >= 3);
    assert_eq!(walked, section, "the slices rebuild the section exactly");
}

#[test]
fn an_oversized_page_can_be_walked_to_the_end_by_offset() {
    let (m, _guard) = mcp();
    seed_project(&m, "Test", "WPG");
    let content = amendment_log().0;
    let identifier = seed_page(&m, "WPG", &content);
    let seq = page_seq(&m, &identifier);

    let first = read(&m, &identifier, None, false);
    // "# 5. Next" is still unread, so a section is worth offering.
    assert!(
        first.contains("Or read one section by heading instead"),
        "got: {first}"
    );
    let (text, mut next) = shown_after(&first, "Start of the page:\n");
    let mut walked = text.to_string();
    while let Some(offset) = next {
        let result = read_at(&m, &identifier, None, offset);
        let (text, after) = shown_after(&result, &format!(" (seq {seq}):\n"));
        walked.push_str(text);
        next = after;
    }
    assert_eq!(walked, content);
}

#[test]
fn a_cut_falls_on_a_line_end_near_the_budget_or_exactly_at_it() {
    let (m, _guard) = mcp();
    seed_project(&m, "Test", "CUT");
    // 1,500-char lines: the budget lands mid-line, within reach of a line end.
    let line = format!("{}\n", "a".repeat(1_500));
    let identifier = seed_page(&m, "CUT", &line.repeat(50));
    let result = read_at(&m, &identifier, None, 0);
    let (text, next) = shown_after(&result, "):\n");
    assert_eq!(text, line.repeat(19), "19 whole lines, not 19.98");
    assert_eq!(next, Some(19 * 1_501));

    // One 70,000-char line: no line end in reach, so the cut is exact.
    seed_project(&m, "Test", "LNG");
    let identifier = seed_page(&m, "LNG", &"b".repeat(70_000));
    let result = read_at(&m, &identifier, None, 0);
    let (text, next) = shown_after(&result, "):\n");
    assert_eq!(text.chars().count(), PAGE_READ_BUDGET);
    assert_eq!(next, Some(PAGE_READ_BUDGET));
    assert!(
        result.contains("of 70,000 shown; 40,000 remain."),
        "got: {result}"
    );
}

#[test]
fn an_offset_at_or_past_the_end_is_an_error() {
    let (m, _guard) = mcp();
    seed_project(&m, "Test", "END");
    let identifier = seed_page(&m, "END", NESTED);
    let beta = "## Beta\nbeta body\n".chars().count();

    let past = read_at(&m, &identifier, Some("Beta"), beta);
    assert_eq!(
        past,
        format!("Error: offset {beta} is past the end of the section, which has {beta} chars")
    );
    let page = read_at(&m, &identifier, None, 1_000_000);
    assert!(
        page.starts_with("Error: offset 1000000 is past the end of the page"),
        "got: {page}"
    );

    let last = read_at(&m, &identifier, Some("Beta"), beta - 2);
    assert!(
        last.ends_with(&format!(
            "of section \"Beta\" (seq {}):\ny\n\n",
            page_seq(&m, &identifier)
        )),
        "got: {last:?}"
    );
}

#[test]
fn offset_cannot_be_combined_with_outline_or_since_seq() {
    let (m, _guard) = mcp();
    seed_project(&m, "Test", "OCB");
    let identifier = seed_page(&m, "OCB", NESTED);

    let outline = m.get_page(Parameters(GetPageInput {
        identifier: identifier.clone(),
        outline: Some(true),
        offset: Some(0),
        ..Default::default()
    }));
    assert_eq!(outline, "Error: offset cannot be combined with outline");

    let since = m.get_page(Parameters(GetPageInput {
        identifier,
        since_seq: Some(1),
        offset: Some(0),
        ..Default::default()
    }));
    assert_eq!(
        since,
        "Error: since_seq cannot be combined with section, outline or offset"
    );
}

#[test]
fn a_cut_offers_sections_only_when_the_unread_part_has_headings() {
    let (m, _guard) = mcp();
    seed_project(&m, "Test", "MSG");
    // A heading at the top only: the outline shows, but nothing after the
    // cut can be read by section.
    let top_only = format!("## Log\n{}", "- entry\n".repeat(8_000));
    let identifier = seed_page(&m, "MSG", &top_only);
    let result = read(&m, &identifier, None, false);
    assert!(result.contains("\nOutline (seq "), "got: {result}");
    assert!(
        result.contains("Next: get_page(identifier=\"MSG-DOC-1\", offset="),
        "got: {result}"
    );
    assert!(!result.contains("by heading"), "got: {result}");

    // A section whose subsections start past the cut offers them.
    seed_project(&m, "Test", "SUB");
    let nested = format!("## Log\n{}### Later\nmore\n", "- entry\n".repeat(8_000));
    let identifier = seed_page(&m, "SUB", &nested);
    let result = read(&m, &identifier, Some("Log"), false);
    assert!(
        result.contains("Next: get_page(identifier=\"SUB-DOC-1\", section=\"Log\", offset="),
        "got: {result}"
    );
    assert!(
        result.contains("Or read one subsection by heading instead (outline=true lists them)."),
        "got: {result}"
    );
}

#[test]
fn a_continuation_selects_an_ambiguous_section_by_its_anchor() {
    let (m, _guard) = mcp();
    seed_project(&m, "Test", "DUP");
    let content = format!("## Notes\nshort\n## Notes\n{}", "- entry\n".repeat(8_000));
    let identifier = seed_page(&m, "DUP", &content);
    let result = read(&m, &identifier, Some("notes-1"), false);
    assert!(
        result.contains("section=\"notes-1\", offset="),
        "got: {result}"
    );
}
