"use client";

import { useEffect, useRef, type RefObject } from "react";

/** Whether the visitor asked for less motion. */
export const still = () => matchMedia("(prefers-reduced-motion: reduce)").matches;

/** Runs `draw` before every frame while `target` is on screen, never with reduced motion. */
export function useFrames(target: RefObject<Element | null>, draw: (seconds: number, step: number) => void) {
  const latest = useRef(draw);
  useEffect(() => {
    latest.current = draw;
  });
  useEffect(() => {
    const element = target.current;
    if (!element || still()) return;
    let id = 0;
    let last = 0;
    const tick = (now: number) => {
      // A background tab or a slow frame must not make anything jump.
      latest.current(now / 1000, Math.min(0.05, (now - last) / 1000));
      last = now;
      id = requestAnimationFrame(tick);
    };
    const seen = new IntersectionObserver(([entry]) => {
      cancelAnimationFrame(id);
      if (!entry.isIntersecting) return;
      last = performance.now();
      id = requestAnimationFrame(tick);
    });
    seen.observe(element);
    return () => {
      seen.disconnect();
      cancelAnimationFrame(id);
    };
  }, [target]);
}

/** Runs `begin` once, when `share` of `target` has scrolled into view. */
export function useOnce(target: RefObject<Element | null>, share: number, begin: () => void) {
  const latest = useRef(begin);
  useEffect(() => {
    latest.current = begin;
  });
  useEffect(() => {
    const element = target.current;
    if (!element) return;
    const seen = new IntersectionObserver(
      ([entry]) => {
        if (!entry.isIntersecting) return;
        seen.disconnect();
        latest.current();
      },
      { threshold: share },
    );
    seen.observe(element);
    return () => seen.disconnect();
  }, [target, share]);
}

/** Moves `from` towards `to`, faster the further away it is. */
export const ease = (from: number, to: number, rate: number, step: number) => from + (to - from) * (1 - Math.exp(-rate * step));

/** How open her eye is: shut for a moment every `every` seconds. */
export const blink = (seconds: number, every: number) => {
  const at = (seconds % every) / 0.16;
  return at < 1 ? Math.abs(1 - 2 * at) : 1;
};
