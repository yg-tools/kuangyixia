import type { SelectionRect } from "./layout";

/** Shade only the desktop outside the selection; image pixels stay untouched. */
export function SelectionShade({ rect }: { rect?: SelectionRect | null }) {
  const selected = rect && rect.w > 0 && rect.h > 0;
  return <div className={`capture-shade${selected ? "" : " capture-shade-full"}`} aria-hidden="true">
    {selected && <>
      <div className="capture-shade-panel" style={{ left: 0, right: 0, top: 0, height: rect.y }} />
      <div className="capture-shade-panel" style={{ left: 0, right: 0, top: rect.y + rect.h, bottom: 0 }} />
      <div className="capture-shade-panel" style={{ left: 0, top: rect.y, width: rect.x, height: rect.h }} />
      <div className="capture-shade-panel" style={{ left: rect.x + rect.w, right: 0, top: rect.y, height: rect.h }} />
    </>}
  </div>;
}
