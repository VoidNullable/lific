// Why a project's records could not be read, for the pages that show them.

export interface LoadFailure {
  message: string;
  /** Deleted, or hidden from this reader. Trying again would not help. */
  missing: boolean;
  /** Another try is on its way. */
  retrying?: boolean;
}

/** The route error when the project list no longer names the project. */
export const PROJECT_NOT_FOUND = "Project not found";

/** Whether a response says the record is gone or hidden, not that the read
 *  went wrong. `null` is a dropped connection. */
export function isGone(status: number | null | undefined): boolean {
  return status === 403 || status === 404;
}

export function failureOf(res: { error: string; status: number | null }): LoadFailure {
  return { message: res.error, missing: isGone(res.status) };
}

/** What a route shows instead of its content: its own error first, then its
 *  read model's. Check it before the loading state, because a model that
 *  failed to start is still cold. */
export function projectFailure(
  error: string,
  model: { failure: LoadFailure | null } | null,
): LoadFailure | null {
  if (error) return { message: error, missing: error === PROJECT_NOT_FOUND };
  return model?.failure ?? null;
}
