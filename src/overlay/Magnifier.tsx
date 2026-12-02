import { useLayoutEffect, useRef, useState } from "react";
import {
  formatPixelColor,
  MAGNIFIER_CELL,
  MAGNIFIER_GRID,
  MAGNIFIER_SIZE,
  placeMagnifier,
  type ColorFormat,
} from "./magnifierMath";
import type { ViewportSize } from "./layout";

export interface SampledColor {
  r: number;
  g: number;
  b: number;
  px: number;
  py: number;
}

interface Props {
  cursor: { x: number; y: number };
  viewport: ViewportSize;
  source: HTMLImageElement | HTMLCanvasElement;
  sourcePixel: { px: number; py: number };
  displayCoord: { x: number; y: number };
  format: ColorFormat;
  hint: string;
  onSample?: (sample: SampledColor) => void;
}

const CARD_ESTIMATE = { w: 176, h: 196 };

export function Magnifier(p: Props) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const patchRef = useRef<HTMLCanvasElement | null>(null);
  const cardRef = useRef<HTMLDivElement>(null);
  const [cardSize, setCardSize] = useState(CARD_ESTIMATE);
  const [rgb, setRgb] = useState<[number, number, number]>([0, 0, 0]);

  useLayoutEffect(() => {
    const cv = canvasRef.current;
    if (!cv) return;
    const srcW = p.source instanceof HTMLImageElement ? p.source.naturalWidth : p.source.width;
    const srcH = p.source instanceof HTMLImageElement ? p.source.naturalHeight : p.source.height;
    if (srcW <= 0 || srcH <= 0) return;

    if (!patchRef.current) {
      const pc = document.createElement("canvas");
      pc.width = MAGNIFIER_GRID;
      pc.height = MAGNIFIER_GRID;
      patchRef.current = pc;
    }
    const patch = patchRef.current;
    const pctx = patch.getContext("2d", { willReadFrequently: true });
    const ctx = cv.getContext("2d");
    if (!pctx || !ctx) return;

    const half = (MAGNIFIER_GRID - 1) >> 1;
    const x0 = p.sourcePixel.px - half;
    const y0 = p.sourcePixel.py - half;
    const sx = Math.max(0, x0);
    const sy = Math.max(0, y0);
    const ex = Math.min(srcW, x0 + MAGNIFIER_GRID);
    const ey = Math.min(srcH, y0 + MAGNIFIER_GRID);
    const sw = ex - sx;
    const sh = ey - sy;

    pctx.imageSmoothingEnabled = false;
    pctx.fillStyle = "#0b0f17";
    pctx.fillRect(0, 0, MAGNIFIER_GRID, MAGNIFIER_GRID);
    if (sw > 0 && sh > 0) {
      pctx.drawImage(p.source, sx, sy, sw, sh, sx - x0, sy - y0, sw, sh);
    }

    const pxData = pctx.getImageData(half, half, 1, 1).data;
    const r = pxData[0] ?? 0;
    const g = pxData[1] ?? 0;
    const b = pxData[2] ?? 0;
    setRgb(prev => (prev[0] === r && prev[1] === g && prev[2] === b ? prev : [r, g, b]));
    p.onSample?.({ r, g, b, px: p.sourcePixel.px, py: p.sourcePixel.py });

    ctx.imageSmoothingEnabled = false;
    ctx.clearRect(0, 0, MAGNIFIER_SIZE, MAGNIFIER_SIZE);
    ctx.drawImage(patch, 0, 0, MAGNIFIER_GRID, MAGNIFIER_GRID, 0, 0, MAGNIFIER_SIZE, MAGNIFIER_SIZE);

    // 像素网格线
    ctx.strokeStyle = "rgba(148, 163, 184, 0.22)";
    ctx.lineWidth = 1;
    ctx.beginPath();
    for (let i = 1; i < MAGNIFIER_GRID; i++) {
      const k = i * MAGNIFIER_CELL + 0.5;
      ctx.moveTo(k, 0); ctx.lineTo(k, MAGNIFIER_SIZE);
      ctx.moveTo(0, k); ctx.lineTo(MAGNIFIER_SIZE, k);
    }
    ctx.stroke();

    // 十字辅助线（仅遮到中心格四周，中心格像素原色清晰可见）
    const cStart = half * MAGNIFIER_CELL;
    const cEnd = cStart + MAGNIFIER_CELL;
    ctx.fillStyle = "rgba(36, 148, 255, 0.24)";
    ctx.fillRect(0, cStart, cStart, MAGNIFIER_CELL);
    ctx.fillRect(cEnd, cStart, MAGNIFIER_SIZE - cEnd, MAGNIFIER_CELL);
    ctx.fillRect(cStart, 0, MAGNIFIER_CELL, cStart);
    ctx.fillRect(cStart, cEnd, MAGNIFIER_CELL, MAGNIFIER_SIZE - cEnd);

    // 中心像素双对比描边
    ctx.strokeStyle = "rgba(15, 23, 42, 0.9)";
    ctx.lineWidth = 1;
    ctx.strokeRect(cStart - 0.5, cStart - 0.5, MAGNIFIER_CELL + 1, MAGNIFIER_CELL + 1);
    ctx.strokeStyle = "#ffffff";
    ctx.strokeRect(cStart + 0.5, cStart + 0.5, MAGNIFIER_CELL - 1, MAGNIFIER_CELL - 1);

    const rect = cardRef.current?.getBoundingClientRect();
    if (rect && (Math.abs(rect.width - cardSize.w) > 2 || Math.abs(rect.height - cardSize.h) > 2)) {
      setCardSize({ w: Math.round(rect.width), h: Math.round(rect.height) });
    }
  }, [p.source, p.sourcePixel.px, p.sourcePixel.py, p.format, p.hint]);

  const pos = placeMagnifier(p.cursor, cardSize, p.viewport);
  const colorText = formatPixelColor(rgb[0], rgb[1], rgb[2], p.format);
  const swatchStyle = { background: `rgb(${rgb[0]}, ${rgb[1]}, ${rgb[2]})` };

  return (
    <div ref={cardRef} className="magnifier-card" style={{ left: pos.left, top: pos.top }} aria-hidden="true">
      <div className="magnifier-view">
        <canvas ref={canvasRef} width={MAGNIFIER_SIZE} height={MAGNIFIER_SIZE} />
      </div>
      <div className="magnifier-meta">
        <div className="magnifier-row">
          <span className="magnifier-swatch" style={swatchStyle} />
          <span className="magnifier-color">{colorText}</span>
        </div>
        <div className="magnifier-coord">坐标 {p.displayCoord.x}, {p.displayCoord.y}</div>
        {p.hint && <div className="magnifier-hint">{p.hint}</div>}
      </div>
    </div>
  );
}
