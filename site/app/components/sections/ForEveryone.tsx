/* eslint-disable @next/next/no-img-element */
import { Reveal } from "../Reveal";
import { SectionTitle, Body, Window } from "../landing";

export function ForEveryone() {
  return (
    <section className="band mt-[clamp(8rem,18vh,11rem)] py-[clamp(3.5rem,8vh,5.5rem)]">
      <Reveal>
        <SectionTitle>everyone</SectionTitle>
        <Body className="mt-8">
          Feel less like a prompter and more like a director.
        </Body>
      </Reveal>
      <Reveal delay={100} className="mt-9 min-w-0">
        {/* One frozen moment, three windows: the agent's session, the
            board in the browser, and the project activity that records
            both. The session is cut from the EveryoneSplit composition in
            promo/; the board and the activity are the running app, taken by
            e2e/shots/landing.ts with the board cropped to the session's
            shape. */}
        <div className="grid min-w-0 gap-4 md:grid-cols-[703fr_1029fr]">
          <Window title="opencode · ~/dev/app" className="min-w-0">
            <img
              src="/everyone-agent.webp"
              width={703}
              height={502}
              loading="lazy"
              alt="An agent session: lific_get_plan, then the reply 'APP-43 is next on the plan. Starting it.', then lific_update_issue setting APP-43 to active"
              className="block h-auto w-full max-md:h-[150px] max-md:object-cover max-md:object-left-top"
            />
          </Window>
          {/* The board and the activity scroll sideways on phones so the
              text stays legible. */}
          <Window title="localhost:3456/#/APP/board" className="min-w-0">
            <div className="overflow-x-auto">
              <img
                src="/everyone-board.webp"
                width={1800}
                height={878}
                loading="lazy"
                alt="The Lific board, Todo, Active and Done: APP-43 Retry with exponential backoff went Active 3 minutes ago, and APP-51 Pick the launch date sits at the top of Done, closed by Blake just now. In Todo, APP-44 Approve retry limits waits on @blake."
                className="block h-auto w-full max-md:min-w-[640px]"
              />
            </div>
          </Window>
        </div>
        <Window title="APP · activity" className="mt-4 min-w-0">
          <div className="overflow-x-auto">
            <img
              src="/everyone-activity.webp"
              width={2476}
              height={308}
              loading="lazy"
              alt="Today's activity, newest first: Blake closed APP-51 Pick the launch date and edited its description, both just now; Blake's OpenCode, an agent, moved APP-43 Retry with exponential backoff to Active 3 minutes ago. Beside it, the busiest actors: Blake's OpenCode, via mcp, and Blake, via web."
              className="block h-auto w-full max-md:min-w-[900px]"
            />
          </div>
        </Window>
        <p className="mt-3 text-caption text-text-faint">
          Two people&apos;s worth of work. One of them is an agent.
        </p>
      </Reveal>
    </section>
    
    
  );
}
