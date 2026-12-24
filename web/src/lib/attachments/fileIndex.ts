// The Files index on issue and page detail: which section each file belongs
// in, and the words around it. Pure so the grouping can be tested without a
// browser.
//
// Every file appears once. A file the text shows belongs to the text; one
// only comments link belongs to the newest of those comments; one linked to
// the document that its text no longer shows (uploaded straight to it, or
// removed from the text) goes under "Other files".

import type { AttachmentCommentRef, ParentAttachment } from "../api";

export type FileGroupKind = "document" | "comment" | "other";

export interface FileGroup {
  /** Stable key, also the section's DOM id suffix. */
  key: string;
  kind: FileGroupKind;
  label: string;
  /** The comment a "comment" group jumps to. */
  commentId: number | null;
  files: ParentAttachment[];
}

// `/api/attachments/7`, absolute or relative, optionally `/thumbnail`, inside
// a Markdown link, an image or raw HTML.
const BODY_REF_RE = /(?:https?:\/\/[^\s/()"'<>]+)?\/api\/attachments\/(\d+)(?![\d])/g;

/** Ids of the attachments a Markdown body references. */
export function bodyAttachmentIds(body: string | null | undefined): Set<number> {
  const ids = new Set<number>();
  if (!body) return ids;
  for (const match of body.matchAll(BODY_REF_RE)) ids.add(Number(match[1]));
  return ids;
}

export function commentKindLabel(kind: string): string {
  if (kind === "decision") return "Decision";
  if (kind === "verification") return "Verification";
  return "Comment";
}

export function fileCountLabel(n: number): string {
  return n === 1 ? "1 file" : `${n} files`;
}

/** The text under a tile: the alt text when there is one, else the name. */
export function fileCaption(file: { filename: string; alt_text?: string | null }): string {
  const alt = file.alt_text?.trim();
  return alt ? alt : file.filename;
}

export function isImageFile(file: { mime: string }): boolean {
  return file.mime.startsWith("image/");
}

/** Short type badge for a file tile: the extension, else the mime subtype. */
export function fileBadge(file: { filename: string; mime: string }): string {
  const dot = file.filename.lastIndexOf(".");
  const ext = dot > 0 && dot < file.filename.length - 1 ? file.filename.slice(dot + 1) : "";
  const clean = (s: string) => s.replace(/[^a-z0-9]/gi, "").toUpperCase();
  if (clean(ext)) return clean(ext).slice(0, 5);
  const subtype = clean(file.mime.split("/")[1] ?? "");
  return subtype && subtype.length <= 4 ? subtype : "FILE";
}

/** Normalize the `include_comments` answer: one row per id, comments newest
 *  first. A server that predates the flag ignores it and answers with the
 *  document's own files, which read as `on_document` with no comments. */
export function normalizeParentAttachments(data: unknown): ParentAttachment[] {
  const rows = Array.isArray(data) ? data : [];
  const byId = new Map<number, ParentAttachment>();
  for (const raw of rows) {
    if (!raw || typeof raw !== "object" || typeof (raw as { id?: unknown }).id !== "number") continue;
    const row = raw as Partial<ParentAttachment> & { id: number };
    const comments = Array.isArray(row.comments)
      ? row.comments.filter((c): c is AttachmentCommentRef => !!c && typeof c.id === "number")
      : [];
    const onDocument = typeof row.on_document === "boolean" ? row.on_document : !Array.isArray(row.comments);
    const seen = byId.get(row.id);
    if (seen) {
      seen.on_document ||= onDocument;
      for (const c of comments) if (!seen.comments.some((s) => s.id === c.id)) seen.comments.push(c);
      continue;
    }
    byId.set(row.id, { ...(row as ParentAttachment), on_document: onDocument, comments: [...comments] });
  }
  return [...byId.values()].map((row) => ({ ...row, comments: row.comments.sort(newerFirst) }));
}

function newerFirst(a: AttachmentCommentRef, b: AttachmentCommentRef): number {
  if (a.created_at === b.created_at) return b.id - a.id;
  return b.created_at < a.created_at ? -1 : 1;
}

/** Sections for the Files index: the text first, then comments newest
 *  first, then the document's other files. Empty sections are left out. */
export function groupFiles(
  files: ParentAttachment[],
  body: string | null | undefined,
  documentLabel = "Description",
): FileGroup[] {
  const inBody = bodyAttachmentIds(body);
  const doc: ParentAttachment[] = [];
  const other: ParentAttachment[] = [];
  const byComment = new Map<number, { ref: AttachmentCommentRef; files: ParentAttachment[] }>();
  const seen = new Set<number>();

  for (const file of files) {
    if (seen.has(file.id)) continue;
    seen.add(file.id);
    if (file.on_document && inBody.has(file.id)) {
      doc.push(file);
      continue;
    }
    const ref = file.comments.reduce<AttachmentCommentRef | null>(
      (latest, c) => !latest || newerFirst(c, latest) < 0 ? c : latest, null,
    );
    if (ref) {
      const entry = byComment.get(ref.id) ?? { ref, files: [] };
      entry.files.push(file);
      byComment.set(ref.id, entry);
      continue;
    }
    other.push(file);
  }

  const groups: FileGroup[] = [];
  if (doc.length > 0) {
    groups.push({ key: "document", kind: "document", label: documentLabel, commentId: null, files: doc });
  }
  const comments = [...byComment.values()].sort((a, b) => newerFirst(a.ref, b.ref));
  for (const { ref, files: list } of comments) {
    groups.push({
      key: `comment-${ref.id}`,
      kind: "comment",
      label: commentKindLabel(ref.kind),
      commentId: ref.id,
      files: list,
    });
  }
  if (other.length > 0) {
    groups.push({ key: "other", kind: "other", label: "Other files", commentId: null, files: other });
  }
  return groups;
}

/** The one-line pointer under the text to files nothing shows: their names
 *  while they fit, else the first and a count. */
export function otherFilesSummary(names: string[]): string {
  if (names.length === 0) return "";
  if (names.length === 1) return `Also attached: ${names[0]}`;
  if (names.length === 2) return `Also attached: ${names[0]} and ${names[1]}`;
  return `Also attached: ${names[0]} and ${names.length - 1} more files`;
}
