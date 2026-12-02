import type { SelectionRect, ViewportSize } from "./layout";

export type Handle = "move" | "n" | "ne" | "e" | "se" | "s" | "sw" | "w" | "nw";
export const HANDLES: Handle[] = ["nw", "n", "ne", "e", "se", "s", "sw", "w"];

/** All arithmetic is in source bitmap pixels; CSS is only an input/display boundary. */
export function physicalRect(r: SelectionRect, scale: number, size?: ViewportSize): SelectionRect {
  const x = Math.max(0, Math.min(size ? size.w - 1 : Infinity, Math.round(r.x * scale)));
  const y = Math.max(0, Math.min(size ? size.h - 1 : Infinity, Math.round(r.y * scale)));
  return { x, y, w: Math.max(1, Math.min(size ? size.w - x : Infinity, Math.round(r.w * scale))),
    h: Math.max(1, Math.min(size ? size.h - y : Infinity, Math.round(r.h * scale))) };
}
export function logicalRect(r: SelectionRect, scale: number): SelectionRect {
  return { x: r.x / scale, y: r.y / scale, w: r.w / scale, h: r.h / scale };
}
export function adjustSelection(r: SelectionRect, handle: Handle, dx: number, dy: number, size: ViewportSize): SelectionRect {
  dx = Math.round(dx); dy = Math.round(dy);
  if (handle === "move") return { ...r,
    x: Math.max(0, Math.min(size.w - r.w, r.x + dx)),
    y: Math.max(0, Math.min(size.h - r.h, r.y + dy)) };
  let x = r.x, y = r.y, right = r.x + r.w, bottom = r.y + r.h;
  if (handle.includes("w")) x = Math.max(0, Math.min(right - 1, x + dx));
  if (handle.includes("e")) right = Math.min(size.w, Math.max(x + 1, right + dx));
  if (handle.includes("n")) y = Math.max(0, Math.min(bottom - 1, y + dy));
  if (handle.includes("s")) bottom = Math.min(size.h, Math.max(y + 1, bottom + dy));
  return { x, y, w: right - x, h: bottom - y };
}

/** 长图标注出现纵向滚动条时，按画布实际客户宽度换算源图像素比例，消除纵向累积漂移。 */
export function canvasUnits(
  full: boolean, scale: number, imageWidth: number, boundsWidth: number, clientWidth?: number,
): number {
  if (full) return scale;
  const cssW = clientWidth && clientWidth > 0 ? clientWidth : boundsWidth;
  return imageWidth / Math.max(1, cssW);
}
