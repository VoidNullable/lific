import React from "react";
import { useVideoConfig } from "remotion";
import { MONO } from "../fonts";
import { Crop, Field, GREEN, GREEN_DEEP, Headline, INK, Lific4, Lockup, Outline, Phone } from "./parts";
import { LIZZY, LIZZY_FOUR, LIZZY_OOPS, LIZZY_READING } from "./shapes";
import { lizzy, path } from "../../../site/lib/lizzy";

/*
 * The Lific 4.0 release images and the link preview. The screens in public/v4
 * are the real app, taken by e2e/shots/release.ts. e2e/shots/all.sh retakes
 * them and renders everything here.
 */

export const CARD_W = 1600;
export const CARD_H = 900;

// Names, descriptions and input schemas, tokenized with o200k_base.
const catalogs = [
  { version: "3.1.1", tools: 32, tokens: 6750 },
  { version: "4.0", tools: 34, tokens: 5776 },
];
const track = path([[0, 84], [1360, 84]], 1);

export const ToolsCard: React.FC = () => (
  <Field tone="indigo">
    <Headline size={110}>
      Two more MCP tools.
      <br />
      974 fewer tokens.
    </Headline>
    {catalogs.map(({ version, tools, tokens }, i) => {
      const length = (tokens / catalogs[0].tokens) * 1380;
      const top = 390 + i * 218;
      return (
        <React.Fragment key={version}>
          <Headline left={100} top={top} size={56}>
            {version} · {tools} tools
          </Headline>
          <Headline left={1138} top={top} size={56}>
            {tokens.toLocaleString("en-US")} tokens
          </Headline>
          <svg width="1408" height="140" style={{ position: "absolute", top: top + 54, left: 100 }}>
            <path d={lizzy(track, { size: 38, length, at: length })} fill={i ? "#fffef4" : "#342a59"} />
          </svg>
        </React.Fragment>
      );
    })}
  </Field>
);

export const Banner: React.FC<{ dark?: boolean }> = ({ dark = false }) => (
  <Field tone={dark ? "night" : "green"}>
    <Lific4
      width={CARD_W}
      height={CARD_H}
      span={1290}
      ink={dark ? "#F1F5F3" : INK}
      lizzy={dark ? GREEN : "#fff"}
    />
  </Field>
);

/** The square one: avatars, stickers, anything too small for the name. */
export const Emblem: React.FC = () => {
  const [l, t, r, b] = LIZZY_FOUR.box;
  const k = 760 / (r - l);
  return (
    <Field tone="green">
      <Outline
        shape={LIZZY_FOUR}
        x={(1024 - (r + l) * k) / 2}
        y={(1024 - (b + t) * k) / 2}
        scale={k}
        color="#fff"
      />
    </Field>
  );
};

// Every issue closed, one check failed: the work bar runs into a shut gate.
const PANEL_TOP = 366;

export const MilestoneCard: React.FC = () => (
  <Field tone="green">
    <Headline>
      Milestones stay open
      <br />
      until their checks pass
    </Headline>
    {/* Lizzy looks over the edge of the panel, which hides the rest of her. */}
    <div style={{ position: "absolute", inset: 0, height: PANEL_TOP + 30, overflow: "hidden" }}>
      <Outline shape={LIZZY} x={1672} y={6} scale={0.64} color="#fff" flip />
    </div>
    <Crop src="v4/gate.png" full={[592, 201]} view={[0, 0, 592, 201]} left={96} top={PANEL_TOP} width={1408} />
  </Field>
);

const Said: React.FC<{ color?: string; children: React.ReactNode }> = ({ color = "#e8eaf0", children }) => (
  <div style={{ color }}>{children}</div>
);

// The refusal is what the server answers, word for word.
export const AgentCard: React.FC = () => (
  <Field tone="indigo">
    <Headline>
      Agents can&rsquo;t skip
      <br />a failed check
    </Headline>
    <Outline shape={LIZZY_OOPS} x={1022} y={PANEL_TOP - 459 * 0.62} scale={0.62} color="#fff" />
    <div
      style={{
        position: "absolute",
        left: 96,
        top: PANEL_TOP,
        width: 1408,
        height: 478,
        boxSizing: "border-box",
        borderRadius: 32,
        background: "#0a0e14",
        boxShadow: "0 3px 6px rgba(19,15,36,0.2), 0 34px 70px rgba(19,15,36,0.36)",
        padding: "0 56px",
        fontFamily: MONO,
        fontSize: 37,
        lineHeight: 1.42,
        display: "flex",
        flexDirection: "column",
        justifyContent: "center",
        gap: 26,
      }}
    >
      <Said color="#8b93a3">
        &#9881; lific_manage_milestone
        <br />
        &nbsp;&nbsp;[action=complete, identifier=PAY-MS-1]
      </Said>
      <Said color="#ff8181">
        Conflict: PAY-MS-1 stays open until every required
        <br />
        check passes: PAY-MS-1-C1 (failed)
      </Said>
      <Said>
        C1 failed on replay 63: store 7 was credited twice.
        <br />
        I&rsquo;ll fix that first, then run the check again.
      </Said>
    </div>
  </Field>
);

export const InsightsCard: React.FC = () => (
  <Field tone="night">
    <Headline>
      See what moved
      <br />
      and what&rsquo;s stuck
    </Headline>
    <Crop src="v4/chart.png" full={[960, 1100]} view={[276, 186, 654, 196]} left={56} top={350} width={1448} radius={0} framed={false} />
    <Crop src="v4/chart.png" full={[960, 1100]} view={[276, 554, 654, 30]} left={56} top={802} width={1448} radius={0} framed={false} />
    {/* She sits on the chart's top line. */}
    <Outline shape={LIZZY_READING} x={1112} y={476 - 667 * 0.5} scale={0.5} color="#fff" />
  </Field>
);

// The same four projects, in the desktop's dock and the phone's bar.
export const DockCard: React.FC = () => (
  <Field tone="sage">
    <Crop src="v4/rail.png" full={[1100, 680]} view={[0, 0, 256, 510]} left={0} top={0} width={452} radius={0} shadow="30px 0 70px rgba(12,36,21,0.16)" />
    <Headline left={532} width={600} size={80} top={76}>
      Pinned projects follow you to your phone
    </Headline>
    <Outline shape={LIZZY} x={370} y={352} scale={0.6} color={GREEN_DEEP} />
    <Phone src="v4/projects.png" left={1172} top={42} width={376} />
  </Field>
);

/** What a link to Lific looks like: drawn for 1200 x 630, and grown to fit the
 *  other sizes (LificHero.png at 1920 x 1080, GitHub's preview at 1280 x 640). */
export const LinkPreview: React.FC = () => {
  const { width, height } = useVideoConfig();
  const k = width / 1200;
  const h = height / k;
  const dy = (h - 630) / 2;
  return (
    <Field tone="green">
      <div style={{ position: "absolute", width: 1200, height: h, transform: `scale(${k})`, transformOrigin: "0 0" }}>
        <Lockup x={68} y={190 + dy} size={150} ink={INK} lizzy="#fff" />
        <Headline left={72} top={262 + dy} size={47} width={440}>
          An issue tracker for you and your prolific agents
        </Headline>
        <Headline left={72} top={h - 90} size={30}>
          lific.dev
        </Headline>
        <Crop src="v4/overview.png" full={[1360, 850]} view={[0, 0, 1360, 850]} left={560} top={84 + dy} width={1080} radius={18} />
      </div>
    </Field>
  );
};
