/* eslint-disable @next/next/no-img-element */
import { Reveal } from "../Reveal";
import Link from "next/link";
import { SectionTitle, Body, Window } from "../landing";

// Project roles, as projects.mdx defines them. Each includes the ones below.
const ROLES = [
  {
    name: "Lead",
    line: "Manages members and settings, and decides whether the project is public.",
  },
  {
    name: "Maintainer",
    line: "Creates and edits issues, pages and plans, and checks off plan steps.",
  },
  {
    name: "Viewer",
    line: "Reads everything in the project and can comment.",
  },
];

export function ForTeams() {
  return (
    <section className="mt-[clamp(8rem,18vh,11rem)]">
      <Reveal>
        <SectionTitle>teams</SectionTitle>
        <Body className="mt-8">Every change has a name.</Body>
      </Reveal>

      <Reveal delay={100} className="mt-9 min-w-0">
        {/* One morning on APP: the issue page that records who closed
            APP-42 and how, beside the plan that closing it advanced. Both
            are the running app, taken by e2e/shots/landing.ts at one
            height, so the column ratio keeps the windows level. */}
        <div className="grid min-w-0 gap-4 md:grid-cols-[1404fr_1244fr]">
          <Window title="APP-42 · Conflict resolution" className="min-w-0">
            <img
              src="/teams-activity.webp"
              width={1404}
              height={936}
              loading="lazy"
              alt="APP-42 activity, newest first: OpenCode (agent) changed status from Active to Done and auto-completed a step (issue closed), both via mcp; Cursor (agent) changed the description via mcp; Ada changed priority from Medium to High via web; OpenCode changed status from Todo to Active via mcp; Blake added the plan step via web. Below, a comment from OpenCode marked Verification: cargo test: 412 passed, 0 failed."
              className="block h-auto w-full"
            />
          </Window>
          <Window title="APP-PLAN-2 · Ship offline sync" className="min-w-0">
            <img
              src="/teams-plan.webp"
              width={1244}
              height={936}
              loading="lazy"
              alt="Plan APP-PLAN-2, Ship offline sync, 5 of 7 steps done: schema migration (via APP-39), write-ahead op queue (via APP-40) and conflict resolution (via APP-42) with both its sub-steps are checked off; retry with exponential backoff, linked to APP-43 which is active, and feature flag and rollout notes are still open"
              className="block h-auto w-full"
            />
          </Window>
        </div>
      </Reveal>

      <Reveal delay={150}>
        <ul className="mt-9 grid max-w-4xl md:grid-cols-3 md:gap-x-8">
          {ROLES.map((r) => (
            <li
              key={r.name}
              className="border-t border-border/60 py-4 text-body leading-relaxed max-md:last:border-b"
            >
              <p className="font-medium text-text">{r.name}</p>
              <p className="mt-0.5 text-text-faint">{r.line}</p>
            </li>
          ))}
        </ul>
        <Body className="mt-6">
          <Link href="/docs/agent-setup" className="underline underline-offset-4">
            Give each tool its own bot account
          </Link>{" "}
          to see which one changed an issue and revoke its access separately.
        </Body>
      </Reveal>
    </section>
  );
}
