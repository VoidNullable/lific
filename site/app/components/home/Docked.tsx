"use client";

import { useEffect, useRef } from "react";

/** Give the header its own background once the page starts scrolling. */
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
