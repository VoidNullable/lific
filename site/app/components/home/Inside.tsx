/* eslint-disable @next/next/no-img-element */
import { lizzy, path } from "@/lib/lizzy";

export interface View {
  name: string;
  text: string;
  /** /home/<image>.webp and /home/<image>-phone.webp, from e2e/shots. */
  image: string;
  alt: string;
}

// Lizzy comes in from the edge of the screen to point at the open view. She's
// long enough to cross the margin of a very wide one.
const POINTER = { width: 1400, height: 44 };
const pointer = lizzy(path([[0, 26], [POINTER.width, 26]], 1, 0, 4), { size: 9, length: POINTER.width, at: POINTER.width - 1 });

/**
 * On a computer these are radio buttons, so the views change without a script
 * and a picture loads when its view opens. On a phone they're cards to swipe.
 */
export function Inside({ views }: { views: View[] }) {
  return (
    <fieldset className="inside">
      <legend className="sr-only">Views of the web app</legend>
      <svg className="hidden">
        <symbol id="pointer" viewBox={`0 0 ${POINTER.width} ${POINTER.height}`}>
          <path d={pointer} />
        </symbol>
      </svg>
      {views.map(({ name, text, image, alt }, i) => (
        <div key={name} className="view">
          <input type="radio" name="inside" id={`inside-${i}`} defaultChecked={i === 0} />
          <label htmlFor={`inside-${i}`}>
            <svg width={POINTER.width} height={POINTER.height} aria-hidden="true">
              <use href="#pointer" />
            </svg>
            <strong>{name}</strong>
            <span>{text}</span>
          </label>
          <picture>
            <source media="(max-width: 47.99rem)" srcSet={`/home/${image}-phone.webp`} width={975} height={1500} />
            <img src={`/home/${image}.webp`} width={1920} height={1200} alt={alt} loading="lazy" decoding="async" />
          </picture>
        </div>
      ))}
    </fieldset>
  );
}
