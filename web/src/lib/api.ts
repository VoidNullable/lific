import type { ChangesPage, IndexSnapshot } from "./sync/types";
import { clearReadModelAccount, invalidateReadModelAccount, readModelAccount, readModelAccountRevision, readModelScope, reconcileReadModelProjects, setReadModelAccount } from "./sync/account";
import { clearPrivateSnapshots, pruneProjectSnapshots, removeScopeSnapshots } from "./sync/persistence";
import { normalizeParentAttachments } from "./attachments/fileIndex";
import { iconsIn, loadIcons } from "./projectIcons";
import { whileBusy } from "./parts/quiet";

const BASE = "/api";

export interface AuthUser {
  id: number;
  username: string;
  email: string;
  display_name: string;
  is_admin: boolean;
}

/** What signing in returns. The session itself is the HttpOnly `lific_token`
 *  cookie the same response sets; page script never sees it. */
export interface AuthResponse {
  user: AuthUser;
  expires_at: string;
}

export interface ApiError {
  error: string;
}

export type RequestResult<T> =
  | { ok: true; data: T }
  | { ok: false; error: string; status: number | null };

/** A successful response's headers, for the few endpoints whose answer is not
 *  entirely in the body (comment paging, LIF-421). */
export type HeadedResult<T> =
  | { ok: true; data: T; headers: Headers }
  | { ok: false; error: string; status: number | null };

function requestWithHeaders<T>(path: string, options: RequestInit = {}): Promise<HeadedResult<T>> {
  return whileBusy(send<T>(path, options));
}

async function send<T>(path: string, options: RequestInit): Promise<HeadedResult<T>> {
  // The session cookie the browser attaches on its own authenticates the
  // request; page script holds no credential.
  const headers: Record<string, string> = {
    "Content-Type": "application/json",
    ...(options.headers as Record<string, string>),
  };

  try {
    const res = await fetch(`${BASE}${path}`, { ...options, headers });
    let body;
    try {
      body = await res.json();
    } catch (error) {
      // The authentication layer answers 401 in plain text. Keep the status,
      // so a caller can tell "signed out" from "couldn't reach the server".
      if (!res.ok) return { ok: false, error: `HTTP ${res.status}`, status: res.status };
      throw error;
    }

    if (!res.ok) {
      return { ok: false, error: body.error || `HTTP ${res.status}`, status: res.status };
    }

    // Modules and features draw with their icon, not a moment before it. A
    // whole project list is left to whoever shows it: most of its icons are
    // behind a menu.
    if (path !== "/projects") {
      const icons = iconsIn(body);
      if (icons.length > 0) await loadIcons(icons);
    }

    return { ok: true, data: body as T, headers: res.headers };
  } catch (e) {
    return {
      ok: false,
      error: "Couldn't reach the server. Check your connection and try again.",
      status: null,
    };
  }
}

export async function request<T>(
  path: string,
  options: RequestInit = {}
): Promise<RequestResult<T>> {
  const res = await requestWithHeaders<T>(path, options);
  return res.ok ? { ok: true, data: res.data } : res;
}

export async function download(path: string, filename?: string) {
  const res = await fetch(`${BASE}${path}`);
  if (!res.ok) {
    let error = `HTTP ${res.status}`;
    try {
      const body = await res.json();
      error = body.error || error;
    } catch {
      // Ignore parse failure and keep status-based message.
    }
    return { ok: false as const, error };
  }

  const blob = await res.blob();
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download =
    filename ||
    res.headers
      .get("content-disposition")
      ?.match(/filename="([^"]+)"/)?.[1] ||
    "download";
  document.body.appendChild(a);
  a.click();
  a.remove();
  URL.revokeObjectURL(url);
  return { ok: true as const };
}

export interface ArchiveCapabilities {
  can_import: boolean;
  max_upload_bytes: number;
  max_expanded_bytes: number;
  max_metadata_bytes: number;
  max_blob_bytes: number;
  /** Combined blob bytes. Not derivable from the others. */
  max_blob_total_bytes: number;
  max_rows: number;
  max_blobs: number;
}

export interface ArchiveImportResult {
  project: { id: number; identifier: string; is_public: false };
  report: {
    project: string;
    rows: Record<string, number>;
    blobs: number;
    external_references: string[];
    external_reference_count: number;
  };
}

export const getArchiveCapabilities = () => request<ArchiveCapabilities>("/project-archives");

export async function downloadProjectArchive(identifier: string, signal: AbortSignal) {
  try {
    const response = await fetch(`${BASE}/project-archives/${encodeURIComponent(identifier)}`, {
      signal, cache: "no-store",
    });
    if (!response.ok) {
      const body = await response.json();
      return { ok: false as const, error: body.error || `HTTP ${response.status}` };
    }
    return { ok: true as const, blob: await response.blob(), filename: `${identifier}.lific.tar.gz` };
  } catch {
    return { ok: false as const, error: "The archive download stopped. Check your connection and download it again." };
  }
}

export function saveArchiveDownload(blob: Blob, filename: string) {
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement("a");
  anchor.href = url; anchor.download = filename;
  document.body.appendChild(anchor);
  anchor.click(); anchor.remove();
  URL.revokeObjectURL(url);
}

export const ARCHIVE_UNKNOWN = "The import may have completed. Check the project list before uploading this archive again.";

// No retry or cancellation: a disconnected request can still commit.
export function importProjectArchive(
  file: File,
  onProgress: (percent: number | null) => void,
  onProcessing: () => void,
): Promise<RequestResult<ArchiveImportResult>> {
  return new Promise((resolve) => {
    const xhr = new XMLHttpRequest();
    xhr.open("POST", `${BASE}/project-archives`);
    xhr.upload.onprogress = (event) => onProgress(event.lengthComputable
      ? Math.min(100, Math.round(event.loaded / event.total * 100)) : null);
    xhr.upload.onload = onProcessing;
    const unknown = () => resolve({ ok: false, error: ARCHIVE_UNKNOWN, status: null });
    xhr.onerror = unknown;
    xhr.ontimeout = unknown;
    xhr.onabort = unknown;
    xhr.onload = () => {
      try {
        const body = JSON.parse(xhr.responseText);
        if (xhr.status === 201 && body.project && body.report) {
          resolve({ ok: true, data: body });
        } else if (xhr.status >= 400 && xhr.status < 500 && typeof body.error === "string") {
          resolve({ ok: false, error: body.error, status: xhr.status });
        } else unknown();
      } catch { unknown(); }
    };
    const form = new FormData();
    form.append("archive", file, file.name);
    try { xhr.send(form); } catch { unknown(); }
  });
}

/** Public, unauthenticated instance metadata the auth screen reads before
 *  anyone has a session. Drives whether signup is open and whether this is a
 *  brand-new instance vs one you are joining. Never includes user data, and
 *  `has_users` never implies the new account is an admin (admin is CLI-only). */
export interface InstanceInfo {
  allow_signup: boolean;
  has_users: boolean;
  /** Human name for the instance, or null (fall back to host). */
  instance_name: string | null;
  /** Short admin message to show on the auth screen, or null. */
  login_message: string | null;
  /** LIF-215: single-user mode — the web app should auto-sign-in as the admin
   *  instead of showing the login form. */
  web_auto_login: boolean;
}

export async function getInstance() {
  return request<InstanceInfo>("/instance");
}

/** Full, admin-only instance settings (LIF-210). */
export interface InstanceSettings {
  allow_signup: boolean;
  instance_name: string | null;
  signup_email_domains: string[];
  session_lifetime_days: number;
  login_message: string | null;
  web_auto_login: boolean;
}

export interface InstanceSettingsPatch {
  allow_signup?: boolean;
  /** "" clears (falls back to host). */
  instance_name?: string;
  signup_email_domains?: string[];
  session_lifetime_days?: number;
  /** "" clears. */
  login_message?: string;
  web_auto_login?: boolean;
}

export async function getInstanceSettings() {
  return request<InstanceSettings>("/instance/settings");
}

export async function updateInstanceSettings(patch: InstanceSettingsPatch) {
  return request<InstanceSettings>("/instance/settings", {
    method: "PATCH",
    body: JSON.stringify(patch),
  });
}

export async function signup(
  username: string,
  email: string,
  password: string
) {
  const result = await request<AuthResponse>("/auth/signup", {
    method: "POST",
    body: JSON.stringify({ username, email, password }),
  });
  if (result.ok) await confirmNewSession();
  return result;
}

export async function login(identity: string, password: string) {
  const result = await request<AuthResponse>("/auth/login", {
    method: "POST",
    body: JSON.stringify({ identity, password }),
  });
  if (result.ok) await confirmNewSession();
  return result;
}

/** Single-user mode (LIF-215): mint an admin session without a password when
 *  the instance has `web_auto_login` enabled. Returns 403 when it's off.
 *
 *  Only the sign-in screen should use this. It mints a session for *the
 *  instance's first admin*, which on a multi-admin instance is not necessarily
 *  whoever is already using the tab. To freshen an existing session, use
 *  `refreshSession`, whose entire contract is "same user". */
export async function autoLogin() {
  const result = await request<AuthResponse>("/auth/auto-login", { method: "POST" });
  if (result.ok) await confirmNewSession();
  return result;
}

/** Swap this browser's session for a fresh one, for the same account.
 *
 *  This is how the recent-authentication rule on granting actions is satisfied
 *  from a tab that has been open a while. Unlike `login` (which signs in as
 *  whoever the credentials name) and `autoLogin` (which signs in as the first
 *  admin), this can only ever return a session for the account already signed
 *  in here, and the server sets no cookie until it has established that.
 *
 *  `password` is required on a password instance and may be omitted on a
 *  passwordless one. A failure changes nothing: the current session keeps
 *  working. */
export async function refreshSession(password?: string) {
  return request<AuthResponse>("/auth/me/refresh", {
    method: "POST",
    body: JSON.stringify(password === undefined ? {} : { password }),
  });
}

/** End this browser's session. The tab is marked signed out only once the
 *  server confirms it, or answers 401 because there was no session left to
 *  end. Any other failure leaves the HttpOnly cookie valid, so the tab stays
 *  signed in and the caller shows the error. */
export async function logout(): Promise<RequestResult<{ logged_out: boolean }>> {
  const result = await request<{ logged_out: boolean }>("/auth/logout", { method: "POST" });
  if (result.ok || result.status === 401) {
    await clearSession();
    return { ok: true, data: { logged_out: true } };
  }
  return result;
}

export async function me() {
  return readSession(readModelAccount(), false);
}

// LIF-190: account settings.
export async function updateProfile(input: { display_name?: string; email?: string }) {
  return request<AuthUser>("/auth/me", {
    method: "PATCH",
    body: JSON.stringify(input),
  });
}

export interface ChangePasswordResponse {
  ok: boolean;
  expires_at: string;
}

/** Change the password.
 *
 *  A password change is a full account lockdown on the server: every session,
 *  API key, OAuth session and connected tool belonging to this account is
 *  revoked, including the session that made this very request. The server
 *  mints exactly one replacement and sets it as this browser's cookie, so the
 *  person who just typed their password stays signed in. The session changed,
 *  so in-flight work keyed to the old one is told. */
export async function changePassword(input: { current_password: string; new_password: string }) {
  const result = await request<ChangePasswordResponse>("/auth/me/password", {
    method: "POST",
    body: JSON.stringify(input),
  });
  if (result.ok) {
    saveSession();
  }
  return result;
}

/** Sign out everywhere and revoke access: every session, API key, OAuth
 *  session and connected tool for this account, with no replacement.
 *
 *  The tab is marked signed out only when the server confirms it. Doing so on
 *  a failed request (a network drop, a 500) would log the tab out of a session
 *  that is still perfectly valid. */
export async function revokeAllSessions() {
  const result = await request<{ revoked: boolean }>("/auth/me/sessions", { method: "DELETE" });
  if (result.ok) {
    await clearSession();
  }
  return result;
}

// ── Session state ────────────────────────────────────────────
//
// The session is the HttpOnly `lific_token` cookie the server sets when you
// sign in, and no script on the page can read it, so a cross-site script
// cannot walk off with it. What the app keeps is only whether this tab is
// signed in, learned from `/api/auth/me` at startup, and a counter that moves
// on every change so work started under one session can tell it has ended.

const sessionListeners = new Set<() => void>();
let signedIn = false;
/** False between another tab's notice that the session changed and this
 *  tab's own `/api/auth/me` answer. */
let sessionKnown = true;
let sessionGeneration = 0;

// Before 3.0 the token itself lived in localStorage. Drop any copy left over
// from an older version so it stops being readable.
try {
  globalThis.localStorage?.removeItem("lific_token");
} catch {
  // Storage can be unavailable (private mode); nothing was stored there then.
}

const SESSION_CHANNEL = "lific:session";
const sessionChannel: BroadcastChannel | null =
  typeof BroadcastChannel === "undefined" ? null : new BroadcastChannel(SESSION_CHANNEL);

function notifySession() {
  for (const listener of sessionListeners) listener();
}

function setSession(next: boolean, broadcast: boolean) {
  signedIn = next;
  sessionKnown = true;
  sessionGeneration += 1;
  if (broadcast) sessionChannel?.postMessage("changed");
  notifySession();
}

// The cookie is shared by every tab, so a sign-in or sign-out in one changes
// it for all of them. A message only says that something changed, never what:
// this tab forgets which account it is on and asks the server, which is the
// only authority on what the cookie now holds.
sessionChannel?.addEventListener("message", () => {
  const previousAccount = readModelAccount();
  sessionKnown = false;
  sessionGeneration += 1;
  const cleared = invalidateReadModelAccount();
  notifySession();
  void cleared.then(() => probeSession(previousAccount));
});

