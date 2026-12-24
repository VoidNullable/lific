"use client";

import { useEffect, useRef } from "react";

/** Marks the page once it has scrolled, so the header can leave the green for a bar of its own. */
export function Docked() {
  const top = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    const mark = top.current!;
    const seen = new IntersectionObserver(([entry]) => {
      mark.parentElement!.toggleAttribute("data-docked", !entry.isIntersecting);
    });
    seen.observe(mark);
    return () => seen.disconnect();
  }, []);
  return <span ref={top} className="docked-mark" aria-hidden="true" />;
}
