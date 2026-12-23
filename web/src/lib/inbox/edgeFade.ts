// Fade the edges of a strip that scrolls sideways with its scrollbar hidden,
// only where there is more to see. The strip's one child holds its content,
// so a count that arrives later is measured too.
const FADE = "2rem";

export function edgeFade(strip: HTMLElement) {
  function measure() {
    const start = strip.scrollLeft > 1;
    const end = strip.scrollLeft + strip.clientWidth < strip.scrollWidth - 1;
    strip.toggleAttribute("data-fade-start", start);
    strip.toggleAttribute("data-fade-end", end);
    strip.style.maskImage = start || end
      ? `linear-gradient(to right, ${start ? `transparent, #000 ${FADE}` : "#000"}, ${end ? `#000 calc(100% - ${FADE}), transparent` : "#000"})`
      : "";
  }
  const observer = new ResizeObserver(measure);
  observer.observe(strip);
  if (strip.firstElementChild) observer.observe(strip.firstElementChild);
  strip.addEventListener("scroll", measure, { passive: true });
  return {
    destroy() {
      observer.disconnect();
      strip.removeEventListener("scroll", measure);
    },
  };
}