async function confirmNewSession(): Promise<void> {
  const previousAccount = readModelAccount();
  sessionKnown = false;
  sessionGeneration += 1;
  const cleared = invalidateReadModelAccount();
  notifySession();
  await cleared;
  await readSession(previousAccount, false);
}

/** Mark this tab signed in, after a response that set the session cookie. */
export function saveSession() {
  if (readModelAccount() === null) setReadModelAccount(undefined);
  setSession(true, true);
}

/** Mark this tab signed out. The cookie itself is cleared by the server
 *  (`logout`, `revokeAllSessions`); this only stops the app acting signed in. */
export function clearSession() {
  const cleared = clearReadModelAccount();
  setSession(false, true);
  return cleared;
}

export function onSessionChange(listener: () => void) {
  sessionListeners.add(listener);
  window.addEventListener("lific:session-change", listener);
  return () => {
    sessionListeners.delete(listener);
    window.removeEventListener("lific:session-change", listener);
  };
}

export function hasSession(): boolean {
  return signedIn;
}

/** An opaque name for the current session, or null when signed out or while
 *  another tab's change is being confirmed. It changes on every sign-in,
 *  sign-out and session swap, so code that started work under one session can
 *  compare it afterwards and drop a stale answer. */
export function sessionKey(): string | null {
  return signedIn && sessionKnown ? `session:${sessionGeneration}` : null;
}

/** Learn whether the browser's cookie is a live session. A 401 means signed
 *  out. Any other failure (the server unreachable) is no evidence either way:
 *  the tab keeps what it last knew, and a later probe or request corrects it. */
export async function probeSession(previousAccount = readModelAccount()): Promise<RequestResult<AuthUser>> {
  return readSession(previousAccount, true);
}

async function readSession(
  previousAccount: number | null | undefined,
  publishSession: boolean,
): Promise<RequestResult<AuthUser>> {
  const started = sessionGeneration;
  const accountRevision = readModelAccountRevision();
  const account = readModelAccount();
  const result = await request<AuthUser>("/auth/me");
  // A sign-in, sign-out or cross-tab notice that landed while the probe was
  // out is newer than its answer.
  if (started !== sessionGeneration || accountRevision !== readModelAccountRevision()) return result;
  if (result.ok) {
    if (typeof previousAccount === "number" && previousAccount !== result.data.id) {
      setReadModelAccount(undefined);
      const clearingRevision = readModelAccountRevision();
      await removeScopeSnapshots(`private:${previousAccount}:`);
      if (started !== sessionGeneration || clearingRevision !== readModelAccountRevision()) return result;
    }
    setReadModelAccount(result.data.id);
    if ((publishSession || (account !== undefined && account !== result.data.id)) &&
        (!signedIn || !sessionKnown || account !== result.data.id)) setSession(true, false);
  } else if (result.status === 401) {
    setReadModelAccount(null);
    if ((publishSession || (account !== undefined && account !== null)) &&
        (signedIn || !sessionKnown || account !== null)) setSession(false, false);
    await clearPrivateSnapshots();
  } else if (publishSession && !sessionKnown) {
    setSession(signedIn, false);
  }
  return result;
}

// ── API Key management ──────────────────────────────────────

export interface ApiKey {
  id: number;
  name: string;
  created_at: string;
  expires_at: string | null;
  revoked: boolean;
}

export interface CreateKeyResponse {
  name: string;
  key: string;
}

export async function listKeys() {
  return request<ApiKey[]>("/auth/keys");
}

export async function createKey(name: string) {
  return request<CreateKeyResponse>("/auth/keys", {
    method: "POST",
    body: JSON.stringify({ name }),
  });
}

export async function revokeKey(id: number) {
  return request<{ revoked: boolean }>(`/auth/keys/${id}`, {
    method: "DELETE",
  });
}

// ── Bot (connected tool) management ─────────────────────────

export interface Bot {
  id: number;
  username: string;
  display_name: string;
  owner_id: number | null;
  created_at: string;
  connected: boolean;
  tool_id: string | null;
  /** When its newest live API key was issued. Absent from older servers. */
  key_created_at?: string | null;
  /** Whether a live OAuth token connects it. */
  oauth?: boolean;
  /** Its latest write or MCP read, UTC without a zone. */
  last_active?: string | null;
  /** Writes it has made. */
  changes?: number;
  /** Comments it wrote; deleting the account deletes them. */
  comments?: number;
}

export interface CreateBotResponse {
  bot: { id: number; username: string; display_name: string };
  key: string;
  tool: string;
}

export async function listBots(ownerId?: number) {
  return request<Bot[]>(ownerId == null ? "/auth/bots" : `/auth/bots?owner_id=${ownerId}`);
}

export async function createBot(tool: string, display_name?: string) {
  return request<CreateBotResponse>("/auth/bots", {
    method: "POST",
    body: JSON.stringify({ tool, display_name }),
  });
}

export async function renameBot(id: number, display_name: string) {
  return request<{ id: number; username: string; display_name: string }>(`/auth/bots/${id}`, {
    method: "PATCH",
    body: JSON.stringify({ display_name }),
  });
}

export async function disconnectBot(id: number) {
  return request<{ disconnected: boolean }>(`/auth/bots/${id}/disconnect`, {
    method: "POST",
  });
}

export async function deleteBot(id: number) {
  return request<{ deleted: boolean }>(`/auth/bots/${id}`, {
    method: "DELETE",
  });
}

// ── Users ───────────────────────────────────────────────────

export interface UserSummary {
  id: number;
  username: string;
  display_name: string;
  is_admin: boolean;
  /** LIF-214: false once an admin has deactivated the account. Deactivated
   *  people stay in this list so an admin can restore them, so anywhere the
   *  list is used to pick someone to hand work to, filter on this. */
  is_active: boolean;
  created_at: string;
}

export async function listUsers() {
  return request<UserSummary[]>("/users");
}

// ── Instance member management (LIF-214) ────────────────────
//
// The instance-admin axis: who administers this Lific instance, and whose
// account still works. Admin-only server-side; the guard rails (never strand
// the instance without an admin, never target a bot identity) are enforced
// there too, so a rejected action comes back as a 409/400 with a message
// worth showing.

export async function createUser(input: {
  username: string;
  password: string;
  email?: string;
  display_name?: string;
  is_admin?: boolean;
}) {
  return request<UserSummary>("/users", {
    method: "POST",
    body: JSON.stringify(input),
  });
}

export async function promoteUser(id: number) {
  return request<UserSummary>(`/users/${id}/promote`, { method: "POST" });
}

export async function demoteUser(id: number) {
  return request<UserSummary>(`/users/${id}/demote`, { method: "POST" });
}

export async function deactivateUser(id: number) {
  return request<UserSummary>(`/users/${id}/deactivate`, { method: "POST" });
}

export async function reactivateUser(id: number) {
  return request<UserSummary>(`/users/${id}/reactivate`, { method: "POST" });
}

// ── Project members (LIF-199 / LIF-200) ─────────────────────
//
// Project-scoped roles: viewer < maintainer < lead. See LIF-DOC-7 for the
// authorization design. `GET` is visible to any project member; writes are
// lead-only (or instance admin).

export type ProjectRole = "viewer" | "maintainer" | "lead";

export interface ProjectMember {
  project_id: number;
  user_id: number;
  role: ProjectRole;
  created_at: string;
  username: string;
  display_name: string;
}

export async function listProjectMembers(projectId: number) {
  return request<ProjectMember[]>(`/projects/${projectId}/members`);
}

export async function addProjectMember(
  projectId: number,
  input: { user_id: number; role?: ProjectRole },
) {
  return request<ProjectMember>(`/projects/${projectId}/members`, {
    method: "POST",
    body: JSON.stringify(input),
  });
}

export async function changeProjectMemberRole(
  projectId: number,
  userId: number,
  role: ProjectRole,
) {
  return request<ProjectMember>(`/projects/${projectId}/members/${userId}`, {
    method: "PATCH",
    body: JSON.stringify({ role }),
  });
}

export async function removeProjectMember(projectId: number, userId: number) {
  return request<{ deleted: boolean }>(`/projects/${projectId}/members/${userId}`, {
    method: "DELETE",
  });
}

// ── My effective role (LIF-234) ─────────────────────────────
//
// The caller's own role on one project, plus whether they're a workspace
// admin. Drives role-aware UI affordances
// (`lib/projectRole.svelte.ts`) — one Viewer-gated call per project switch,
// so a plain viewer can learn what to hide/disable without reading the full
// roster or the admin-only instance settings. `role` is null for a
// non-member admin (who is gated by `is_admin` instead).

export interface MyProjectRole {
  role: ProjectRole | null;
  /** Workspace admin — bypasses all gating, UI stays fully interactive. */
  is_admin: boolean;
}

export async function getMyProjectRole(projectId: number) {
  return request<MyProjectRole>(`/projects/${projectId}/my-role`);
}

// ── @mention candidates (LIF-263) ───────────────────────────
//
// The users a comment composer may `@`-mention in this project: its members
// and the instance admins, never a bot. The server never returns anyone who
// can't see the project.

export interface MentionCandidate {
  user_id: number;
  username: string;
  display_name: string;
}

export async function listMentionCandidates(projectId: number) {
  return request<MentionCandidate[]>(`/projects/${projectId}/mention-candidates`);
}

// ── Projects ────────────────────────────────────────────────

export interface Project {
  id: number;
  name: string;
  identifier: string;
  description: string;
  emoji: string | null;
  lead_user_id: number | null;
  // LIF-233: sidebar ordering rank (server-assigned, 0..N).
  sort_order: number;
  created_at: string;
  updated_at: string;
  /** LIF-465: whether anyone can read this project at its normal links
   *  without an account (LIF-583). Default false. */
  is_public: boolean;
}

export async function listProjects() {
  const scope = readModelScope();
  const revision = readModelAccountRevision();
  const result = await request<Project[]>("/projects");
  if (result.ok && scope === readModelScope() && revision === readModelAccountRevision()) {
    const ids = result.data.map(project => project.id);
    reconcileReadModelProjects(scope, ids);
    await pruneProjectSnapshots(scope, ids);
  }
  return result;
}

// LIF-233: persist sidebar order. Send the full id list top-to-bottom; the
// server reindexes sort_order to match. Returns the reordered project list.
export async function reorderProjects(ids: number[]) {
  return request<Project[]>("/projects/reorder", {
    method: "PUT",
    body: JSON.stringify({ ids }),
  });
}

export async function getProject(id: number) {
  return request<Project>(`/projects/${id}`);
}

export interface CreateProjectInput {
  name: string;
  identifier: string;
  description?: string;
  emoji?: string;
  lead_user_id?: number;
  /** LIF-524: the template the project's conventions page starts from.
   *  The server defaults to `"empty"`. */
  conventions?: ConventionTemplateKey;
}

export async function createProject(input: CreateProjectInput) {
  return request<Project>("/projects", {
    method: "POST",
    body: JSON.stringify(input),
  });
}

export interface UpdateProjectInput {
  name?: string;
  identifier?: string;
  description?: string;
  // LIF-103: nullable so clients can explicitly clear (PATCH semantics).
  // Omit key = "don't change", null = "set to NULL".
  emoji?: string | null;
  lead_user_id?: number | null;
  /** LIF-465: publish or unpublish the anonymous issue view. Omit the key to
   *  leave publication alone. Sending `false` from a form that only meant to
   *  rename the project would take a published project down. */
  is_public?: boolean;
}

export async function updateProject(id: number, input: UpdateProjectInput) {
  return request<Project>(`/projects/${id}`, {
    method: "PUT",
    body: JSON.stringify(input),
  });
}

export async function deleteProject(id: number) {
  return request<{ deleted: boolean }>(`/projects/${id}`, {
    method: "DELETE",
  });
}

/** A project moved out of the instance into one compressed file in the data
 *  directory. Unarchiving brings it back. */
export interface ArchivedProject {
  id: number;
  identifier: string;
  name: string;
  description: string;
  emoji: string | null;
  file_name: string;
  size_bytes: number;
  issue_count: number;
  page_count: number;
  archived_at: string;
  archived_by: number | null;
  archived_by_name: string | null;
  /** Published when archived. Unarchiving always brings it back private. */
  was_public: boolean;
  /** False when the file is gone from disk; such an entry cannot be unarchived. */
  file_present: boolean;
}

export interface UnarchivedProject {
  project_id: number;
  identifier: string;
  was_public: boolean;
}

export async function archiveProject(id: number) {
  return request<ArchivedProject>(`/projects/${id}/archive`, { method: "POST" });
}

export async function listArchivedProjects() {
  return request<ArchivedProject[]>("/archived-projects");
}

export async function unarchiveProject(id: number) {
  return request<UnarchivedProject>(`/archived-projects/${id}/unarchive`, { method: "POST" });
}

/** One entry in the sidebar tree. */
export type SidebarItem = { kind: "folder" | "project"; id: number };

/** A user's sidebar folder (a "project group" on the wire). `items` holds its
 *  subfolders and projects in sidebar order; `project_ids` just the projects.
 *  Both carry only projects the caller can see: the server drops memberships
 *  pointing at projects whose access was revoked, so a folder never renders
 *  an entry that 403s on click. */
export interface ProjectGroup {
  id: number;
  user_id: number;
  name: string;
  parent_id: number | null;
  /** 1 for a top-level folder. */
  depth: number;
  sort_order: number;
  project_ids: number[];
  items: SidebarItem[];
  created_at: string;
  updated_at: string;
}

/** The whole sidebar tree: the top level in order, and every folder
 *  depth-first. */
export interface SidebarLayout {
  root: SidebarItem[];
  groups: ProjectGroup[];
  max_depth: number;
  /** null follows sidebar order, [] keeps the dock empty. Older servers omit this. */
  dock_pins?: number[] | null;
}

export type DockPinChange = { project_id: number; pinned: boolean } | { import_ids: number[] };

