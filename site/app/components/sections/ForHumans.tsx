/* eslint-disable @next/next/no-img-element */
import { Reveal } from "../Reveal";
import { SectionTitle, Body, Window } from "../landing";

export function ForHumans() {
  return (
    <section className="band mt-[clamp(8rem,18vh,11rem)] py-[clamp(3.5rem,8vh,5.5rem)]">
      <Reveal>
        <SectionTitle>humans</SectionTitle>
        <Body className="mt-8">See what needs you. Ignore the rest.</Body>
      </Reveal>
      <Reveal delay={100} className="mt-9 min-w-0">
        {/* Home in the browser and the same morning on a phone, both taken
            from the running app by e2e/shots/landing.ts. From md up the phone
            hangs off the window's lower right corner; below md it stacks
            under the window, before the caption. */}
        <div className="grid min-w-0 md:grid-cols-[minmax(0,1fr)_auto] md:items-start xl:-mr-16">
          <div className="contents md:block md:min-w-0">
            <Window title="localhost:3456" className="min-w-0">
              <img
                src="/humans-home.webp"
                width={2048}
                height={1768}
                loading="lazy"
                alt="Lific Home in the morning, greeting Blake. Needs you lists APP-51 Pick the launch date as assigned to him, APP-52 Sign the vendor contract as for anyone, and APP-44 Approve retry limits as waiting on him. Beside it, the agent queue ranks three issues agents can take, and Claimed now shows Blake's OpenCode holding APP-43 for another hour. Below, charts of open work by age and over the last 90 days."
                className="block h-auto w-full"
              />
            </Window>
            <p className="order-3 mt-3 text-caption text-text-faint">
              Your agent asks with a checklist. You tick one from your phone.
            </p>
          </div>
          <img
            src="/humans-phone.webp"
            width={696}
            height={1388}
            loading="lazy"
            alt="APP-51 Pick the launch date on a phone. The agent's checklist offers Jan 12 (after the beta), Jan 19 (gives docs a week) and Feb 2, with Jan 19 ticked. The Activity tab shows Blake edited the description just now via web, after his OpenCode agent opened the issue and assigned it to him via mcp."
            className="relative z-10 order-2 mx-auto mt-6 block h-auto w-[220px] max-w-none drop-shadow-[0_24px_40px_rgb(0_0_0/0.55)] md:-ml-4 md:mt-[calc((100vw-3rem)*0.22)] md:w-[250px] lg:-ml-6 lg:mt-[213px] lg:w-[300px] xl:mt-[229px]"
          />
        </div>
      </Reveal>
    </section>
  );
}
