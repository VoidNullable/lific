import { describe, expect, test } from "bun:test";
import {
  bodyAttachmentIds,
  commentKindLabel,
  fileBadge,
  fileCaption,
  fileCountLabel,
  groupFiles,
  normalizeParentAttachments,
  otherFilesSummary,
} from "../src/lib/attachments/fileIndex";
import type { ParentAttachment } from "../src/lib/api";

function file(id: number, partial: Partial<ParentAttachment> = {}): ParentAttachment {
  return {
    id,
    filename: `shot-${id}.png`,
    mime: "image/png",
    size_bytes: 10,
    uploader_id: 1,
    created_at: "2026-12-01T00:00:00Z",
    alt_text: null,
    on_document: false,
    comments: [],
    ...partial,
  };
}

const ref = (id: number, kind: string, created_at: string) => ({ id, kind, created_at });

describe("bodyAttachmentIds", () => {
  test("finds relative, absolute, thumbnail and HTML references", () => {
    const body = [
      "![a](/api/attachments/7)",
      "[log](https://lific.example/api/attachments/12 \"title\")",
      '<img src="/api/attachments/30/thumbnail">',
      "/api/attachments/70",
    ].join("\n");
    expect([...bodyAttachmentIds(body)].sort((a, b) => a - b)).toEqual([7, 12, 30, 70]);
  });

  test("does not read a longer id as a shorter one", () => {
    expect(bodyAttachmentIds("![x](/api/attachments/123)").has(12)).toBe(false);
  });

  test("handles an empty or missing body", () => {
    expect(bodyAttachmentIds("").size).toBe(0);
    expect(bodyAttachmentIds(undefined).size).toBe(0);
  });
});

describe("groupFiles", () => {
  test("puts each file in one section: text, then comments newest first, then other files", () => {
    const files = [
      file(1, { on_document: true }),
      file(2, { on_document: true }),
      file(3, { comments: [ref(40, "verification", "2026-12-02T00:00:00Z")] }),
      file(4, {
        comments: [ref(43, "decision", "2026-12-03T00:00:00Z"), ref(39, "comment", "2026-12-01T00:00:00Z")],
      }),
      file(5, { on_document: true, comments: [ref(40, "verification", "2026-12-02T00:00:00Z")] }),
    ];
    const groups = groupFiles(files, "![one](/api/attachments/1)");
    expect(groups.map((g) => [g.key, g.label, g.files.map((f) => f.id)])).toEqual([
      ["document", "Description", [1]],
      ["comment-43", "Decision", [4]],
      ["comment-40", "Verification", [3, 5]],
      ["other", "Other files", [2]],
    ]);
    expect(groups[1].commentId).toBe(43);
  });

  test("a file both the text and a comment show stays with the text", () => {
    const groups = groupFiles(
      [file(1, { on_document: true, comments: [ref(9, "comment", "2026-12-02T00:00:00Z")] })],
      "![x](/api/attachments/1)",
      "Page",
    );
    expect(groups.map((g) => g.label)).toEqual(["Page"]);
  });

  test("lists a repeated id once", () => {
    const groups = groupFiles([file(1, { on_document: true }), file(1, { on_document: true })], "");
    expect(groups.flatMap((g) => g.files).length).toBe(1);
  });

  test("uses the newest comment even when the refs arrive unordered", () => {
    const groups = groupFiles(
      [file(1, { comments: [ref(2, "comment", "2026-12-01T00:00:00Z"), ref(5, "decision", "2026-12-05T00:00:00Z")] })],
      "",
    );
    expect(groups[0].commentId).toBe(5);
  });
});

describe("normalizeParentAttachments", () => {
  test("reads an old server's plain list as the document's own files", () => {
    const rows = normalizeParentAttachments([{ ...file(1), on_document: undefined, comments: undefined }]);
    expect(rows[0].on_document).toBe(true);
    expect(rows[0].comments).toEqual([]);
  });

  test("merges duplicate ids and orders comments newest first", () => {
    const rows = normalizeParentAttachments([
      file(1, { comments: [ref(3, "comment", "2026-12-01T00:00:00Z")] }),
      file(1, { on_document: true, comments: [ref(8, "decision", "2026-12-04T00:00:00Z")] }),
    ]);
    expect(rows.length).toBe(1);
    expect(rows[0].on_document).toBe(true);
    expect(rows[0].comments.map((c) => c.id)).toEqual([8, 3]);
  });

  test("ignores a non-array answer and malformed rows", () => {
    expect(normalizeParentAttachments({ items: [] })).toEqual([]);
    expect(normalizeParentAttachments([null, { filename: "x" }])).toEqual([]);
  });
});

describe("labels", () => {
  test("comment kinds", () => {
    expect(commentKindLabel("decision")).toBe("Decision");
    expect(commentKindLabel("verification")).toBe("Verification");
    expect(commentKindLabel("comment")).toBe("Comment");
    expect(commentKindLabel("something-new")).toBe("Comment");
  });

  test("counts", () => {
    expect(fileCountLabel(1)).toBe("1 file");
    expect(fileCountLabel(15)).toBe("15 files");
  });

  test("captions prefer alt text over the name", () => {
    expect(fileCaption({ filename: "a.png", alt_text: "  The login dialog " })).toBe("The login dialog");
    expect(fileCaption({ filename: "a.png", alt_text: "  " })).toBe("a.png");
    expect(fileCaption({ filename: "a.png" })).toBe("a.png");
  });

  test("badges", () => {
    expect(fileBadge({ filename: "trace.log", mime: "text/plain" })).toBe("LOG");
    expect(fileBadge({ filename: "dump.sqlite3", mime: "application/x-sqlite3" })).toBe("SQLIT");
    expect(fileBadge({ filename: "report", mime: "application/pdf" })).toBe("PDF");
    expect(fileBadge({ filename: "README", mime: "text/markdown" })).toBe("FILE");
    expect(fileBadge({ filename: ".env", mime: "application/octet-stream" })).toBe("FILE");
  });

  test("the pointer to other files", () => {
    expect(otherFilesSummary([])).toBe("");
    expect(otherFilesSummary(["a.csv"])).toBe("Also attached: a.csv");
    expect(otherFilesSummary(["a.csv", "b.log"])).toBe("Also attached: a.csv and b.log");
    expect(otherFilesSummary(["a.csv", "b.log", "c.zip"])).toBe("Also attached: a.csv and 2 more files");
  });
});