/** Put `item` inside `parent_id` (null: the top level), directly before
 *  `before`, or last when `before` is null. */
export interface SidebarMove {
  item: SidebarItem;
  parent_id: number | null;
  before: SidebarItem | null;
}

export async function getSidebarLayout() {
  return request<SidebarLayout>("/project-groups/layout");
}

export async function updateDockPins(account: number, change: DockPinChange) {
  // Two ports on one host share a login cookie but have separate storage
  // and session broadcasts. An old tab must not import into a new login.
  return request<{ dock_pins: number[] }>("/project-groups/dock-pins", {
    method: "PUT",
    headers: { "X-Lific-Expected-User": String(account) },
    body: JSON.stringify(change),
  });
}

export async function moveSidebarItem(move: SidebarMove) {
  return request<SidebarLayout>("/project-groups/move", {
    method: "PUT",
    body: JSON.stringify(move),
  });
}

export async function listProjectGroups() {
  return request<ProjectGroup[]>("/project-groups");
}

export async function reorderProjectGroups(ids: number[]) {
  return request<ProjectGroup[]>("/project-groups/reorder", {
    method: "PUT",
    body: JSON.stringify({ ids }),
  });
}

/** Create a folder in `parentId` (null: the top level). With `contains`,
 *  that project or folder moves into it in the same write. */
export async function createProjectGroup(
  name: string,
  parentId: number | null = null,
  contains: SidebarItem | null = null,
) {
  return request<ProjectGroup>("/project-groups", {
    method: "POST",
    body: JSON.stringify({ name, parent_id: parentId, contains }),
  });
}

export async function renameProjectGroup(id: number, name: string) {
  return request<ProjectGroup>(`/project-groups/${id}`, {
    method: "PATCH",
    body: JSON.stringify({ name }),
  });
}

export async function deleteProjectGroup(id: number) {
  return request<{ deleted: boolean }>(`/project-groups/${id}`, {
    method: "DELETE",
  });
}

/** Move a project into a group, or out of every group with `groupId: null`. */
export async function assignProjectGroup(projectId: number, groupId: number | null) {
  return request<{ ok: boolean }>("/project-groups/assign", {
    method: "PUT",
    body: JSON.stringify({ project_id: projectId, group_id: groupId }),
  });
}

export async function downloadProjectExport(identifier: string) {
  return download(`/export/projects/${identifier}`);
}

// ── Import (LIF-264) ────────────────────────────────────────

export interface GithubImportRequest {
  repo: string;
  token?: string;
  state?: "open" | "closed" | "all";
  map_open?: string;
  map_closed?: string;
  dry_run: boolean;
}

export interface ImportSummary {
  dry_run: boolean;
  issues_created: number;
  issues_skipped_existing: number;
  comments_created: number;
  labels_created: number;
  comments_planned: number;
  labels_planned: number;
  skipped_non_issues: number;
  skipped_assignees: number;
  skipped_other: number;
}

export async function importGithub(projectId: number, input: GithubImportRequest) {
  return request<ImportSummary>(`/projects/${projectId}/import/github`, {
    method: "POST",
    body: JSON.stringify(input),
  });
}

// ── Issues ──────────────────────────────────────────────────

export interface Issue {
  id: number;
  project_id: number;
  sequence: number;
  identifier: string;
  title: string;
  description: string;
  status: string;
  priority: string;
  module_id: number | null;
  sort_order: number;
  start_date: string | null;
  target_date: string | null;
  created_at: string;
  updated_at: string;
  labels: string[];
  blocks?: string[];
  blocked_by?: string[];
  /** An unfinished blocker is missing from `blocked_by` because the reader
   *  can't open its project. Absent when there is none. */
  hidden_blocker?: boolean;
  relates_to?: string[];
  duplicates?: string[];
  duplicated_by?: string[];
  /** LIF-484: user and date blockers. Absent when the issue has none. */
  waits?: IssueWait[];
  /** LIF-147: true when a person must do this issue: anyone (no
   *  `assignees`) or the named people in `assignees`. False means
   *  unassigned, so any agent may work it. */
  needs_human?: boolean;
  /** LIF-147: the named people. Absent for unassigned issues and for
   *  issues marked for any person. Always human accounts. */
  assignees?: IssueAssignee[];
  /** LIF-525: the live claim, when a worker holds the issue right now.
   *  Absent otherwise, including once a claim has expired. */
  claim?: IssueClaim;
  /** LIF-436: instance-wide write sequence; send back as `expected_seq`. */
  seq?: number;
}

/** LIF-525: a worker's time-limited hold on an issue. Timestamps are UTC
 *  `YYYY-MM-DD HH:MM:SS`. */
export interface IssueClaim {
  user_id: number;
  username: string;
  display_name?: string | null;
  /** The owner's username when an agent holds it, for display. */
  owner_username?: string | null;
  /** The session holding it. Absent when the whole account holds it. */
  worker?: string;
  /** When this holder first claimed it; re-claims keep it. */
  claimed_at: string;
  /** Each re-claim moves it. */
  expires_at: string;
}

// ── Assignment (LIF-147) ───────────────────────────────────
//
// Three states: unassigned (`needs_human` false), any person (`needs_human`
// true, no `assignees`), or named people. A write sends `assignees` as a
// whole replacement: `[]`, `["human"]`, or usernames.

export interface IssueAssignee {
  user_id: number;
  username: string;
  display_name?: string;
}

/** `GET /api/issues/attention` (LIF-506): open issues waiting on the caller
 *  across every project they can see, by priority and then newest activity,
 *  at most 50 per group. An issue can be in `waiting` and in one of the other two. */
export interface Attention {
  /** Issues that name the caller. */
  assigned: Issue[];
  /** Issues marked for any person, naming no one. */
  human: Issue[];
  /** Issues with a user wait on the caller. */
  waiting: Issue[];
  /** With `hideBlocked`: every issue left out of `assigned` and `human`
   *  because another issue blocks it. Not capped. */
  hidden?: { assigned: HiddenIssue[]; human: HiddenIssue[] };
}

export type HiddenIssue = Pick<Issue, "id" | "updated_at">;

/** `hideBlocked` leaves out issues held by another issue, before the cap.
 *  Issues with a wait on the caller always stay. */
export async function getAttention(hideBlocked = false) {
  return request<Attention>(`/issues/attention${hideBlocked ? "?hide_blocked=true" : ""}`);
}

// ── Waits: user and date blockers (LIF-484) ────────────────
//
// A wait blocks an issue on a person (until someone clears it) or on a
// window of days. A date wait blocks before `earliest`, is due to check from
// `earliest` through `latest`, and is overdue after `latest`. `state` is the
// server's answer at read time; `lib/issues/waits.ts` recomputes it against
// today so a row held across midnight does not go stale.

export type WaitKind = "user" | "date";
export type WaitState = "holding" | "due" | "overdue";

export interface IssueWait {
  id: number;
  issue_id: number;
  kind: WaitKind;
  user_id?: number;
  username?: string;
  display_name?: string;
  /** YYYY-MM-DD, date waits only. */
  earliest?: string;
  /** YYYY-MM-DD, equal to `earliest` for a single day. */
  latest?: string;
  note: string;
  state: WaitState;
  created_at: string;
}

export type CreateWaitInput =
  | { user: string; note?: string }
  | { from: string; until?: string; note?: string };

export async function addIssueWait(issueId: number, input: CreateWaitInput) {
  return request<IssueWait>(`/issues/${issueId}/waits`, {
    method: "POST",
    body: JSON.stringify(input),
  });
}

/** `GET /api/clock`: the server's day and UTC offset (minutes east). */
export interface ServerClock {
  today: string;
  utc_offset_minutes: number;
  /** LIF-525: the server's current time in epoch milliseconds. */
  now_ms: number;
}

export async function getServerClock() {
  return request<ServerClock>("/clock");
}

export async function clearIssueWait(issueId: number, waitId: number) {
  return request<{ cleared: boolean }>(`/issues/${issueId}/waits/${waitId}`, {
    method: "DELETE",
  });
}

export interface IssueFilters {
  project_id?: number;
  status?: string;
  priority?: string;
  module_id?: number;
  label?: string;
  workable?: boolean;
  /** LIF-147: `none`, `human` (any issue a person must do), `me`, or a
   *  username. */
  assignee?: string;
  order_by?: string;
  order?: "asc" | "desc";
  limit?: number;
  offset?: number;
}

export async function listIssues(filters: IssueFilters) {
  const params = new URLSearchParams();
  for (const [k, v] of Object.entries(filters)) {
    if (v !== undefined && v !== null) params.set(k, String(v));
  }
  return request<Issue[]>(`/issues?${params}`);
}

/** The list endpoint's maximum page size. */
const ISSUE_PAGE = 500;

/** Every issue the filters match, read a page at a time. Ordering by creation
 *  keeps most edits from shuffling page boundaries; a deletion or status change
 *  during pagination is reconciled on the caller's next refresh. */
export async function listEveryIssue(filters: Omit<IssueFilters, "limit" | "offset" | "order_by" | "order">) {
  const all = new Map<number, Issue>();
  for (let offset = 0; ; offset += ISSUE_PAGE) {
    const res = await listIssues({ ...filters, order_by: "created", order: "asc", limit: ISSUE_PAGE, offset });
    if (!res.ok) return res;
    for (const issue of res.data) all.set(issue.id, issue);
    if (res.data.length < ISSUE_PAGE) return { ...res, data: [...all.values()] };
  }
}

export async function getIssue(id: number) {
  return request<Issue>(`/issues/${id}`);
}

/** Per-status issue counts for a project (LIF-161). Server-side GROUP BY —
 *  the list endpoint is limit-capped, so counting its rows undercounts. */
export interface IssueStatusCounts {
  backlog: number;
  todo: number;
  active: number;
  done: number;
  cancelled: number;
  total: number;
}

/** A project's open work. Projects with none have no row. */
export interface ProjectOpenCount {
  project_id: number;
  /** Neither done nor cancelled. */
  open: number;
  active: number;
}

export async function listProjectOpenCounts() {
  return request<ProjectOpenCount[]>("/projects/issue-counts");
}

export async function getIssueCounts(projectId: number) {
  return request<IssueStatusCounts>(`/projects/${projectId}/issue-counts`);
}

/** All statuses, including completed or archived planning records. */
export interface PlanningCounts {
  plans: number;
  modules: number;
  features: number;
  milestones: number;
}

export async function getPlanningCounts(projectId: number) {
  return request<PlanningCounts>(`/projects/${projectId}/planning-counts`);
}

export interface CreateIssueInput {
  project_id: number;
  title: string;
  description?: string;
  status?: string;
  priority?: string;
  module_id?: number;
  labels?: string[];
  /** LIF-147: `["human"]` for any person, or usernames. Omit for agents. */
  assignees?: string[];
}

export async function createIssue(input: CreateIssueInput) {
  return request<Issue>("/issues", {
    method: "POST",
    body: JSON.stringify(input),
  });
}

export async function resolveIssue(identifier: string, signal?: AbortSignal) {
  return request<Issue>(`/issues/resolve/${identifier}`, { signal });
}

export interface UpdateIssueInput {
  title?: string;
  description?: string;
  status?: string;
  priority?: string;
  module_id?: number;
  sort_order?: number;
  labels?: string[];
  /** LIF-147: replaces the assignment. `[]` = any agent, `["human"]` = any
   *  person, usernames = those people. */
  assignees?: string[];
  /** YYYY-MM-DD; an empty string clears it. */
  start_date?: string;
  /** YYYY-MM-DD; an empty string clears it. */
  target_date?: string;
  /** LIF-441: refuse the write (409) unless the issue still has this seq. */
  expected_seq?: number;
}

export async function updateIssue(id: number, input: UpdateIssueInput) {
  return request<Issue>(`/issues/${id}`, {
    method: "PUT",
    body: JSON.stringify(input),
  });
}

/** LIF-487: what `POST /issues/{id}/move` answers. The dropped fields are
 *  absent when nothing was dropped. */
export interface MovedIssue {
  issue: Issue;
  previous_identifier: string;
  previous_project_id: number;
  dropped_labels?: string[];
  dropped_module?: string;
  dropped_assignees?: string[];
}

/** LIF-488: move an issue to another project. It gets a new identifier;
 *  the old one keeps resolving. Needs maintainer on both projects. */
export async function moveIssue(id: number, input: { project_id: number; module_id?: number }) {
  return request<MovedIssue>(`/issues/${id}/move`, {
    method: "POST",
    body: JSON.stringify(input),
  });
}

export async function deleteIssue(id: number) {
  return request<{ deleted: boolean }>(`/issues/${id}`, {
    method: "DELETE",
  });
}

export async function downloadIssueExport(identifier: string) {
  return download(`/export/issues/${identifier}`);
}

// ── Relations (dependency graph — LIF-363) ──────────────────
//
// One round trip for every relation edge inside a project. The graph view
// filters to `blocks` client-side; other types ride along so a future view
// mode needs no new endpoint.

export interface ProjectRelation {
  source_id: number;
  source_identifier: string;
  target_id: number;
  target_identifier: string;
  /** blocks | relates_to | duplicate (directional: source→target). */
  relation_type: string;
}

export async function listProjectRelations(projectId: number) {
  return request<ProjectRelation[]>(`/projects/${projectId}/relations`);
}

export type RelationType = "blocks" | "relates_to" | "duplicate";

/** Create a relation between two issues (by identifier, e.g. "LIF-1").
 *  Directional for blocks/duplicate: source blocks target, source
 *  duplicates target. Maintainer-gated server-side on both projects. */
export async function linkIssues(
  source: string,
  target: string,
  relationType: RelationType,
) {
  return request<{ linked: boolean }>("/issues/link", {
    method: "POST",
    body: JSON.stringify({ source, target, relation_type: relationType }),
  });
}

