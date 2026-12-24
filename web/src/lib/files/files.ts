// LIF-418: pure helpers behind the project Files view.
//
// Everything here is a plain function over plain data so it can be unit
// tested (web/tests/files.test.ts) without mounting a component: the type
// choices, a row's preview, the empty-result wording, the sweep countdown wording, the delete-confirm sentence, the
// client-side permission mirror, and the route a linked-entity chip navigates
// to. Files.svelte holds only rendering and fetching.

import type { LinkedEntity, MimeClass, ProjectAttachment } from "../api";
import { routeWithCommentTarget } from "../commentLinks";

/** The type choices, in display order. `null` leaves every type in. */
export const MIME_FILTERS: { value: MimeClass | null; label: string }[] = [
  { value: null, label: "All" },
  { value: "image", label: "Images" },
  { value: "video", label: "Video" },
  { value: "audio", label: "Audio" },
  { value: "text", label: "Text" },
  { value: "pdf", label: "PDF" },
  { value: "archive", label: "Archives" },
  { value: "other", label: "Other" },
];

export const SORT_OPTIONS: {
  value: "created_at" | "size" | "filename";
  label: string;
}[] = [
  { value: "created_at", label: "Newest first" },
  { value: "size", label: "Largest first" },
  { value: "filename", label: "Name A to Z" },
];

/** Human label for a class, used by the filter chip. */
export function mimeClassLabel(cls: MimeClass): string {
  return MIME_FILTERS.find((f) => f.value === cls)?.label ?? "Other";
}

/**
 * The countdown shown next to a pending orphan.
 *
 * Deliberately coarse: the sweeper runs hourly, so minute-level precision
 * would be a lie. Zero (or less) means the file is already past the grace
 * window and goes on the next pass.
 */
export function formatSweepCountdown(seconds: number): string {
  if (seconds <= 0) return "swept on the next pass";
  const hours = Math.floor(seconds / 3600);
  if (hours >= 24) {
    const days = Math.floor(hours / 24);
    return `swept in ${days} day${days === 1 ? "" : "s"}`;
  }
  if (hours >= 1) return `swept in ${hours}h`;
  const minutes = Math.max(1, Math.floor(seconds / 60));
  return `swept in ${minutes} min`;
}

/**
 * The inline confirm sentence. States the blast radius, because deleting a
 * file that three issues embed breaks all three, and the row only shows the
 * chips for one project.
 */
export function deleteConfirmMessage(referenceCount: number): string {
  if (referenceCount === 0) {
    return "Removes the file. It has no references.";
  }
  return `Removes the file and its ${referenceCount} reference${
    referenceCount === 1 ? "" : "s"
  }.`;
}

/**
 * Client-side mirror of the server's delete gate (uploader, a project
 * maintainer, or an admin). This only hides a button; the server is still the
 * boundary, and it answers 403 either way.
 *
 * Fails open when the viewer is unknown (`viewerId === null`, i.e. the `me()`
 * probe hasn't resolved or failed): showing a button that might 403 beats
 * hiding one that would have worked, matching how projectRole.svelte.ts
 * treats an unresolved role.
 */
export function canDeleteAttachment(input: {
  uploaderId: number | null;
  viewerId: number | null;
  isAdmin: boolean;
  canEdit: boolean;
}): boolean {
  if (input.isAdmin || input.canEdit) return true;
  if (input.viewerId === null) return true;
  return input.uploaderId !== null && input.uploaderId === input.viewerId;
}

/**
 * The hash route a linked-entity chip navigates to, or null when the link
 * can't be resolved to a page in this UI (a workspace page has no project
 * route, and a comment on one inherits that).
 */
export function entityHref(
  projectIdentifier: string,
  entity: LinkedEntity,
): string | null {
  if (entity.page_id != null) {
    return `/${projectIdentifier}/pages/${entity.page_id}`;
  }
  // Without its id, a page has no route.
  const target = entity.identifier ?? entity.parent_identifier;
  if (target && entity.entity_type !== "page") {
    return `/${projectIdentifier}/issues/${target}`;
  }
  return null;
}

/** Chip label: the identifier, with a marker when the reference is a comment
 *  rather than the entity body. */
export function entityChipLabel(entity: LinkedEntity): string {
  const base = entity.identifier ?? entity.parent_identifier;
  if (!base) return entity.entity_type === "comment" ? "Comment" : "unlinked";
  return entity.entity_type === "comment" ? `${base} (comment)` : base;
}

/** Where a file's source link goes: the comment itself when a comment uses
 *  the file, otherwise the issue or page. */
export function sourceHref(projectIdentifier: string, entity: LinkedEntity): string | null {
  const route = entityHref(projectIdentifier, entity);
  if (!route) return null;
  return `#${entity.entity_type === "comment" ? routeWithCommentTarget(route, `comment-${entity.entity_id}`) : route}`;
}

/** The same link for a use in whichever project it is in. */
export function usedInHref(entity: LinkedEntity): string | null {
  const identifier = entity.identifier ?? entity.parent_identifier;
  return identifier ? sourceHref(identifier.split("-")[0], entity) : null;
}

/** Largest original a row may load as its own preview. */
const SMALL_ORIGINAL_BYTES = 128 * 1024;

/**
 * Which picture a row shows, or null for the type icon.
 *
 * The server makes no thumbnail for an image that already fits a thumbnail's
 * box, so such an original stands in for it while its bytes are small too (a
 * short animation can be megabytes at 200 px). Uploads from before dimensions
 * were recorded get their thumbnail made on request.
 */
export function rowPreview(
  file: Pick<ProjectAttachment, "mime" | "size_bytes" | "width" | "height" | "has_thumbnail">,
): "thumbnail" | "original" | null {
  if (!/^image\/(png|jpeg|gif|webp)$/.test(file.mime)) return null;
  if (file.has_thumbnail || file.width === null || file.height === null) return "thumbnail";
  return file.size_bytes <= SMALL_ORIGINAL_BYTES ? "original" : null;
}

export interface FileQuery {
  search: string;
  mime: MimeClass | null;
  uploader: string;
  sort: "created_at" | "size" | "filename";
}

const CLASS_NOUN: Record<MimeClass, string> = {
  image: "images",
  video: "videos",
  audio: "audio files",
  text: "text files",
  pdf: "PDFs",
  archive: "archives",
  other: "other files",
};

/** Whether a query leaves any file out. Sorting does not. */
export function isNarrowed(query: FileQuery): boolean {
  return !!(query.search || query.mime || query.uploader);
}

/** Names what found nothing, and the way back. */
export function emptyResult(query: FileQuery): { title: string; clear: string } {
  const filtered = !!(query.mime || query.uploader);
  const noun = query.mime ? CLASS_NOUN[query.mime] : "files";
  const from = query.uploader ? ` from ${query.uploader}` : "";
  return {
    title: query.search ? `No ${noun}${from} match "${query.search}"` : `No ${noun}${from}`,
    clear: query.search && filtered ? "Clear search and filters" : query.search ? "Clear search" : "Clear filters",
  };
}
