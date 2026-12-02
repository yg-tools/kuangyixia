import type { Shape } from "./tools";

export function textMetrics(shape: Shape) {
  const font = Math.max(14, shape.width * 5);
  return { font, lineHeight: font * 1.3, lines: (shape.text ?? "").split("\n") };
}
export function textHit(shape: Shape, x: number, y: number): boolean {
  if (shape.tool !== "text") return false;
  const { font, lineHeight, lines } = textMetrics(shape);
  // Conservative hit region for mixed CJK/Latin; actual drawing uses the same baseline.
  const w = Math.max(...lines.map(line => [...line].reduce((n, c) => n + (c.charCodeAt(0) > 255 ? font : font * .65), 0)), font);
  return x >= shape.x && x <= shape.x + w && y >= shape.y && y <= shape.y + lines.length * lineHeight;
}
export function finishText(shapes: Shape[], index: number | null, shape: Shape, text: string): Shape[] {
  if (!text.trim()) return shapes;
  const next = { ...shape, text };
  return index === null ? [...shapes, next] : shapes.map((s, i) => i === index ? next : s);
}