/** Remove whatever relation exists between two issues (by identifier). */
export async function unlinkIssues(source: string, target: string) {
  return request<{ unlinked: boolean }>("/issues/unlink", {
    method: "POST",
    body: JSON.stringify({ source, target }),
  });
}

/** Flip an existing relation so it runs target→source instead (LIF-413).
 *  One server-side write: unlink-then-link from the client could lose the
 *  relation entirely if the second call failed. 404s when no relation runs
 *  source→target, and leaves the data untouched on any failure. */
export async function reverseRelation(source: string, target: string) {
  return request<{ reversed: boolean }>("/issues/reverse", {
    method: "POST",
    body: JSON.stringify({ source, target }),
  });
}

// ── Modules ─────────────────────────────────────────────────

export interface Module {
  id: number;
  project_id: number;
  name: string;
  description: string;
  status: string;
  /** Icon: "lucide:<Name>" or a literal emoji char. Null = no icon. */
  emoji: string | null;
  created_at: string;
  updated_at: string;
}

export async function listModules(projectId: number) {
  return request<Module[]>(`/modules?project_id=${projectId}`);
}

export async function getModule(id: number) {
  return request<Module>(`/modules/${id}`);
}

export interface CreateModuleInput {
  project_id: number;
  name: string;
  description?: string;
  status?: string;
  emoji?: string;
}

export async function createModule(input: CreateModuleInput) {
  return request<Module>(`/modules`, {
    method: "POST",
    body: JSON.stringify(input),
  });
}

export interface UpdateModuleInput {
  name?: string;
  description?: string;
  status?: string;
  // LIF-124: nullable so clients can clear the icon. Omit = no change,
  // null = clear, string = set.
  emoji?: string | null;
}

export async function updateModule(id: number, input: UpdateModuleInput) {
  return request<Module>(`/modules/${id}`, {
    method: "PUT",
    body: JSON.stringify(input),
  });
}

export async function deleteModule(id: number) {
  return request<{ deleted: boolean }>(`/modules/${id}`, {
    method: "DELETE",
  });
}

// ── Labels ──────────────────────────────────────────────────

export interface Label {
  id: number;
  project_id: number;
  name: string;
  color: string;
}

export async function listLabels(projectId: number) {
  return request<Label[]>(`/labels?project_id=${projectId}`);
}

export interface CreateLabelInput {
  project_id: number;
  name: string;
  /** Hex color (e.g. "#EF4444"). Server defaults to a neutral gray if omitted. */
  color?: string;
}

export async function createLabel(input: CreateLabelInput) {
  return request<Label>(`/labels`, {
    method: "POST",
    body: JSON.stringify(input),
  });
}

export interface UpdateLabelInput {
  name?: string;
  color?: string;
}

export async function updateLabel(id: number, input: UpdateLabelInput) {
  return request<Label>(`/labels/${id}`, {
    method: "PUT",
    body: JSON.stringify(input),
  });
}

export async function deleteLabel(id: number) {
  return request<{ deleted: boolean }>(`/labels/${id}`, {
    method: "DELETE",
  });
}

/** Merge label `id` into label `into`: re-points every issue/page attachment
 *  onto the target (deduped) then deletes the source. Returns the survivor. */
export async function mergeLabel(id: number, into: number) {
  return request<Label>(`/labels/${id}/merge`, {
    method: "POST",
    body: JSON.stringify({ into }),
  });
}

// ── Comments ────────────────────────────────────────────────

export interface Comment {
  id: number;
  /** Set for issue comments; null for page comments. */
  issue_id: number | null;
  /** Set for page comments; null for issue comments. */
  page_id: number | null;
  user_id: number;
  author: string;
  author_display_name: string;
  /** The owner's username when the author is an agent; for display, as
   *  "alice's Claude Code". Absent for people and from older servers. */
  author_owner_username?: string | null;
  content: string;
  created_at: string;
  updated_at: string;
  /** "verification" marks evidence recorded when the issue was closed.
   *  Absent from a server too old to send it. */
  kind?: "comment" | "verification" | "decision";
}

// ── Activity / audit log (LIF-156/157) ─────────────────

export interface Activity {
  id: number;
  ts: string;
  actor_user_id: number | null;
  actor_username: string | null;
  actor_display_name: string | null;
  actor_is_bot: boolean;
  /** The owner's username when the actor is an agent, for display. */
  actor_owner_username?: string | null;
  /** web | mcp | api | cli | system */
  transport: string;
  entity_type: string;
  entity_id: number;
  entity_label: string | null;
  project_id: number | null;
  issue_id: number | null;
  page_id: number | null;
  /** create | update | delete | restore | attach | detach | link | unlink |
   *  wait | unwait | assign | unassign | mention | auto-complete |
   *  auto-reopen | auto-archive. Assignment entries have `field`
   *  "assignee" and a value of "@username" or "human". */
  action: string;
  field: string | null;
  old_value: string | null;
  new_value: string | null;
  /** Current title of the issue, page, plan, feature or milestone named by
   *  the row; a step has its plan's, a comment its issue's or page's. */
  entity_title?: string | null;
  /** Current title of the plan step or milestone check that changed. */
  part_title?: string | null;
  /** The plan a step row belongs to, or a feature or milestone row links. */
  plan_id?: number | null;
}

export interface ActivityFeed {
  items: Activity[];
  has_more: boolean;
}

export async function listIssueActivity(issueId: number, limit = 100) {
  return request<ActivityFeed>(`/issues/${issueId}/activity?limit=${limit}`);
}

export async function listPageActivity(pageId: number, limit = 100) {
  return request<ActivityFeed>(`/pages/${pageId}/activity?limit=${limit}`);
}

export async function listPlanActivity(planId: number, limit = 100) {
  return request<ActivityFeed>(`/plans/${planId}/activity?limit=${limit}`);
}

/** `actor` keeps one actor's entries, before paging: a user id, or null for
 *  changes made without a user. Leave it out for everyone's. */
export async function listProjectActivity(projectId: number, limit = 50, offset = 0, actor?: number | null) {
  const only = actor === undefined ? "" : `&actor=${actor ?? "system"}`;
  return request<ActivityFeed>(
    `/projects/${projectId}/activity?limit=${limit}&offset=${offset}${only}`,
  );
}

/** Per-actor rollup for a project's audit history (most active first). */
export interface ActorStat {
  actor_user_id: number | null;
  username: string | null;
  display_name: string | null;
  is_bot: boolean;
  /** The owner's username when the actor is an agent, for display. */
  owner_username?: string | null;
  actions: number;
  last_ts: string;
  top_transport: string;
}

export async function listProjectActivityActors(projectId: number) {
  return request<ActorStat[]>(`/projects/${projectId}/activity/actors`);
}

/** Comments shown per request. One page of a thread, not the thread. */
export const COMMENT_PAGE_SIZE = 50;

/** Server cap on any single list request. The page helper over-fetches one
 *  row past the page it wants, so the page size itself must stay under it. */
const COMMENT_MAX_LIMIT = 500;

/** A position in a thread, named by the ordering key `(created_at, id)`.
 *
 *  Offsets are the wrong tool here. A thread is written to while it is being
 *  read: one comment posted above the reader shifts every offset by one, so
 *  the next page silently repeats a row or skips one. This pair names a row's
 *  place, and inserts above it change nothing. */
export interface CommentCursor {
  created_at: string;
  id: number;
}

/** The cursor that pages to the comments *before* this one. */
export function commentCursor(comment: Comment): CommentCursor {
  return { created_at: comment.created_at, id: comment.id };
}

export interface CommentPage {
  /** The page in chronological order, oldest of the page first. */
  items: Comment[];
  /** Whether older comments sit past this page. */
  hasMore: boolean;
  /** Cursor for the next, older page. Null when the page came back empty. */
  nextCursor: CommentCursor | null;
}

/** The server's authoritative answer about what lies past a comment page
 *  (LIF-421). Absent from a server too old to send it. */
const COMMENT_HAS_MORE_HEADER = "x-comment-has-more";

/** Fetch newest first and keep the thread in chronological order internally.
 *
 *  The REST default is `order=asc` for compatibility, which means the default
 *  page of a long thread is the *oldest* 50 comments: exactly the ones nobody
 *  opening an issue wants to see. So the UI always asks for `desc`, takes the
 *  newest window, and reverses it for reconciliation. One extra row is
 *  requested so `hasMore` is an answer rather than a guess, and the request
 *  stays inside the server's 500-row cap either way.
 *
 *  `hasMore` is the *union* of two facts, and needs both. The over-fetched row
 *  is the client's own evidence, and it is the only one that covers the row it
 *  just dropped from the page. The header is the server's, and it is the only
 *  one that covers a page cut short by the response-byte budget: since a page
 *  of large comments can come back with three rows out of fifty, a short page
 *  is no longer evidence that the thread ended. Trusting either alone hides
 *  comments behind a Load older button that never appears. */
async function commentPage(
  path: string,
  before: CommentCursor | null,
  pageSize: number,
  kind?: "decision",
): Promise<RequestResult<CommentPage>> {
  const size = Math.max(1, Math.min(pageSize, COMMENT_MAX_LIMIT - 1));
  const params = new URLSearchParams({ order: "desc", limit: String(size + 1) });
  if (kind) params.set("kind", kind);
  if (before) {
    params.set("before_created_at", before.created_at);
    params.set("before_id", String(before.id));
  }
  const res = await requestWithHeaders<Comment[]>(`${path}?${params}`);
  if (!res.ok) return res;
  const overFetched = res.data.length > size;
  const hasMore =
    overFetched || res.headers?.get(COMMENT_HAS_MORE_HEADER) === "true";
  const items = (overFetched ? res.data.slice(0, size) : res.data).slice().reverse();
  return {
    ok: true,
    data: {
      items,
      hasMore,
      // The oldest row of the page is the boundary for the page before it.
      nextCursor: items.length > 0 ? commentCursor(items[0]) : before,
    },
  };
}

export async function listComments(
  issueId: number,
  before: CommentCursor | null = null,
  pageSize = COMMENT_PAGE_SIZE,
  kind?: "decision",
) {
  return commentPage(`/issues/${issueId}/comments`, before, pageSize, kind);
}

export async function createComment(issueId: number, content: string, kind: "comment" | "decision" = "comment") {
  return request<Comment>(`/issues/${issueId}/comments`, {
    method: "POST",
    body: JSON.stringify({ content, kind }),
  });
}

export async function listPageComments(
  pageId: number,
  before: CommentCursor | null = null,
  pageSize = COMMENT_PAGE_SIZE,
  kind?: "decision",
) {
  return commentPage(`/pages/${pageId}/comments`, before, pageSize, kind);
}

export async function createPageComment(pageId: number, content: string, kind: "comment" | "decision" = "comment") {
  return request<Comment>(`/pages/${pageId}/comments`, {
    method: "POST",
    body: JSON.stringify({ content, kind }),
  });
}

export async function updateComment(id: number, content: string) {
  return request<Comment>(`/comments/${id}`, {
    method: "PUT",
    body: JSON.stringify({ content }),
  });
}

export async function deleteComment(id: number) {
  return request<{ deleted: boolean }>(`/comments/${id}`, {
    method: "DELETE",
  });
}

// ── Attachments (LIF-262) ────────────────────────────────────
//
// Image + file uploads on issues, comments, and pages. Bytes are stored
// content-addressed server-side; the client only ever holds the numeric id
// and the `/api/attachments/{id}` URL. Uploads go through a raw `fetch` (not
// the JSON `request` helper) because they're multipart, not JSON.

export interface Attachment {
  id: number;
  filename: string;
  mime: string;
  size_bytes: number;
  uploader_id: number | null;
  created_at: string;
  /** LIF-418: intrinsic pixel dimensions for images and video, when the
   *  server could determine them. Optional so the UI still works against an
   *  older backend that does not send them. */
  width?: number | null;
  height?: number | null;
  alt_text?: string | null;
  /** True when `/api/attachments/{id}/thumbnail` will serve a webp. */
  has_thumbnail?: boolean;
}

export interface UploadResponse {
  id: number;
  url: string;
  filename: string;
  mime: string;
  size: number;
}

export type AttachmentEntity = "issue" | "page" | "comment";

/** Fetch a public image only after the person accepts the paste offer. */
export function importImageAttachment(
  url: string,
  link: { entity_type: AttachmentEntity; entity_id: number } | null,
  signal: AbortSignal,
): Promise<RequestResult<UploadResponse>> {
  return request("/attachments/import", {
    method: "POST",
    body: JSON.stringify({ url, ...link }),
    signal,
  });
}

/** Upload one file, optionally linking it to an existing entity. */
export async function uploadAttachment(
  file: File,
  link?: { entity_type: AttachmentEntity; entity_id: number },
): Promise<{ ok: true; data: UploadResponse } | { ok: false; error: string }> {
  const form = new FormData();
  form.append("file", file, file.name);
  if (link) {
    form.append("entity_type", link.entity_type);
    form.append("entity_id", String(link.entity_id));
  }
  try {
    const res = await fetch(`${BASE}/attachments`, {
      method: "POST",
      body: form,
    });
    const body = await res.json();
    if (!res.ok) {
      return { ok: false, error: body.error || `HTTP ${res.status}` };
    }
    return { ok: true, data: body as UploadResponse };
  } catch {
    return {
      ok: false,
      error: "Couldn't reach the server. Check your connection and try again.",
    };
  }
}

export interface UploadProgress {
  /** Bytes handed to the socket so far. */
  loaded: number;
  /** Total bytes to send, or 0 while the length is still unknown. */
  total: number;
}

export type UploadOutcome =
  | { ok: true; data: UploadResponse }
  | { ok: false; error: string; status: number | null; canceled: boolean };

