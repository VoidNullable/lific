import React from "react";
import { Composition, Still } from "remotion";
import { Ad } from "./Ad";
import { AdB, TOTAL_FRAMES_B } from "./AdB";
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
  ToolsCard,
} from "./brand/Release4";
import { NightBanner } from "./brand/Meadow";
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
      {/* The 4.0 release images */}
      <Still id="Banner4" component={Banner} width={CARD_W} height={CARD_H} defaultProps={{ dark: false }} />
      <Still id="Night4" component={NightBanner} width={CARD_W} height={CARD_H} />
      <Still id="Tools4" component={ToolsCard} width={CARD_W} height={CARD_H} />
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
