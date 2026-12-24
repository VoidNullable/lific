import React from "react";
import { AbsoluteFill } from "remotion";
import { Crop, Field, Headline, INK, Lockup, Outline, type Tone } from "./parts";
import { LIZZY } from "./shapes";

/*
 * The README's pictures, each drawn twice: wide, and for phones. GitHub puts
 * them on a white or a near-black page, so the corners are rounded and
 * see-through. e2e/shots/landing.ts takes the Home screens and
 * e2e/shots/release.ts the milestone's; e2e/shots/all.sh renders everything.
 */

export const README_W = 1680;
export const README_PHONE_W = 1080;

const Rounded: React.FC<{ tone: Tone; phone?: boolean; children: React.ReactNode }> = ({ tone, phone = false, children }) => (
  <AbsoluteFill style={{ borderRadius: phone ? 40 : 32, overflow: "hidden" }}>
    <Field tone={tone}>{children}</Field>
  </AbsoluteFill>
);

export const README_HERO_H = 940;

export const ReadmeHero: React.FC = () => (
  <Rounded tone="green">
    <Lockup x={72} y={176} size={148} ink={INK} lizzy="#fff" />
    {/* Level with the agents' column of the page below it. */}
    <Headline left={924} top={76} size={52} width={700}>
      An issue tracker for you and your prolific agents
    </Headline>
    <Crop src="v4/home.png" full={[1100, 700]} view={[0, 0, 1100, 560]} left={72} top={252} width={1536} radius={24} />
  </Rounded>
);

export const README_HERO_PHONE_H = 1600;

export const ReadmeHeroPhone: React.FC = () => (
  <Rounded tone="green" phone>
    <Lockup x={68} y={186} size={160} ink={INK} lizzy="#fff" />
    <Headline left={72} top={254} size={80} width={940}>
      An issue tracker for you and your prolific agents
    </Headline>
    <Crop src="v4/home-phone.png" full={[390, 1100]} view={[0, 0, 390, 700]} left={68} top={472} width={944} radius={36} />
  </Rounded>
);

export const README_MILESTONE_H = 600;
const PANEL = { left: 652, top: 206, width: 956 };

export const ReadmeMilestone: React.FC = () => (
  <Rounded tone="indigo">
    <Headline left={72} top={225} size={72} width={540}>
      Milestones stay open until their checks pass
    </Headline>
    {/* Lizzy looks over the edge of the panel, which hides the rest of her. */}
    <div style={{ position: "absolute", inset: 0, height: PANEL.top + 30, overflow: "hidden" }}>
      <Outline shape={LIZZY} x={1700} y={-30} scale={0.5} color="#fff" flip />
    </div>
    <Crop src="v4/gate.png" full={[592, 201]} view={[0, 0, 592, 201]} {...PANEL} radius={24} />
  </Rounded>
);

export const README_MILESTONE_PHONE_H = 1090;

export const ReadmeMilestonePhone: React.FC = () => (
  <Rounded tone="indigo" phone>
    <Headline left={72} top={64} size={92} width={860}>
      Milestones stay open until their checks pass
    </Headline>
    <div style={{ position: "absolute", inset: 0, height: 460, overflow: "hidden" }}>
      <Outline shape={LIZZY} x={1080} y={190} scale={0.5} color="#fff" flip />
    </div>
    <Crop src="v4/gate-phone.png" full={[390, 244]} view={[0, 0, 390, 244]} left={68} top={430} width={944} radius={36} />
  </Rounded>
);