export interface UploadHandle {
  /** Settles once, with the server's answer or the reason it never came. */
  result: Promise<UploadOutcome>;
  /** Stop the transfer. The promise settles with `canceled: true`. */
  abort: () => void;
}

/** LIF-418: upload one file with byte-level progress.
 *
 *  This is `uploadAttachment` over XMLHttpRequest rather than fetch, for the
 *  single reason that fetch still has no upload-progress event (request
 *  streaming is Chrome-only and HTTP/2-only). A determinate progress bar on a
 *  20 MB screenshot is worth the older API. Returns a handle so the caller can
 *  cancel a queued or in-flight transfer. */
export function uploadAttachmentWithProgress(
  file: File,
  opts: {
    link?: { entity_type: AttachmentEntity; entity_id: number } | null;
    onProgress?: (p: UploadProgress) => void;
  } = {},
): UploadHandle {
  const form = new FormData();
  form.append("file", file, file.name);
  if (opts.link) {
    form.append("entity_type", opts.link.entity_type);
    form.append("entity_id", String(opts.link.entity_id));
  }

  const xhr = new XMLHttpRequest();
  let settled = false;

  const result = new Promise<UploadOutcome>((resolve) => {
    const finish = (outcome: UploadOutcome) => {
      if (settled) return;
      settled = true;
      resolve(outcome);
    };

    xhr.open("POST", `${BASE}/attachments`);

    xhr.upload.onprogress = (e) => {
      opts.onProgress?.({
        loaded: e.loaded,
        total: e.lengthComputable ? e.total : file.size,
      });
    };
    // The last progress event fires before the server answers; snap to 100%
    // so a chip never sits at 99% waiting on the response.
    xhr.upload.onload = () => {
      opts.onProgress?.({ loaded: file.size, total: file.size });
    };

    xhr.onload = () => {
      let body: unknown = null;
      try {
        body = JSON.parse(xhr.responseText);
      } catch {
        body = null;
      }
      const errorField =
        body && typeof body === "object" && "error" in body
          ? String((body as { error: unknown }).error)
          : null;
      if (xhr.status >= 200 && xhr.status < 300 && body) {
        finish({ ok: true, data: body as UploadResponse });
        return;
      }
      finish({
        ok: false,
        error: errorField || `HTTP ${xhr.status}`,
        status: xhr.status,
        canceled: false,
      });
    };
    xhr.onerror = () =>
      finish({
        ok: false,
        error: "Couldn't reach the server. Check your connection and try again.",
        status: null,
        canceled: false,
      });
    xhr.ontimeout = () =>
      finish({ ok: false, error: "Upload timed out.", status: null, canceled: false });
    xhr.onabort = () =>
      finish({ ok: false, error: "Upload canceled.", status: null, canceled: true });

    xhr.send(form);
  });

  return {
    result,
    abort: () => {
      if (!settled) xhr.abort();
    },
  };
}

/** List the attachments linked to one entity (detail-view section). */
export async function listEntityAttachments(
  entityType: AttachmentEntity,
  entityId: number,
) {
  return request<Attachment[]>(
    `/attachments?entity_type=${entityType}&entity_id=${entityId}`,
  );
}

/** A live comment of the parent issue or page that links a file. */
export interface AttachmentCommentRef {
  id: number;
  /** "comment", "decision" or "verification"; unknown kinds read as comments. */
  kind: string;
  created_at: string;
}

/** One file an issue or page uses, in its own text or in its comments. */
export interface ParentAttachment extends Attachment {
  /** Linked by the issue or page itself (its text, or uploaded to it). */
  on_document: boolean;
  /** The parent's comments that link it, newest first. */
  comments: AttachmentCommentRef[];
}

/** Every file an issue or page uses, including the ones only its comments
 *  link (the detail view's Files index). */
export async function listParentAttachments(
  entityType: "issue" | "page",
  entityId: number,
): Promise<RequestResult<ParentAttachment[]>> {
  const res = await request<unknown>(
    `/attachments?entity_type=${entityType}&entity_id=${entityId}&include_comments=true`,
  );
  return res.ok ? { ok: true, data: normalizeParentAttachments(res.data) } : res;
}

/** Download an attachment via the shared `download` helper (auth header +
 *  Content-Disposition filename handling). */
export async function downloadAttachment(id: number, filename?: string) {
  return download(`/attachments/${id}`, filename);
}

export async function deleteAttachment(id: number) {
  return request<{ deleted: boolean }>(`/attachments/${id}`, {
    method: "DELETE",
  });
}

/** Set an attachment's alt text, or clear it with null. Gated like delete. */
export async function updateAttachmentAlt(id: number, altText: string | null) {
  return request<Attachment>(`/attachments/${id}`, {
    method: "PATCH",
    body: JSON.stringify({ alt_text: altText }),
  });
}

// ── Project files manager (LIF-418) ──────────────────────────

/** An entity that references a file, resolved enough to render a chip and
 *  navigate to it. For a comment link, `identifier`/`title` describe the
 *  issue or page the thread lives on. */
export interface LinkedEntity {
  entity_type: AttachmentEntity;
  entity_id: number;
  identifier: string | null;
  title: string;
  /** In a where-used answer, the issue or page a comment is on. */
  parent_identifier?: string | null;
  /** Set when the link lands on a page (a page, or a comment on one). Pages
   *  are routed by numeric id, so the identifier alone can't build the link. */
  page_id: number | null;
}

/** Coarse bucket the server assigns to a MIME type. Drives the filter chips
 *  and the row icons, so both always agree with what the filter matched. */
export type MimeClass =
  | "image"
  | "video"
  | "audio"
  | "text"
  | "pdf"
  | "archive"
  | "other";

export interface ProjectAttachment {
  id: number;
  filename: string;
  mime: string;
  mime_class: MimeClass;
  size_bytes: number;
  width: number | null;
  height: number | null;
  has_thumbnail: boolean;
  uploader_id: number | null;
  uploader: string | null;
  uploader_display_name: string | null;
  created_at: string;
  /** The entities in THIS project that reference the file. */
  entities: LinkedEntity[];
}

export interface ProjectAttachmentPage {
  items: ProjectAttachment[];
  has_more: boolean;
  /** Count and bytes for the whole filtered set, not just this page. */
  total_count: number;
  total_bytes: number;
  /** Everyone who uploaded a file in the project, whatever the filters. */
  uploaders: string[];
}

export interface ProjectAttachmentParams {
  /** Text the filename must contain, ignoring case. */
  search?: string | null;
  mime_class?: MimeClass | null;
  uploader?: string | null;
  entity_type?: AttachmentEntity | null;
  sort?: "created_at" | "size" | "filename";
  order?: "asc" | "desc";
  limit?: number;
  offset?: number;
}

/** One page of the project's files. */
export async function listProjectAttachments(
  projectId: number,
  params: ProjectAttachmentParams = {},
) {
  const query = new URLSearchParams();
  for (const [key, value] of Object.entries(params)) {
    if (value !== undefined && value !== null && value !== "") {
      query.set(key, String(value));
    }
  }
  const suffix = query.toString() ? `?${query}` : "";
  return request<ProjectAttachmentPage>(
    `/projects/${projectId}/attachments${suffix}`,
  );
}

/** An unlinked upload waiting on the orphan sweeper. */
export interface PendingOrphan {
  id: number;
  filename: string;
  mime: string;
  size_bytes: number;
  uploader_id: number | null;
  uploader: string | null;
  uploaded_at: string;
  age_seconds: number;
  /** Seconds left before the sweeper may collect it; 0 means "next sweep". */
  seconds_until_sweep: number;
}

export interface PendingOrphanList {
  items: PendingOrphan[];
  grace_seconds: number;
  total_bytes: number;
}

export async function listProjectOrphans(projectId: number) {
  return request<PendingOrphanList>(`/projects/${projectId}/attachments/orphans`);
}

/** Where-used for one attachment: every entity that references it, plus other
 *  attachment rows that share the same bytes.
 *
 *  Served by a sibling workstream. Callers must tolerate a 404 (the endpoint
 *  is simply not deployed) and fall back to the entities the listing already
 *  carries. */
export interface AttachmentLinks {
  entities: LinkedEntity[];
  duplicates: {
    attachment_id: number;
    filename: string;
    entities: LinkedEntity[];
  }[];
}

export async function getAttachmentLinks(id: number) {
  return request<AttachmentLinks>(`/attachments/${id}/links`);
}

// ── Attachment viewers (LIF-418) ─────────────────────────────

/** Raw bytes URL. Safe to use directly as an `<img>`/`<video>`/`<audio>` src:
 *  the browser sends the session cookie with the load like any other
 *  same-origin request. */
export function attachmentUrl(id: number): string {
  return `${BASE}/attachments/${id}`;
}

/** Server-generated webp preview. 404s when the attachment has none, so every
 *  consumer must have an onerror path back to the full asset. */
export function attachmentThumbnailUrl(id: number): string {
  return `${BASE}/attachments/${id}/thumbnail`;
}

export interface ZipPreviewEntry {
  name: string;
  size: number;
  compressed: number;
}

export interface SqlitePreviewTable {
  name: string;
  rows: number;
}

/** Structured peek inside a container attachment. `kind: "none"` means the
 *  server looked and had nothing to say, which is not an error. */
export type AttachmentPreview =
  | {
      kind: "zip";
      entries: ZipPreviewEntry[];
      total_entries: number;
      truncated: boolean;
    }
  | { kind: "sqlite"; tables: SqlitePreviewTable[] }
  | { kind: "none" };

/** Fetch the structured preview. A 404 (older backend, or an attachment with
 *  no preview) surfaces as a normal `ok: false` so callers fall back to the
 *  plain download chip instead of showing an error. */
export async function getAttachmentPreview(id: number) {
  return request<AttachmentPreview>(`/attachments/${id}/preview`);
}

/** Fetch an attachment's bytes as text, for the inline text/diff/data viewers. */
export async function fetchAttachmentText(
  id: number,
): Promise<{ ok: true; text: string } | { ok: false; error: string }> {
  try {
    const res = await fetch(`${BASE}/attachments/${id}`);
    if (!res.ok) return { ok: false, error: `HTTP ${res.status}` };
    return { ok: true, text: await res.text() };
  } catch {
    return {
      ok: false,
      error: "Couldn't reach the server. Check your connection and try again.",
    };
  }
}

/** Human-readable byte size (e.g. "1.4 MB"). Small standalone helper so the
 *  chip renderer and the detail-section share one formatting. */
export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KB", "MB", "GB"];
  let val = bytes / 1024;
  let i = 0;
  while (val >= 1024 && i < units.length - 1) {
    val /= 1024;
    i++;
  }
  return `${val.toFixed(val < 10 ? 1 : 0)} ${units[i]}`;
}

// ── Pages ───────────────────────────────────────────────────

export interface Page {
  id: number;
  project_id: number | null;
  sequence: number | null;
  identifier: string;
  folder_id: number | null;
  title: string;
  content: string;
  sort_order: number;
  /** LIF-112: lifecycle status — draft | active | complete | archived. */
  status: string;
  /** LIF-183: pinned to the top of the page list. */
  pinned: boolean;
  created_at: string;
  updated_at: string;
  /** LIF-105: project-scoped labels attached to this page. Always [] for
   *  workspace pages (project_id === null). */
  labels: string[];
  /** LIF-436: instance-wide write sequence; send back as `expected_seq`. */
  seq?: number;
  /** LIF-524: true only for the project's conventions page. */
  conventions?: boolean;
  /** LIF-524: whether agents get the conventions page in their briefing.
   *  Meaningful only when `conventions` is true. */
  conventions_enabled?: boolean;
}

/** LIF-524: the starting points for a conventions page, in server order. */
export type ConventionTemplateKey = "empty" | "ai_managed" | "human_managed" | "human_owned";

export interface ConventionTemplate {
  key: ConventionTemplateKey;
  name: string;
  /** One line describing who the template suits. */
  summary: string;
  /** The Markdown body; `""` for the empty template. */
  content: string;
}

export async function listConventionTemplates() {
  return request<ConventionTemplate[]>("/conventions/templates");
}

export interface Folder {
  id: number;
  project_id: number;
  parent_id: number | null;
  name: string;
  sort_order: number;
}

export interface PageListOptions {
  order_by?: "sort_order" | "title" | "status" | "created" | "updated";
  order?: "asc" | "desc";
  limit?: number;
  offset?: number;
}

export async function listPages(
  projectId: number,
  folderId?: number,
  label?: string,
  status?: string,
  options?: PageListOptions,
) {
  const params = new URLSearchParams({ project_id: String(projectId) });
  if (folderId !== undefined) params.set("folder_id", String(folderId));
  if (label) params.set("label", label);
  if (status) params.set("status", status);
  if (options?.order_by) params.set("order_by", options.order_by);
  if (options?.order) params.set("order", options.order);
  if (options?.limit !== undefined) params.set("limit", String(options.limit));
  if (options?.offset !== undefined) params.set("offset", String(options.offset));
  return request<Page[]>(`/pages?${params}`);
}

export async function getPage(id: number) {
  return request<Page>(`/pages/${id}`);
}

export interface CreatePageInput {
  project_id: number;
  folder_id?: number;
  title: string;
  content?: string;
  /** LIF-112: lifecycle status. Defaults to "draft" server-side. */
  status?: string;
  /** LIF-105: label names to attach. Ignored on workspace pages. */
  labels?: string[];
  /** LIF-524: make this the project's conventions page. 409 when the
   *  project already has one. */
  conventions?: boolean;
}

export async function createPage(input: CreatePageInput) {
  return request<Page>("/pages", {
    method: "POST",
    body: JSON.stringify(input),
  });
}

