export interface SelectionRect { x: number; y: number; w: number; h: number }
export interface ViewportSize { w: number; h: number }

export function windowToSelection(
  rect: SelectionRect, geometry: { scale: number; ox: number; oy: number }, viewport: ViewportSize,
): SelectionRect | null {
  const scale = geometry.scale > 0 ? geometry.scale : 1;
  const x0 = Math.max(0, Math.min(viewport.w, (rect.x - geometry.ox) / scale));
  const y0 = Math.max(0, Math.min(viewport.h, (rect.y - geometry.oy) / scale));
  const x1 = Math.max(0, Math.min(viewport.w, (rect.x + rect.w - geometry.ox) / scale));
  const y1 = Math.max(0, Math.min(viewport.h, (rect.y + rect.h - geometry.oy) / scale));
  if (x1 - x0 < 2 || y1 - y0 < 2) return null;
  return { x: Math.round(x0), y: Math.round(y0), w: Math.round(x1 - x0), h: Math.round(y1 - y0) };
}

export function selectionFromPoints(
  start: { x: number; y: number }, end: { x: number; y: number }, viewport: ViewportSize,
): SelectionRect {
  const x0 = Math.max(0, Math.min(viewport.w, start.x));
  const y0 = Math.max(0, Math.min(viewport.h, start.y));
  const x1 = Math.max(0, Math.min(viewport.w, end.x));
  const y1 = Math.max(0, Math.min(viewport.h, end.y));
  return {
    x: Math.round(Math.min(x0, x1)), y: Math.round(Math.min(y0, y1)),
    w: Math.round(Math.abs(x1 - x0)), h: Math.round(Math.abs(y1 - y0)),
  };
}

/** 图片坐标保持不动；只为工具条寻找相邻且不会出屏的位置。 */
export function placeToolbar(
  rect: SelectionRect, toolbar: ViewportSize, viewport: ViewportSize,
) {
  const margin = 8, gap = 8;
  const w = Math.max(1, Math.min(toolbar.w, viewport.w - margin * 2));
  const h = Math.max(1, Math.min(toolbar.h, viewport.h - margin * 2));
  const left = Math.max(margin, Math.min(rect.x + rect.w - w, viewport.w - margin - w));
  const below = rect.y + rect.h + gap;
  const above = rect.y - gap - h;
  if (below + h <= viewport.h - margin) return { left, top: below, side: "below" as const };
  if (above >= margin) return { left, top: above, side: "above" as const };
  return {
    left,
    top: Math.max(margin, viewport.h - margin - h),
    side: "inside" as const,
  };
}
