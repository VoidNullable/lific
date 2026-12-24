import React from "react";
import { AbsoluteFill, Img, staticFile } from "remotion";
import { DISPLAY } from "../fonts";
import { LIZZY, LIZZY_FOUR, WORDMARK, type Shape } from "./shapes";

/** The icon's green, corner to corner, and the inks that sit on it. */
export const GREEN = "#57FA56";
export const GREEN_DEEP = "#4CD748";
export const INK = "#0C2415";
export const NIGHT = "#0D1110";
export const INDIGO = "#9287D7";
export const SAGE = "#E4EEE8";

export type Tone = "green" | "indigo" | "night" | "sage";

const FIELDS: Record<Tone, { background: string; ink: string }> = {
  green: {
    background: `linear-gradient(to bottom right, ${GREEN}, ${GREEN_DEEP})`,
    ink: INK,
  },
  indigo: { background: INDIGO, ink: "#130F24" },
  night: { background: NIGHT, ink: "#F1F5F3" },
  sage: { background: SAGE, ink: INK },
};

export const Field: React.FC<{ tone: Tone; children: React.ReactNode }> = ({
  tone,
  children,
}) => (
  <AbsoluteFill
    style={{
      background: FIELDS[tone].background,
      color: FIELDS[tone].ink,
      overflow: "hidden",
    }}
  >
    {children}
  </AbsoluteFill>
);

/** One of the outlines, placed by its own origin at (x, y). */
export const Outline: React.FC<{
  shape: Shape;
  x: number;
  y: number;
  scale: number;
  color: string;
  flip?: boolean;
}> = ({ shape, x, y, scale, color, flip = false }) => {
  const [left, top, right, bottom] = shape.box;
  const width = (right - left) * scale;
  return (
    <svg
      viewBox={`${left} ${top} ${right - left} ${bottom - top}`}
      width={width}
      height={(bottom - top) * scale}
      style={{
        position: "absolute",
        left: flip ? x - right * scale : x + left * scale,
        top: y + top * scale,
        transform: flip ? "scaleX(-1)" : undefined,
        overflow: "visible",
      }}
    >
      <path d={shape.d} fill={color} fillRule="evenodd" />
    </svg>
  );
};

/** "Lific" with Lizzy as its 4: the bar stands on the baseline and the tail
 *  hangs below it. Centered in the frame. */
export const Lific4: React.FC<{
  width: number;
  height: number;
  /** How wide the pair is. */
  span: number;
  ink: string;
  lizzy: string;
}> = ({ width, height, span, ink, lizzy }) => {
  const SIZE = 460;
  const FOUR = 0.8;
  const GAP = 46;
  const word = (WORDMARK.box[2] * SIZE) / 1000;
  const [l, t, r, b] = LIZZY_FOUR.box;
  const full = word + GAP + (r - l) * FOUR;
  const k = span / full;
  const drop = -52;
  const top = (drop + t * FOUR) * k;
  const bottom = (drop + b * FOUR) * k;
  const x = (width - span) / 2;
  const base = (height - (bottom - top)) / 2 - top;
  return (
    <>
      <Outline shape={WORDMARK} x={x} y={base} scale={(SIZE / 1000) * k} color={ink} />
      <Outline
        shape={LIZZY_FOUR}
        x={x + (word + GAP - l * FOUR) * k}
        y={base + drop * k}
        scale={FOUR * k}
        color={lizzy}
      />
    </>
  );
};

/** The logo beside the wordmark. `size` is the wordmark's font size. */
export const Lockup: React.FC<{
  x: number;
  y: number;
  size: number;
  ink: string;
  lizzy: string;
}> = ({ x, y, size, ink, lizzy }) => {
  const [l, t, r, b] = LIZZY.box;
  // Lizzy stands a little taller than the letters, tail on the baseline.
  const k = (size * 0.98) / (b - t);
  return (
    <>
      <Outline shape={LIZZY} x={x - l * k} y={y - b * k + size * 0.13} scale={k} color={lizzy} />
      <Outline shape={WORDMARK} x={x + (r - l) * k + size * 0.2} y={y} scale={size / 1000} color={ink} />
    </>
  );
};

export const Headline: React.FC<{
  size?: number;
  left?: number;
  top?: number;
  width?: number;
  children: React.ReactNode;
}> = ({ size = 104, left = 96, top = 84, width, children }) => (
  <div
    style={{
      position: "absolute",
      left,
      top,
      width,
      fontFamily: DISPLAY,
      fontWeight: 700,
      fontSize: size,
      lineHeight: 1.02,
      letterSpacing: "-0.035em",
    }}
  >
    {children}
  </div>
);

/** A 390 x 790 phone capture in a plain handset with a status bar. */
export const Phone: React.FC<{
  src: string;
  left: number;
  top: number;
  width: number;
  chrome?: string;
  ink?: string;
}> = ({ src, left, top, width, chrome = "#FBFDFC", ink = INK }) => {
  const k = width / 412;
  return (
    <div
      style={{
        position: "absolute",
        left,
        top,
        width: 412,
        transform: `scale(${k})`,
        transformOrigin: "0 0",
        padding: 11,
        boxSizing: "border-box",
        borderRadius: 60,
        background: "#0b0d0c",
        boxShadow: "0 4px 8px rgba(12,36,21,0.18), 0 40px 80px rgba(12,36,21,0.32)",
      }}
    >
      <div style={{ borderRadius: 49, overflow: "hidden", background: chrome }}>
        <div
          style={{
            position: "relative",
            height: 42,
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            padding: "0 30px",
            fontFamily: DISPLAY,
            fontWeight: 600,
            fontSize: 16,
            color: ink,
          }}
        >
          <span>9:06</span>
          <span style={{ position: "absolute", left: "50%", top: 14, width: 14, height: 14, marginLeft: -7, borderRadius: 7, background: "#050606" }} />
          <span style={{ width: 26, height: 12, border: `1.5px solid ${ink}`, borderRadius: 4, padding: 1.5, boxSizing: "border-box" }}>
            <span style={{ display: "block", width: "78%", height: "100%", borderRadius: 1.5, background: ink }} />
          </span>
        </div>
        <Img src={staticFile(src)} style={{ display: "block", width: 390, height: 790 }} />
      </div>
    </div>
  );
};

/** Part of a capture. `view` is the region to show, in the capture's CSS
 *  pixels; `full` is the capture's whole CSS size. */
export const Crop: React.FC<{
  src: string;
  full: [number, number];
  view: [number, number, number, number];
  left: number;
  top: number;
  width: number;
  radius?: number;
  framed?: boolean;
  shadow?: string;
}> = ({ src, full, view, left, top, width, radius = 32, framed = true, shadow }) => {
  const [vx, vy, vw, vh] = view;
  const k = width / vw;
  return (
    <div
      style={{
        position: "absolute",
        left,
        top,
        width,
        height: vh * k,
        borderRadius: radius,
        overflow: "hidden",
        boxShadow:
          shadow ??
          (framed
            ? "0 3px 6px rgba(12,36,21,0.16), 0 34px 70px rgba(12,36,21,0.30)"
            : undefined),
      }}
    >
      <Img
        src={staticFile(src)}
        style={{
          position: "absolute",
          left: -vx * k,
          top: -vy * k,
          width: full[0] * k,
          height: full[1] * k,
          maxWidth: "none",
        }}
      />
    </div>
  );
};