export interface UpdatePageInput {
  title?: string;
  content?: string;
  folder_id?: number | null;
  /** LIF-112: lifecycle status. Omitted = no change. */
  status?: string;
  /** LIF-183: pin/unpin. Omitted = no change. */
  pinned?: boolean;
  /** LIF-105: replace the full label set. Pass [] to clear. Omitted = no change. */
  labels?: string[];
  /** LIF-441: refuse the write (409) unless the page still has this seq. */
  expected_seq?: number;
  /** LIF-524: turn a conventions page on or off for agents. 400 on any
   *  other page. */
  conventions_enabled?: boolean;
}

export async function updatePage(id: number, input: UpdatePageInput) {
  return request<Page>(`/pages/${id}`, {
    method: "PUT",
    body: JSON.stringify(input),
  });
}

export async function deletePage(id: number) {
  return request<{ deleted: boolean }>(`/pages/${id}`, {
    method: "DELETE",
  });
}

/** Bring a deleted page back from the trash. */
export async function restorePage(id: number) {
  return request<Page>(`/pages/${id}/restore`, { method: "POST" });
}

export async function downloadPageExport(identifier: string) {
  return download(`/export/pages/${identifier}`);
}

export async function listFolders(projectId: number) {
  return request<Folder[]>(`/folders?project_id=${projectId}`);
}

export async function createFolder(input: { project_id: number; name: string; parent_id?: number }) {
  return request<Folder>("/folders", {
    method: "POST",
    body: JSON.stringify(input),
  });
}

export async function deleteFolder(id: number) {
  return request<{ deleted: boolean }>(`/folders/${id}`, {
    method: "DELETE",
  });
}

export async function renameFolder(id: number, name: string) {
  return request<Folder>(`/folders/${id}`, {
    method: "PUT",
    body: JSON.stringify({ name }),
  });
}

/** Who wrote a page, from the audit log. */
export interface PageMetaPerson {
  id: number;
  username: string;
  display_name: string | null;
  is_bot: boolean;
  tool_id: string | null;
}

/** What the Pages list shows beyond the skinny sync row: a prose excerpt,
 *  length, who created and last edited it, and what links to it. */
export interface PageMeta {
  id: number;
  excerpt: string;
  words: number;
  created_by: PageMetaPerson | null;
  updated_by: PageMetaPerson | null;
  links: { issues: number; pages: number; comments: number };
  /** Identifiers of the issues and pages that link here, newest first. */
  linked_from: string[];
}

export async function getPagesMeta(projectId: number) {
  return request<{ pages: PageMeta[] }>(`/projects/${projectId}/pages/meta`);
}

// ── Search ──────────────────────────────────────────────────

export interface SearchResult {
  result_type: string;
  id: number;
  identifier: string | null;
  title: string;
  snippet: string;
  project_id: number | null;
  /** The page a comment or file belongs to, when it belongs to a page. */
  parent_page_id?: number;
  /** Present when no result contained every word and this hit came from the
   *  ranked any-word fallback. */
  partial_match?: boolean;
}

export async function search(
  query: string,
  projectId?: number,
  opts: { resultType?: "issue" | "page" | "comment" | "attachment" } = {},
) {
  const params = new URLSearchParams({ query });
  if (projectId) params.set("project_id", String(projectId));
  if (opts.resultType) params.set("result_type", opts.resultType);
  return request<SearchResult[]>(`/search?${params}`);
}

// ── Board ───────────────────────────────────────────────────

export async function getBoard(
  projectId: number,
  groupBy: "status" | "priority" | "module" = "status"
) {
  return request<Record<string, Issue[]>>(
    `/projects/${projectId}/board?group_by=${groupBy}`
  );
}

// ── Tool config templates ───────────────────────────────────

/** Per-OS config-file locations. When all three are identical the modal
 *  collapses them to a single line; Claude Desktop is the only tool whose
 *  paths genuinely differ per OS. Windows paths use %USERPROFILE%/%APPDATA%
 *  (the ~ shorthand isn't a Windows concept).
 *
 *  `linux` is nullable: Anthropic ships no Claude Desktop app for Linux,
 *  so that tool sets linux: null and the modal hides the Linux option
 *  entirely rather than offering a config path no app reads. */
export interface OsPaths {
  linux: string | null;
  mac: string | null;
  windows: string | null;
}

/** A single instruction. `text` renders as prose; `command`, when present,
 *  renders as a bounded, copyable code chip so the runnable bit is visually
 *  distinct from the surrounding words (instead of one gray prose blob). */
export interface NoteStep {
  text?: string;
  command?: string;
}

export interface ToolTemplate {
  id: string;
  name: string;
  description: string;
  /** Config-file location per OS. Content (generateConfig) is OS-identical. */
  configPath: OsPaths;
  /** Structured setup steps shown above the config block. */
  configNote?: NoteStep[];
  generateConfig: (url: string, key: string) => string;
  /** True when the tool reads the key from an env var rather than embedding
   *  it in the config block — the modal then surfaces the key + export line
   *  separately so it's never hidden (LIF connect-flow fix). */
  usesEnvKey?: boolean;
  /** Env var the tool expects the key in (when usesEnvKey). */
  envVar?: string;
}

const MCP_URL = window.location.origin + "/mcp";

/** Helper: same path on every OS bar the Windows home prefix. */
function home(unix: string, windows: string): OsPaths {
  return { linux: unix, mac: unix, windows };
}

export const TOOL_TEMPLATES: ToolTemplate[] = [
  {
    id: "opencode",
    name: "OpenCode",
    description: "Anomaly's open-source agentic coding CLI",
    configPath: home(
      "~/.config/opencode/opencode.json",
      "%USERPROFILE%\\.config\\opencode\\opencode.json"
    ),
    configNote: [{ text: 'Add this to the "mcp" section of your config.' }],
    generateConfig: (_url, key) =>
      JSON.stringify(
        {
          lific: {
            type: "remote",
            url: MCP_URL,
            headers: { Authorization: `Bearer ${key}` },
          },
        },
        null,
        2
      ),
  },
  {
    id: "cursor",
    name: "Cursor",
    description: "AI-first code editor by Anysphere",
    configPath: home(
      "~/.cursor/mcp.json (global) · .cursor/mcp.json (project)",
      "%USERPROFILE%\\.cursor\\mcp.json (global) · .cursor\\mcp.json (project)"
    ),
    configNote: [
      { text: 'Add this to the "mcpServers" section, then reload Cursor.' },
    ],
    generateConfig: (_url, key) =>
      JSON.stringify(
        {
          lific: {
            url: MCP_URL,
            headers: { Authorization: `Bearer ${key}` },
          },
        },
        null,
        2
      ),
  },
  {
    id: "claude-code",
    name: "Claude Code",
    description: "Anthropic's CLI coding agent",
    configPath: home("~/.claude.json (user scope)", "%USERPROFILE%\\.claude.json (user scope)"),
    configNote: [
      { text: "Easiest: run this command (it writes the config for you):" },
      {
        command: `claude mcp add --transport http --scope user lific ${MCP_URL} --header "Authorization: Bearer <key>"`,
      },
      { text: 'Or add the block below to the "mcpServers" section manually.' },
    ],
    generateConfig: (_url, key) =>
      JSON.stringify(
        {
          lific: {
            type: "http",
            url: MCP_URL,
            headers: { Authorization: `Bearer ${key}` },
          },
        },
        null,
        2
      ),
  },
  {
    id: "claude",
    name: "Claude Desktop",
    description: "Anthropic's desktop client for Claude (macOS & Windows)",
    // The one tool with genuinely OS-specific paths. No Linux entry —
    // Anthropic doesn't ship Claude Desktop for Linux, so the modal omits
    // that option (Linux users want Claude Code instead).
    configPath: {
      linux: null,
      mac: "~/Library/Application Support/Claude/claude_desktop_config.json",
      windows: "%APPDATA%\\Claude\\claude_desktop_config.json",
    },
    configNote: [
      { text: "Requires mcp-remote (installed automatically by npx)." },
      { text: 'Add the block below to the "mcpServers" section, then fully restart Claude Desktop.' },
    ],
    generateConfig: (_url, key) =>
      JSON.stringify(
        {
          lific: {
            command: "npx",
            args: ["-y", "mcp-remote", MCP_URL],
            env: { AUTHORIZATION: `Bearer ${key}` },
          },
        },
        null,
        2
      ),
  },
  {
    id: "codex",
    name: "Codex",
    description: "OpenAI's CLI coding agent",
    configPath: home("~/.codex/config.toml", "%USERPROFILE%\\.codex\\config.toml"),
    configNote: [
      { text: "Add the block below under [mcp_servers] in config.toml." },
      { text: "The key is read from the LIFIC_API_KEY env var (set it in step 3)." },
    ],
    usesEnvKey: true,
    envVar: "LIFIC_API_KEY",
    generateConfig: (_url, _key) =>
      `[mcp_servers.lific]\ntransport.type = "http"\ntransport.url = "${MCP_URL}"\ntransport.bearer_token_env_var = "LIFIC_API_KEY"`,
  },
  {
    id: "pi",
    name: "Pi",
    description: "Pi coding agent (via pi-mcp-adapter)",
    configPath: home("~/.pi/agent/mcp.json", "%USERPROFILE%\\.pi\\agent\\mcp.json"),
    configNote: [
      { text: "First install the adapter, then restart Pi:" },
      { command: "pi install npm:pi-mcp-adapter" },
      { text: 'Add the block below to the "mcpServers" section. The key is read from the LIFIC_API_KEY env var (set it in step 3).' },
    ],
    usesEnvKey: true,
    envVar: "LIFIC_API_KEY",
    generateConfig: (_url, _key) =>
      JSON.stringify(
        {
          lific: {
            url: MCP_URL,
            auth: "bearer",
            bearerTokenEnv: "LIFIC_API_KEY",
            lifecycle: "keep-alive",
          },
        },
        null,
        2
      ),
  },
  {
    id: "vscode",
    name: "VS Code",
    description: "GitHub Copilot agent mode in VS Code",
    configPath: home(
      "~/.config/Code/User/mcp.json (user) · .vscode/mcp.json (workspace)",
      "%APPDATA%\\Code\\User\\mcp.json (user) · .vscode\\mcp.json (workspace)"
    ),
    configNote: [
      { text: 'Add this to the "servers" section. Or run the command palette action:' },
      { command: "MCP: Open User Configuration" },
      { text: "VS Code 1.101+ with GitHub Copilot is required." },
    ],
    generateConfig: (_url, key) =>
      JSON.stringify(
        {
          servers: {
            lific: {
              type: "http",
              url: MCP_URL,
              headers: { Authorization: `Bearer ${key}` },
            },
          },
        },
        null,
        2
      ),
  },
  {
    id: "zed",
    name: "Zed",
    description: "High-performance Rust-based editor",
    configPath: home(
      "~/.config/zed/settings.json",
      "%APPDATA%\\Zed\\settings.json"
    ),
    configNote: [
      { text: 'Add this to the "context_servers" section of your Zed settings (Command Palette: zed: open settings).' },
    ],
    generateConfig: (_url, key) =>
      JSON.stringify(
        {
          context_servers: {
            lific: {
              url: MCP_URL,
              headers: { Authorization: `Bearer ${key}` },
            },
          },
        },
        null,
        2
      ),
  },
];

// ── Plans (LIF-173) ─────────────────────────────────────────

export interface PlanStep {
  id: number;
  plan_id: number;
  parent_step_id: number | null;
  position: number;
  title: string;
  description: string;
  issue_id: number | null;
  issue_identifier?: string;
  issue_status?: string;
  done: boolean;
  reopened_via_issue_at?: string;
  created_at: string;
  edited_at: string | null;
  children: PlanStep[];
}

export interface Plan {
  id: number;
  project_id: number;
  sequence: number;
  identifier: string;
  issue_id: number | null;
  anchor_identifier?: string;
  title: string;
  status: string;
  created_at: string;
  updated_at: string;
  steps: PlanStep[];
  step_count: number;
  done_count: number;
}

export interface StepDoneEffect {
  step_id: number;
  done: boolean;
  issue_identifier?: string;
  issue_status_changed: boolean;
  issue_new_status?: string;
}

export interface PlanListOptions {
  order_by?: "updated" | "id";
  before_id?: number;
}

export async function listPlans(
  projectId: number,
  status?: string,
  limit?: number,
  offset?: number,
  options?: PlanListOptions,
) {
  const params = new URLSearchParams({ project_id: String(projectId) });
  if (status) params.set("status", status);
  if (limit !== undefined) params.set("limit", String(limit));
  if (offset !== undefined) params.set("offset", String(offset));
  if (options?.order_by) params.set("order_by", options.order_by);
  if (options?.before_id !== undefined) params.set("before_id", String(options.before_id));
  return request<Plan[]>(`/plans?${params}`);
}

export async function getPlan(id: number) {
  return request<Plan>(`/plans/${id}`);
}

export async function resolvePlan(identifier: string) {
  return request<Plan>(`/plans/resolve/${identifier}`);
}

export interface CreatePlanStepInput {
  title: string;
  description?: string;
  issue_id?: number | null;
  done?: boolean;
  steps?: CreatePlanStepInput[];
}

export interface CreatePlanInput {
  project_id: number;
  title: string;
  issue_id?: number | null;
  steps?: CreatePlanStepInput[];
}

export async function createPlan(input: CreatePlanInput) {
  return request<Plan>("/plans", { method: "POST", body: JSON.stringify(input) });
}

export interface UpdatePlanInput {
  title?: string;
  status?: string;
  issue_id?: number | null;
}

export async function updatePlan(id: number, input: UpdatePlanInput) {
  return request<Plan>(`/plans/${id}`, { method: "PUT", body: JSON.stringify(input) });
}

export async function deletePlan(id: number) {
  return request<{ deleted: boolean }>(`/plans/${id}`, { method: "DELETE" });
}

export interface AddStepInput {
  parent_step_id?: number | null;
  title: string;
  description?: string;
  issue_id?: number | null;
}

