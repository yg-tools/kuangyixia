import type { ViewportSize } from "./layout";

export type ColorFormat = "hex" | "rgb";

export const MAGNIFIER_GRID = 15;
export const MAGNIFIER_CELL = 9;
export const MAGNIFIER_SIZE = MAGNIFIER_GRID * MAGNIFIER_CELL;

export function formatPixelColor(r: number, g: number, b: number, format: ColorFormat): string {
  if (format === "rgb") return `rgb(${r}, ${g}, ${b})`;
  return `#${[r, g, b].map(v => Math.max(0, Math.min(255, Math.round(v))).toString(16).padStart(2, "0")).join("").toUpperCase()}`;
}

export function nextColorFormat(format: ColorFormat): ColorFormat {
  return format === "hex" ? "rgb" : "hex";
}

export function sampleImagePixelCoords(
  cursor: { x: number; y: number },
  viewport: ViewportSize,
  image: { w: number; h: number },
): { px: number; py: number } {
  const vw = Math.max(1, viewport.w);
  const vh = Math.max(1, viewport.h);
  const iw = Math.max(1, image.w);
  const ih = Math.max(1, image.h);
  const px = Math.max(0, Math.min(iw - 1, Math.floor((cursor.x / vw) * iw)));
  const py = Math.max(0, Math.min(ih - 1, Math.floor((cursor.y / vh) * ih)));
  return { px, py };
}

export function placeMagnifier(
  cursor: { x: number; y: number },
  card: { w: number; h: number },
  viewport: ViewportSize,
): { left: number; top: number } {
  const offset = 18;
  const margin = 8;
  const rightCand = cursor.x + offset;
  const leftCand = cursor.x - offset - card.w;
  const rawLeft = rightCand + card.w <= viewport.w - margin ? rightCand
    : leftCand >= margin ? leftCand
    : Math.min(rightCand, viewport.w - margin - card.w);
  const belowCand = cursor.y + offset;
  const aboveCand = cursor.y - offset - card.h;
  const rawTop = belowCand + card.h <= viewport.h - margin ? belowCand
    : aboveCand >= margin ? aboveCand
    : Math.min(belowCand, viewport.h - margin - card.h);
  return {
    left: Math.max(margin, Math.min(Math.round(rawLeft), Math.max(margin, viewport.w - margin - card.w))),
    top: Math.max(margin, Math.min(Math.round(rawTop), Math.max(margin, viewport.h - margin - card.h))),
  };
}
