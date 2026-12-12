// GitHub #122: two people's agents often share a display name ("Claude
// Code"), so wherever an agent is named, its owner's username goes in front:
// "alice's Claude Code". The server sends the owner only for an agent that
// has one, so a person, an ownerless agent or an imported author passes
// through unchanged. Display only: settings and filters keep the raw names.

/** "Blake's" for the owner line; "James'" for a name ending in s. */
export function possessive(name: string): string {
  return /s$/i.test(name) ? `${name}'` : `${name}'s`;
}

/** `name` with its owner in front when there is one: "alice's Claude Code". */
export function ownedName(name: string, owner: string | null | undefined): string {
  const who = owner?.trim();
  return who ? `${possessive(who)} ${name}` : name;
}