export async function addPlanStep(planId: number, input: AddStepInput) {
  return request<Plan>(`/plans/${planId}/steps`, {
    method: "POST",
    body: JSON.stringify(input),
  });
}

export interface UpdateStepInput {
  title?: string;
  description?: string;
  done?: boolean;
  issue_id?: number | null;
  move_parent_step_id?: number;
  move_to_root?: boolean;
  move_position?: number;
}

export interface StepUpdateResponse {
  plan: Plan;
  effect?: StepDoneEffect;
}

export async function updatePlanStep(
  planId: number,
  stepId: number,
  input: UpdateStepInput,
) {
  return request<StepUpdateResponse>(`/plans/${planId}/steps/${stepId}`, {
    method: "PUT",
    body: JSON.stringify(input),
  });
}

export async function deletePlanStep(planId: number, stepId: number) {
  return request<Plan>(`/plans/${planId}/steps/${stepId}`, { method: "DELETE" });
}

// ── Features and Milestones (4.0) ───────────────────────────
//
// Both are optional. Nothing here is required to file, work or close an
// Issue, and a project that never creates one never sees these calls except
// the two `limit=1` presence probes in lib/planning/shared/presence.
//
// Every read is gated like Plans: members, and anyone for a published
// project. Every write needs Maintainer and answers with the whole record,
// so callers replace their copy with the response instead of patching it.
// Writes that the server makes idempotent (create, the status moves and
// recording a check result) take an optional key: pass one per user
// action so a retried click can never record twice.

export type FeatureStatus = "active" | "archived";

/** An Issue linked to a Feature. The Issue keeps its own Module. */
export interface FeatureIssue {
  id: number;
  identifier: string;
  title: string;
  status: string;
  priority: string;
  module_id: number | null;
  module_name?: string;
  linked_at: string;
}

export interface FeaturePlan {
  id: number;
  identifier: string;
  title: string;
  status: string;
  step_count: number;
  done_count: number;
  linked_at: string;
}

export interface Feature {
  id: number;
  emoji?: string | null;
  project_id: number;
  sequence: number;
  /** `{PROJECT}-FEAT-{n}`, never reused. */
  identifier: string;
  /** Home Module, when one was chosen. */
  module_id: number | null;
  module_name?: string;
  title: string;
  /** The capability statement (Markdown). */
  description: string;
  status: FeatureStatus;
  created_at: string;
  updated_at: string;
  /** Linked Issues not in the trash. */
  issue_count: number;
  /** Linked Issues neither done nor cancelled. */
  open_issue_count: number;
  plan_count: number;
  /** Single read only; `[]` in lists. Project issue order. */
  issues: FeatureIssue[];
  /** Single read only; `[]` in lists. Newest Plan first. */
  plans: FeaturePlan[];
}

export interface FeatureListQuery {
  project_id?: number;
  module_id?: number;
  issue_id?: number;
  plan_id?: number;
  status?: FeatureStatus;
  limit?: number;
  offset?: number;
}

export interface CreateFeatureInput {
  project_id: number;
  emoji?: string | null;
  title: string;
  description?: string;
  module_id?: number | null;
  issue_ids?: number[];
  plan_ids?: number[];
}

export interface UpdateFeatureInput {
  title?: string;
  emoji?: string | null;
  description?: string;
  status?: FeatureStatus;
  /** null clears the home Module; absent leaves it. */
  module_id?: number | null;
}

export interface WriteOptions {
  /** Sent as `Idempotency-Key`. Reuse it only to retry the same action. */
  idempotencyKey?: string;
}

/** A fresh key for one user action. */
export function newIdempotencyKey(): string {
  return typeof crypto !== "undefined" && "randomUUID" in crypto
    ? crypto.randomUUID()
    : `${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}`;
}

function writeInit(method: string, body: unknown, opts?: WriteOptions): RequestInit {
  const init: RequestInit = { method };
  if (body !== undefined) init.body = JSON.stringify(body);
  if (opts?.idempotencyKey) init.headers = { "Idempotency-Key": opts.idempotencyKey };
  return init;
}

/** `?a=1&b=2` from the defined fields only, or "" when there are none. */
export function queryString(query: object): string {
  const params = new URLSearchParams();
  for (const [key, value] of Object.entries(query)) {
    if (value !== undefined && value !== null) params.set(key, String(value));
  }
  const text = params.toString();
  return text ? `?${text}` : "";
}

export async function listFeatures(query: FeatureListQuery = {}) {
  return request<Feature[]>(`/features${queryString(query)}`);
}

export async function getFeature(id: number) {
  return request<Feature>(`/features/${id}`);
}

/** `identifier` is the full `{PROJECT}-FEAT-{n}`. */
export async function resolveFeature(identifier: string) {
  return request<Feature>(`/features/resolve/${encodeURIComponent(identifier)}`);
}

export async function createFeature(input: CreateFeatureInput, opts?: WriteOptions) {
  return request<Feature>("/features", writeInit("POST", input, opts));
}

export async function updateFeature(id: number, input: UpdateFeatureInput) {
  return request<Feature>(`/features/${id}`, writeInit("PUT", input));
}

export async function deleteFeature(id: number) {
  return request<{ deleted: boolean }>(`/features/${id}`, { method: "DELETE" });
}

export async function listFeatureActivity(id: number, limit = 100) {
  return request<ActivityFeed>(`/features/${id}/activity?limit=${limit}`);
}

/** Linking twice is a no-op that still answers 200. */
export async function linkFeatureIssue(id: number, issueId: number) {
  return request<Feature>(`/features/${id}/issues`, writeInit("POST", { issue_id: issueId }));
}

/** 404 when the link does not exist. */
export async function unlinkFeatureIssue(id: number, issueId: number) {
  return request<Feature>(`/features/${id}/issues/${issueId}`, { method: "DELETE" });
}

export async function linkFeaturePlan(id: number, planId: number) {
  return request<Feature>(`/features/${id}/plans`, writeInit("POST", { plan_id: planId }));
}

export async function unlinkFeaturePlan(id: number, planId: number) {
  return request<Feature>(`/features/${id}/plans/${planId}`, { method: "DELETE" });
}

export type MilestoneStatus = "planned" | "active" | "completed" | "cancelled";
export type CheckResult = "pending" | "passed" | "failed";

/** Issue counts, each Issue once however many paths reach it. Live while
 *  planned or active; frozen at completion or cancellation
 *  (`figures_final`). */
export interface MilestoneFigures {
  /** Issues in the starting scope; null until activated. */
  baseline: number | null;
  scope: number;
  /** In scope now, not in the baseline. */
  added: number;
  /** In the baseline, no longer in scope. Never counted as delivered. */
  removed: number;
  delivered: number;
  baseline_delivered: number;
  cancelled: number;
  open: number;
  /** Open Issues with at least one open Issue blocker. */
  blocked: number;
}

export interface MilestoneCheckSummary {
  total: number;
  required: number;
  passed: number;
  failed: number;
  pending: number;
  /** Required checks failed or pending. Any keeps completion locked. */
  blocking: number;
}

export interface MilestoneEvidenceFile {
  id: number;
  filename: string;
  mime: string;
}

/** One recorded outcome. Never edited or removed. */
export interface MilestoneCheckResult {
  id: number;
  result: CheckResult;
  note: string;
  url: string | null;
  /** Null when there was none or the file was deleted since. */
  attachment: MilestoneEvidenceFile | null;
  verified_by: string | null;
  transport: string;
  recorded_at: string;
}

export interface MilestoneCheck {
  id: number;
  milestone_id: number;
  /** Never reused inside the Milestone. */
  number: number;
  /** `{PROJECT}-MS-{n}-C{number}` */
  identifier: string;
  title: string;
  description: string;
  required: boolean;
  /** Latest result, `pending` before any. */
  result: CheckResult;
  created_at: string;
  updated_at: string;
  /** Newest first; the first is the current result. */
  history: MilestoneCheckResult[];
}

export interface MilestoneSource {
  kind: "direct" | "plan" | "feature";
  /** The Issue itself for `direct`; otherwise the Plan or Feature. */
  id: number;
  /** Kept after the Plan or Feature is deleted. */
  identifier: string;
  added_at: string;
}

export interface MilestoneBlocker {
  id: number;
  project_id: number;
  identifier: string;
  title: string;
  status: string;
}

export interface MilestoneIssue {
  id: number;
  identifier: string;
  title: string;
  status: string;
  priority: string;
  module_id: number | null;
  module_name?: string;
  in_baseline: boolean;
  baseline_status?: string;
  sources: MilestoneSource[];
  /** Open Issue blockers the caller may read. */
  blocked_by: MilestoneBlocker[];
  added_at: string;
}

export interface MilestonePlan {
  id: number;
  identifier: string;
  title: string;
  status: string;
  step_count: number;
  done_count: number;
  /** Issues chosen from this Plan that are still in scope. */
  chosen_count: number;
  linked_at: string;
}

export interface MilestoneFeature {
  id: number;
  emoji?: string | null;
  identifier: string;
  title: string;
  status: string;
  chosen_count: number;
  linked_at: string;
}

export interface MilestoneRemovedIssue {
  id: number;
  /** As they were at activation. */
  identifier: string;
  title: string;
  baseline_status: string;
  /** Current status, or null when the Issue no longer exists. */
  status: string | null;
}

export interface Milestone {
  id: number;
  project_id: number;
  sequence: number;
  /** `{PROJECT}-MS-{n}`, never reused. */
  identifier: string;
  title: string;
  goal: string;
  status: MilestoneStatus;
  /** `YYYY-MM-DD`, informational only. */
  start_date: string | null;
  target_date: string | null;
  activated_at: string | null;
  activated_by: string | null;
  closed_at: string | null;
  closed_by: string | null;
  created_at: string;
  updated_at: string;
  figures: MilestoneFigures;
  figures_final: boolean;
  plan_count: number;
  feature_count: number;
  check_summary: MilestoneCheckSummary;
  /** Active with nothing blocking. Completing is still explicit. */
  can_complete: boolean;
  /** The arrays below are filled on a single read and `[]` in lists. */
  issues: MilestoneIssue[];
  plans: MilestonePlan[];
  features: MilestoneFeature[];
  removed: MilestoneRemovedIssue[];
  checks: MilestoneCheck[];
}

export interface MilestoneListQuery {
  project_id?: number;
  status?: MilestoneStatus;
  /** Milestones whose scope holds this Issue now. */
  issue_id?: number;
  plan_id?: number;
  feature_id?: number;
  limit?: number;
  offset?: number;
}

export interface CreateMilestoneCheckInput {
  title: string;
  description?: string;
  /** Defaults to true on the server. */
  required?: boolean;
}

export interface CreateMilestoneInput {
  project_id: number;
  title: string;
  goal?: string;
  start_date?: string | null;
  target_date?: string | null;
  issue_ids?: number[];
  plan_ids?: number[];
  feature_ids?: number[];
  checks?: CreateMilestoneCheckInput[];
}

export interface UpdateMilestoneInput {
  title?: string;
  goal?: string;
  /** null clears; absent leaves. */
  start_date?: string | null;
  target_date?: string | null;
}

export interface MilestonePlanCandidate {
  id: number;
  identifier: string;
  title: string;
  status: string;
  /** The first step, in plan order, that points at this Issue. */
  step_id: number;
  step_title: string;
  /** False for a trashed Issue. Other projects' Issues are omitted. */
  eligible: boolean;
  reason?: string;
  /** Already in scope by any path. */
  in_scope: boolean;
  /** Already chosen from this Plan. */
  chosen: boolean;
}

export interface MilestonePlanPreview {
  plan_id: number;
  identifier: string;
  title: string;
  status: string;
  linked: boolean;
  issues: MilestonePlanCandidate[];
}

export interface RecordCheckResultInput {
  result: CheckResult;
  note?: string;
  /** http or https, at most 2048 characters. */
  url?: string | null;
  /** A file of this project, or the verifier's own unlinked upload. */
  attachment_id?: number | null;
}

export async function listMilestones(query: MilestoneListQuery = {}) {
  return request<Milestone[]>(`/milestones${queryString(query)}`);
}

export async function getMilestone(id: number) {
  return request<Milestone>(`/milestones/${id}`);
}

/** `identifier` is the full `{PROJECT}-MS-{n}`. */
export async function resolveMilestone(identifier: string) {
  return request<Milestone>(`/milestones/resolve/${encodeURIComponent(identifier)}`);
}

export async function createMilestone(input: CreateMilestoneInput, opts?: WriteOptions) {
  return request<Milestone>("/milestones", writeInit("POST", input, opts));
}

export async function updateMilestone(id: number, input: UpdateMilestoneInput) {
  return request<Milestone>(`/milestones/${id}`, writeInit("PUT", input));
}

export async function deleteMilestone(id: number) {
  return request<{ deleted: boolean }>(`/milestones/${id}`, { method: "DELETE" });
}

export async function listMilestoneActivity(id: number, limit = 100, offset = 0) {
  return request<ActivityFeed>(`/milestones/${id}/activity?limit=${limit}&offset=${offset}`);
}

export async function addMilestoneIssue(id: number, issueId: number) {
  return request<Milestone>(`/milestones/${id}/issues`, writeInit("POST", { issue_id: issueId }));
}

/** Takes the Issue out of scope by every path. */
export async function removeMilestoneIssue(id: number, issueId: number) {
  return request<Milestone>(`/milestones/${id}/issues/${issueId}`, { method: "DELETE" });
}

/** What adding a Plan would offer. Members only, never anonymous. */
export async function previewMilestonePlan(id: number, planId: number) {
  return request<MilestonePlanPreview>(`/milestones/${id}/plans/${planId}/preview`);
}

/** `issueIds` omitted takes every eligible step Issue, and only when the Plan
 *  is first linked. Pass the Issues the person chose from the preview. */
