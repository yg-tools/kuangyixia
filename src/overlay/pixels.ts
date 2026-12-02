/** 用每块平均色覆盖全部像素；不叠加半透明色，避免原文继续清晰可读。 */
export function pixelateRgba(data: Uint8ClampedArray, w: number, h: number, block = 12): void {
  for (let y = 0; y < h; y += block) for (let x = 0; x < w; x += block) {
    const right = Math.min(w, x + block), bottom = Math.min(h, y + block);
    const sum = [0, 0, 0];
    const count = (right - x) * (bottom - y);
    for (let row = y; row < bottom; row++) for (let col = x; col < right; col++) {
      const i = (row * w + col) * 4;
      for (let c = 0; c < 3; c++) sum[c] += data[i + c];
    }
    for (let row = y; row < bottom; row++) for (let col = x; col < right; col++) {
      const i = (row * w + col) * 4;
      for (let c = 0; c < 3; c++) data[i + c] = Math.round(sum[c] / count);
      data[i + 3] = 255;
    }
  }
}
