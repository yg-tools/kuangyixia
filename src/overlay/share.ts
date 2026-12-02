/** 与 Rust `core::split::SHARE_MAX_H` 保持同一阈值，只决定是否显示「分段复制」。 */
export const SHARE_MAX_H = 2400;

/** 与 `split.rs` 同一套切段：余数小于 maxH/4 并入上一段。 */
export function splitHeights(height: number, maxH = SHARE_MAX_H, overlap = 0): number[] {
  if (height <= 0) return [];
  if (maxH <= 0 || height <= maxH) return [height];
  const step = Math.max(maxH - overlap, 1);
  const ranges: Array<[number, number]> = [];
  let y = 0;
  while (y < height) {
    const end = Math.min(y + maxH, height);
    ranges.push([y, end]);
    if (end >= height) break;
    y += step;
  }
  const minTail = Math.floor(maxH / 4);
  if (ranges.length >= 2) {
    const last = ranges[ranges.length - 1]!;
    if (last[1] - last[0] < minTail) {
      ranges.pop();
      ranges[ranges.length - 1]![1] = height;
    }
  }
  return ranges.map(([a, b]) => b - a);
}

export function shouldOfferSplit(height: number): boolean {
  return splitHeights(height).length > 1;
}
