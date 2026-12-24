/** Keeps every APP-47 in `text` on one line. */
export const refs = (text: string) =>
  text.split(/([A-Z]+-\d+)/).map((part, i) =>
    i % 2 ? (
      <span key={i} className="ref">
        {part}
      </span>
    ) : (
      part
    ),
  );
