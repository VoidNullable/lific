import React from "react";
import { Composition, Still } from "remotion";
import { Ad } from "./Ad";
import { AdB, TOTAL_FRAMES_B } from "./AdB";
import {
  BoardLoop,
  BOARD_LOOP_W,
  BOARD_LOOP_H,
  BOARD_LOOP_FRAMES,
} from "./BoardLoop";
import {
  PlanSync,
  PLAN_SYNC_W,
  PLAN_SYNC_H,
  PLAN_SYNC_FRAMES,
} from "./PlanSync";
import {
  EveryoneSplit,
  EVERYONE_SPLIT_W,
  EVERYONE_SPLIT_H,
  EVERYONE_SPLIT_FRAMES,
} from "./EveryoneSplit";
import {
  AgentsStill,
  AGENTS_STILL_W,
  AGENTS_STILL_H,
  AGENTS_STILL_FRAMES,
} from "./AgentsStill";
import { TeamsStill, TEAMS_STILL_W, TEAMS_STILL_H } from "./TeamsStill";
import { HumansStill, HUMANS_STILL_W, HUMANS_STILL_H } from "./HumansStill";
import {
  AgentCard,
  Banner,
  CARD_H,
  CARD_W,
  DockCard,
  Emblem,
  InsightsCard,
  LinkPreview,
  MilestoneCard,
} from "./brand/Release4";
import { Slither, SLITHER_FPS, SLITHER_FRAMES } from "./brand/Slither";
import {
  README_HERO_H,
  README_HERO_PHONE_H,
  README_MILESTONE_H,
  README_MILESTONE_PHONE_H,
  README_PHONE_W,
  README_W,
  ReadmeHero,
  ReadmeHeroPhone,
  ReadmeMilestone,
  ReadmeMilestonePhone,
} from "./brand/Readme";
import { TOTAL_FRAMES } from "./timing";
import { FPS, WIDTH, HEIGHT } from "./theme";
import "./index.css";

export const RemotionRoot: React.FC = () => {
  return (
    <>
      <Composition
        id="Ad"
        component={Ad}
        durationInFrames={TOTAL_FRAMES}
        fps={FPS}
        width={WIDTH}
        height={HEIGHT}
      />
      {/* Ad B: 44s retention-data variant (agent-memory wedge) */}
      <Composition
        id="AdB"
        component={AdB}
        durationInFrames={TOTAL_FRAMES_B}
        fps={FPS}
        width={WIDTH}
        height={HEIGHT}
      />
      {/* Landing-page board loop: bunx remotion render BoardLoop ../site/public/board-loop.mp4 */}
      <Composition
        id="BoardLoop"
        component={BoardLoop}
        durationInFrames={BOARD_LOOP_FRAMES}
        fps={FPS}
        width={BOARD_LOOP_W}
        height={BOARD_LOOP_H}
      />
      {/* Landing-page plan-sync loop: bunx remotion render PlanSync ../site/public/plan-sync.mp4 */}
      <Composition
        id="PlanSync"
        component={PlanSync}
        durationInFrames={PLAN_SYNC_FRAMES}
        fps={FPS}
        width={PLAN_SYNC_W}
        height={PLAN_SYNC_H}
      />
      {/* Landing-page "For everyone" still: see the freeze prop in EveryoneSplit.tsx for the render and crop commands */}
      <Composition
        id="EveryoneSplit"
        component={EveryoneSplit}
        durationInFrames={EVERYONE_SPLIT_FRAMES}
        fps={FPS}
        width={EVERYONE_SPLIT_W}
        height={EVERYONE_SPLIT_H}
      />
      {/* Landing-page "For agents" still: render and crop commands in AgentsStill.tsx */}
      <Composition
        id="AgentsStill"
        component={AgentsStill}
        durationInFrames={AGENTS_STILL_FRAMES}
        fps={FPS}
        width={AGENTS_STILL_W}
        height={AGENTS_STILL_H}
      />
      {/* Landing-page "For teams" still: render and crop commands in TeamsStill.tsx */}
      <Still
        id="TeamsStill"
        component={TeamsStill}
        width={TEAMS_STILL_W}
        height={TEAMS_STILL_H}
      />
      {/* Landing-page "For humans" still: render and crop commands in HumansStill.tsx */}
      <Still
        id="HumansStill"
        component={HumansStill}
        width={HUMANS_STILL_W}
        height={HUMANS_STILL_H}
      />
      {/* The 4.0 release images */}
      <Still id="Banner4" component={Banner} width={CARD_W} height={CARD_H} defaultProps={{ dark: false }} />
      <Composition
        id="Loop4"
        component={Slither}
        durationInFrames={SLITHER_FRAMES}
        fps={SLITHER_FPS}
        width={CARD_W}
        height={CARD_H}
        defaultProps={{ width: CARD_W, height: CARD_H, span: 1290 }}
      />
      <Still id="Emblem4" component={Emblem} width={1024} height={1024} />
      <Still id="Milestones4" component={MilestoneCard} width={CARD_W} height={CARD_H} />
      <Still id="Agents4" component={AgentCard} width={CARD_W} height={CARD_H} />
      <Still id="Insights4" component={InsightsCard} width={CARD_W} height={CARD_H} />
      <Still id="Dock4" component={DockCard} width={CARD_W} height={CARD_H} />
      {/* The README's pictures, wide and for phones */}
      <Still id="ReadmeHero" component={ReadmeHero} width={README_W} height={README_HERO_H} />
      <Still id="ReadmeHeroPhone" component={ReadmeHeroPhone} width={README_PHONE_W} height={README_HERO_PHONE_H} />
      <Still id="ReadmeMilestone" component={ReadmeMilestone} width={README_W} height={README_MILESTONE_H} />
      <Still id="ReadmeMilestonePhone" component={ReadmeMilestonePhone} width={README_PHONE_W} height={README_MILESTONE_PHONE_H} />
      {/* og.png, LificHero.png and GitHub's social preview */}
      <Still id="LinkPreview" component={LinkPreview} width={1200} height={630} />
    </>
  );
};