export async function addMilestonePlan(id: number, planId: number, issueIds?: number[]) {
  const body = issueIds === undefined ? { plan_id: planId } : { plan_id: planId, issue_ids: issueIds };
  return request<Milestone>(`/milestones/${id}/plans`, writeInit("POST", body));
}

export async function removeMilestonePlan(id: number, planId: number) {
  return request<Milestone>(`/milestones/${id}/plans/${planId}`, { method: "DELETE" });
}

/** Links the Feature and only the named Issues. Never its backlog. */
export async function addMilestoneFeature(id: number, featureId: number, issueIds: number[] = []) {
  return request<Milestone>(
    `/milestones/${id}/features`,
    writeInit("POST", { feature_id: featureId, issue_ids: issueIds }),
  );
}

export async function removeMilestoneFeature(id: number, featureId: number) {
  return request<Milestone>(`/milestones/${id}/features/${featureId}`, { method: "DELETE" });
}

/** Planned to active: records the starting scope once. 409 when not legal. */
export async function activateMilestone(id: number, opts?: WriteOptions) {
  return request<Milestone>(`/milestones/${id}/activate`, writeInit("POST", undefined, opts));
}

/** Active to completed. 409 naming the blocking checks while any required
 *  check is failed or pending. */
export async function completeMilestone(id: number, opts?: WriteOptions) {
  return request<Milestone>(`/milestones/${id}/complete`, writeInit("POST", undefined, opts));
}

export async function cancelMilestone(id: number, opts?: WriteOptions) {
  return request<Milestone>(`/milestones/${id}/cancel`, writeInit("POST", undefined, opts));
}

export async function getMilestoneCheck(id: number, checkId: number) {
  return request<MilestoneCheck>(`/milestones/${id}/checks/${checkId}`);
}

export async function createMilestoneCheck(id: number, input: CreateMilestoneCheckInput) {
  return request<Milestone>(`/milestones/${id}/checks`, writeInit("POST", input));
}

export async function updateMilestoneCheck(
  id: number,
  checkId: number,
  input: Partial<CreateMilestoneCheckInput>,
) {
  return request<Milestone>(`/milestones/${id}/checks/${checkId}`, writeInit("PUT", input));
}

/** Refused once the check has results. */
export async function deleteMilestoneCheck(id: number, checkId: number) {
  return request<Milestone>(`/milestones/${id}/checks/${checkId}`, { method: "DELETE" });
}

/** The caller is the verifier. Results are history: never edited. */
export async function recordMilestoneCheckResult(
  id: number,
  checkId: number,
  input: RecordCheckResultInput,
  opts?: WriteOptions,
) {
  return request<Milestone>(
    `/milestones/${id}/checks/${checkId}/results`,
    writeInit("POST", input, opts),
  );
}

// ── Home (LIF-237) ───────────────────────────────────────────
//
// The "My Work" landing dashboard reuses existing endpoints for almost
// everything (cross-project `listIssues`/`listPages` already filter to
// visible projects server-side when `project_id` is omitted — see
// LIF-197). The one new call is a cross-project pages fetch: `listPages`
// above always sends `project_id`, and there's no server-side `pinned`
// filter to combine with a cross-project scope, so Home fetches every
// visible page once and filters to `pinned` client-side. That's a single
// round trip regardless of project count (cheaper than one listPages()
// per project) and acceptable because `list_pages` has no row cap and
// real instances run a modest page count; revisit with a dedicated
// `?pinned=` filter if that stops holding.

export async function listAllPages() {
  return request<Page[]>("/pages");
}

/** `GET /api/home/overview` (LIF-507): Home's aggregates across every
 *  project the caller can see. Days are the caller's local days. */
export type AgeBucketKey = "week" | "month" | "quarter" | "half" | "older";

export interface AgeBucket {
  key: AgeBucketKey;
  total: number;
  urgent: number;
  high: number;
  medium: number;
  low: number;
  none: number;
  /** Todo, unassigned, unblocked and unclaimed. Backlog never counts. */
  agent_ready: number;
  /** Assigned to named people or marked for any person. */
  needs_human: number;
}

export interface DayCount {
  /** Local YYYY-MM-DD. */
  date: string;
  count: number;
}

export interface ProjectPulse {
  project_id: number;
  open: number;
  /** UTC timestamp of the project's latest audit entry. */
  last_activity: string | null;
}

export interface SinceSummary {
  agents_opened: number;
  agents_closed: number;
  people_opened: number;
  people_closed: number;
}

export interface HomeOverview {
  open_total: number;
  age_buckets: AgeBucket[];
  /** Ranked preview. Sum age_buckets.agent_ready for the full count. */
  agent_queue: (Pick<Issue, "id" | "project_id" | "identifier" | "title" | "priority" | "created_at" | "updated_at"> & { score: number })[];
  /** Open count at the end of each of the last 91 days, oldest first. */
  open_trend: DayCount[];
  projects: ProjectPulse[];
  /** Null unless the request named `since`. */
  since: SinceSummary | null;
  /** Issues the caller or their agents moved to done, last 84 days. */
  my_done: DayCount[];
  /** LIF-525: open issues under a live claim, most recently claimed first. */
  claims: ClaimedIssue[];
}

export interface ClaimedIssue {
  issue_id: number;
  project_id: number;
  identifier: string;
  title: string;
  status: string;
  priority: string;
  claim: IssueClaim;
}

/** With `projectId`, every aggregate covers that one project (the project
 *  overview); `projects` then holds at most its own pulse. */
export async function getHomeOverview(since: string | null, projectId?: number) {
  const params = new URLSearchParams({ tz: String(-new Date().getTimezoneOffset()) });
  if (since) params.set("since", since);
  if (projectId !== undefined) params.set("project_id", String(projectId));
  return request<HomeOverview>(`/home/overview?${params}`);
}

// ── Insights (LIF-240) ───────────────────────────────────────
//
// Per-project analytics tab. One endpoint returns the full payload —
// trend lines, current distributions, and a windowed actor rollup — so
// the route makes a single round trip regardless of `weeks`.

export interface WeekPoint {
  /** Monday (ISO week start), formatted YYYY-MM-DD. */
  week_start: string;
  count: number;
}

export interface PriorityCounts {
  urgent: number;
  high: number;
  medium: number;
  low: number;
  none: number;
  total: number;
}

export interface ModuleCount {
  module_id: number | null;
  /** "No module" when module_id is null. */
  name: string;
  count: number;
}

export interface InsightsPayload {
  /** The clamped week count this payload was computed over. */
  weeks: number;
  created_per_week: WeekPoint[];
  /** See the backend's `queries::insights` module doc for the exact
   *  closure-counting semantics (latest status transition per issue). */
  closed_per_week: WeekPoint[];
  status_counts: IssueStatusCounts;
  priority_counts: PriorityCounts;
  module_counts: ModuleCount[];
  /** Actor rollup scoped to the same `weeks` window as the trend lines
   *  (unlike ActorStat's all-time rollup on the Activity tab). */
  top_actors: ActorStat[];
}

export async function getInsights(projectId: number, weeks: number) {
  return request<InsightsPayload>(`/projects/${projectId}/insights?weeks=${weeks}`);
}

/** Only the interactive report needs the rows behind the aggregates. */
export interface InsightWeek {
  week_start: string;
  done: number;
  cancelled: number;
  issue_changes: number;
  page_changes: number;
  comment_changes: number;
  planning_changes: number;
  other_changes: number;
}

export interface IssueOutcome {
  issue_id: number;
  closed_at: string;
  /** First recorded Active to final Done. Cancellations have no duration. */
  elapsed_seconds: number | null;
}

export interface InsightsReport extends InsightsPayload {
  details: Pick<OverviewIndex, "issues" | "pages" | "work" | "relations"> & {
    through: string;
    weeks: InsightWeek[];
    outcomes: IssueOutcome[];
  };
}

export async function getInsightsReport(projectId: number, weeks: number) {
  return request<InsightsReport>(`/projects/${projectId}/insights?weeks=${weeks}&details=true`);
}

// ── Saved views (LIF-242) ─────────────────────────────────────
//
// Named filter/group/sort/display presets per project, personal to each
// user — no team-shared views. `config` is an opaque JSON string as far as
// this client and the backend are concerned; `web/src/lib/issues/views.ts`
// owns the actual `ViewConfig` shape and (de)serializes it.

export interface SavedView {
  id: number;
  project_id: number;
  user_id: number;
  name: string;
  /** Opaque JSON string — see `views.ts`'s `parseConfig` / `buildConfig`. */
  config: string;
  is_default: boolean;
  created_at: string;
  updated_at: string;
}

export interface CreateSavedViewInput {
  name: string;
  config: string;
  is_default?: boolean;
}

export interface UpdateSavedViewInput {
  name?: string;
  config?: string;
  is_default?: boolean;
}

/** Lists only the caller's own views (server-enforced ownership). */
export async function listSavedViews(projectId: number) {
  return request<SavedView[]>(`/projects/${projectId}/views`);
}

export async function createSavedView(projectId: number, input: CreateSavedViewInput) {
  return request<SavedView>(`/projects/${projectId}/views`, {
    method: "POST",
    body: JSON.stringify(input),
  });
}

export async function updateSavedView(
  projectId: number,
  viewId: number,
  input: UpdateSavedViewInput,
) {
  return request<SavedView>(`/projects/${projectId}/views/${viewId}`, {
    method: "PATCH",
    body: JSON.stringify(input),
  });
}

export async function deleteSavedView(projectId: number, viewId: number) {
  return request<{ deleted: boolean }>(`/projects/${projectId}/views/${viewId}`, {
    method: "DELETE",
  });
}

// ── Delta sync (LIF-439 server, LIF-442 client) ─────────────
//
// The two endpoints the per-project read model is built on. Row shapes live
// in lib/sync/types.ts rather than here, because they are the sync
// protocol's vocabulary, not the REST resources the rest of this file wraps.

/** Cold-start snapshot: every live issue and page in the project, skinny,
 *  plus the cursor to resume `/changes` from. */
export async function getProjectIndex(projectId: number) {
  return request<IndexSnapshot>(`/projects/${projectId}/index`, { cache: "no-store" });
}

/** Point-in-time additions to the index. Never persist these in sync
 *  storage: a lease may expire without a change to the issue row. */
export type GraphIndex = IndexSnapshot & { relations: ProjectRelation[] };
export type OverviewIndex = GraphIndex & {
  counts: IssueStatusCounts;
  work: Record<number, { blocked: boolean; waiting: boolean; claimed: boolean; ready: boolean; score: number }>;
};

export async function getOverviewIndex(projectId: number) {
  return request<OverviewIndex>(`/projects/${projectId}/index?view=overview`);
}

export async function getGraphIndex(projectId: number) {
  return request<GraphIndex>(`/projects/${projectId}/index?view=graph`);
}

/** Everything that changed above `since`, ascending by seq, tombstones
 *  included. Loop while `has_more`, feeding back the returned cursor. */
export async function getProjectChanges(
  projectId: number,
  since: number,
  limit?: number,
) {
  const params = new URLSearchParams({ since: String(since) });
  if (limit !== undefined) params.set("limit", String(limit));
  return request<ChangesPage>(`/projects/${projectId}/changes?${params}`, {
    cache: "no-store",
  });
}

// ── Agent activity (LIF-542) ─────────────────────────────────
//
// One read for the Agent activity page: per-bucket action counts, the bot
// roster with status and a per-agent series, and a recent feed. Buckets are
// aligned to the caller's local clock, so the request carries `tz` exactly
// like `getHomeOverview`. Status is absolute (last action under 10 minutes
// is active, under 60 idle), independent of the selected window.

export type AgentWindow = "1h" | "24h" | "7d";
export type AgentActionKind = "read" | "edit" | "create" | "close";
export type AgentStatus = "active" | "idle" | "inactive";

export interface AgentActionCounts {
  read: number;
  edit: number;
  create: number;
  close: number;
}

export interface AgentActivityBucket extends AgentActionCounts {
  /** Bucket start, RFC 3339 UTC. */
  start: string;
}

export interface AgentOwner {
  user_id: number;
  username: string;
  display_name: string;
}

export interface AgentSummary {
  user_id: number;
  username: string;
  display_name: string;
  /** Connected tool id (`opencode`, `claude-desktop`, `import-github`), for its mark. */
  tool_id: string | null;
  owner: AgentOwner | null;
  status: AgentStatus;
  /** Most recent visible action of any age, RFC 3339 UTC; null if never. */
  last_seen: string | null;
  counts: AgentActionCounts;
  /** Total actions per bucket, same length as `buckets`. */
  series: number[];
}

export interface AgentRecentItem {
  /** RFC 3339 UTC. */
  at: string;
  kind: AgentActionKind;
  agent: { user_id: number; display_name: string; owner_username?: string | null };
  entity_type: string;
  identifier: string | null;
  title: string | null;
  /** null | "comment" | "label" | "link" | "delete" | a field name. */
  detail: string | null;
  /** App hash route without '#', or null when the entity is gone. */
  route: string | null;
  /** Reads only: the MCP tool name. */
  tool: string | null;
}

export interface AgentActivity {
  window: AgentWindow;
  /** Server time, RFC 3339 UTC. */
  now: string;
  bucket_seconds: number;
  /** Oldest first; the last bucket contains `now`. */
  buckets: AgentActivityBucket[];
  totals: AgentActionCounts;
  active_count: number;
  agents: AgentSummary[];
  /** Newest first, at most 30. */
  recent: AgentRecentItem[];
}

export async function getAgentActivity(window: AgentWindow) {
  const params = new URLSearchParams({
    window,
    tz: String(-new Date().getTimezoneOffset()),
  });
  return request<AgentActivity>(`/agents/activity?${params}`);
}
