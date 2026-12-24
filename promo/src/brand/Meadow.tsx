import React from "react";
import { AbsoluteFill } from "remotion";
import { Lific4 } from "./parts";

export const MOONLIGHT = "#f4f6e9";
export const LIZZY_GREEN = "#64d973";

/** The homepage meadow, composed around the release mark. The poster and
 * animation share this layer, including the clear space for Lizzy's exit. */
export const Meadow: React.FC = () => (
  <AbsoluteFill>
    <svg viewBox="0 0 1600 900" width="100%" height="100%">
      <defs>
        <path id="spark" d="M0 -13C1 -4 2 -2 9 0C2 1 1 3 0 13C-1 3 -2 1 -9 0C-2 -2 -1 -4 0 -13Z" />
        <g id="flower">
          <path fill="none" stroke="#7cbc87" strokeWidth="5" d="M0 0Q-8 54 19 145" />
          <path fill="#59a979" d="M8 101Q-51 78 -47 45Q-5 53 8 101M9 112Q10 52 71 28Q69 81 9 112" />
          <path fill="#fff8d9" d="M0 -8C-26 -53 24 -46 9 -10C52 -39 47 10 13 3C51 32 4 41 4 12C-7 53 -41 24 -10 7C-57 15 -34 -28 0 -8Z" />
          <circle r="10" fill="#f6bb46" />
        </g>
      </defs>
      <path fill="#102325" d="M0 0h1600v900H0z" />
      <path fill="#fff1bd" d="M1437 73C1420 116 1455 164 1501 157C1473 206 1397 191 1387 140C1381 106 1407 78 1437 73Z" />
      <g fill="#fff1bd">
        <use href="#spark" transform="translate(202 166) scale(1.2)" />
        <use href="#spark" transform="translate(761 137) scale(.8)" />
        <use href="#spark" transform="translate(1309 192)" />
        <use href="#spark" transform="translate(864 681)" />
        <use href="#spark" transform="translate(1479 632) scale(1.3)" />
      </g>
      <g fill="#accabd">
        <circle cx="86" cy="336" r="3" />
        <circle cx="284" cy="100" r="3" />
        <circle cx="580" cy="196" r="3.5" />
        <circle cx="921" cy="100" r="3" />
        <circle cx="1210" cy="138" r="2.5" />
        <circle cx="1514" cy="318" r="3" />
        <circle cx="1340" cy="719" r="3" />
        <circle cx="740" cy="706" r="3" />
        <circle cx="331" cy="650" r="2.5" />
        <circle cx="147" cy="565" r="3" />
      </g>
      <path fill="#1d403e" d="M0 616C412 638 639 930 1130 785Q1496 677 1600 710V900H0Z" />
      <path fill="#265548" d="M0 808C278 662 659 828 1045 823C1260 820 1407 695 1600 661V900H0Z" />
      <path fill="#34715b" d="M0 736Q211 787 490 847T1070 866Q1470 786 1600 810V900H0Z" />
      <use href="#flower" transform="translate(115 786) rotate(-12) scale(1.15)" />
      <use href="#flower" transform="translate(289 846) rotate(15) scale(.67)" />
      <use href="#flower" transform="translate(1472 785) rotate(17) scale(1.25)" />
      <use href="#flower" transform="translate(1347 854) rotate(-7) scale(.64)" />
      <path fill="none" stroke="#a49fbb" strokeLinecap="round" strokeWidth="3.5" strokeDasharray="4 12" d="M-8 367C61 319 63 195 108 247S53 290 106 205Q135 162 111 120" />
      <g transform="translate(100 95) rotate(-25) scale(1.15)">
        <path fill="#a495ef" d="M-1 1C-54 -45 -51 26 -22 13C-47 47 2 38 -1 1Z" />
        <path fill="#c9bdfd" d="M1 3C55 -54 52 24 20 14C46 45 2 42 1 3Z" />
        <path d="M0 19Q-3 -9 11 -12M0 3Q0 -9 -9 -12" fill="none" stroke="#eee9ff" strokeWidth="3" strokeLinecap="round" />
      </g>
    </svg>
  </AbsoluteFill>
);

export const NightBanner: React.FC = () => (
  <AbsoluteFill>
    <Meadow />
    <Lific4 width={1600} height={900} span={1290} ink={MOONLIGHT} lizzy={LIZZY_GREEN} />
  </AbsoluteFill>
);
