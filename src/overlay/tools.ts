/// 九种标注工具；常用工具直接显示，其余由工具条收进“更多”。
import { pixelateRgba } from "./pixels";
import { textMetrics } from "./text";

export type ToolId =
  | "rect" | "ellipse" | "arrow" | "pen" | "text" | "mosaic" | "number" | "highlight"
  | "pick";

export interface ToolDef { id: ToolId; label: string; hint: string; icon: string }

export const TOOLS: ToolDef[] = [
  { id: "rect", label: "矩形", hint: "R", icon: "▭" },
  { id: "ellipse", label: "椭圆", hint: "O", icon: "◯" },
  { id: "arrow", label: "箭头", hint: "A", icon: "↗" },
  { id: "pen", label: "涂抹", hint: "P", icon: "✎" },
  { id: "text", label: "文字", hint: "T", icon: "T" },
  { id: "mosaic", label: "马赛克", hint: "M", icon: "▦" },
  { id: "number", label: "序号", hint: "N", icon: "①" },
  { id: "highlight", label: "高亮", hint: "H", icon: "▰" },
  { id: "pick", label: "取色", hint: "C", icon: "◉" },
];

export interface Shape {
  tool: ToolId;
  x: number; y: number; x2: number; y2: number;
  color: string; width: number; text?: string; points?: [number, number][];
}

export const ACCENT = "#ff5a3c";

/** 把 shape 画到 2D 上下文。与原型 demo/overlay.html 共用同一套语义。 */
export function drawShape(ctx: CanvasRenderingContext2D, s: Shape): void {
  ctx.save();
  ctx.strokeStyle = s.color;
  ctx.fillStyle = s.color;
  ctx.lineWidth = s.width;
  ctx.lineCap = "round";
  ctx.lineJoin = "round";

  switch (s.tool) {
    case "rect":
      ctx.strokeRect(s.x, s.y, s.x2 - s.x, s.y2 - s.y);
      break;
    case "ellipse": {
      const cx = (s.x + s.x2) / 2, cy = (s.y + s.y2) / 2;
      ctx.beginPath();
      ctx.ellipse(cx, cy, Math.abs(s.x2 - s.x) / 2, Math.abs(s.y2 - s.y) / 2, 0, 0, Math.PI * 2);
      ctx.stroke();
      break;
    }
    case "arrow": {
      const a = Math.atan2(s.y2 - s.y, s.x2 - s.x);
      ctx.beginPath(); ctx.moveTo(s.x, s.y); ctx.lineTo(s.x2, s.y2); ctx.stroke();
      ctx.beginPath();
      ctx.moveTo(s.x2, s.y2);
      ctx.lineTo(s.x2 - 12 * Math.cos(a - 0.4), s.y2 - 12 * Math.sin(a - 0.4));
      ctx.lineTo(s.x2 - 12 * Math.cos(a + 0.4), s.y2 - 12 * Math.sin(a + 0.4));
      ctx.closePath(); ctx.fill();
      break;
    }
    case "pen":
      if (s.points && s.points.length > 1) {
        ctx.beginPath(); ctx.moveTo(...s.points[0]);
        for (const p of s.points.slice(1)) ctx.lineTo(...p);
        ctx.stroke();
      }
      break;
    case "text":
      { const { font, lineHeight, lines } = textMetrics(s);
        ctx.font = `bold ${font}px system-ui, sans-serif`; ctx.textBaseline = "top";
        lines.forEach((line, i) => ctx.fillText(line, s.x, s.y + i * lineHeight)); }
      break;
    case "mosaic": {
      const x0 = Math.max(0, Math.floor(Math.min(s.x, s.x2)));
      const y0 = Math.max(0, Math.floor(Math.min(s.y, s.y2)));
      const x1 = Math.min(ctx.canvas.width, Math.ceil(Math.max(s.x, s.x2)));
      const y1 = Math.min(ctx.canvas.height, Math.ceil(Math.max(s.y, s.y2)));
      if (x1 <= x0 || y1 <= y0) break;
      const pixels = ctx.getImageData(x0, y0, x1 - x0, y1 - y0);
      pixelateRgba(pixels.data, pixels.width, pixels.height, Math.max(8, Math.round(s.width * 4)));
      ctx.putImageData(pixels, x0, y0);
      break;
    }
    case "number": {
      ctx.beginPath(); ctx.arc(s.x, s.y, 14, 0, Math.PI * 2); ctx.fill();
      ctx.fillStyle = "#fff"; ctx.font = "bold 15px system-ui";
      ctx.textAlign = "center"; ctx.textBaseline = "middle";
      ctx.fillText(s.text || "1", s.x, s.y + 1);
      break;
    }
    case "highlight":
      ctx.globalAlpha = 0.35;
      ctx.lineWidth = s.width * 5;
      ctx.beginPath(); ctx.moveTo(s.x, s.y); ctx.lineTo(s.x2, s.y2); ctx.stroke();
      break;
    case "pick":
      // 取色工具不产生图形，仅用于吸色
      break;
  }
  ctx.restore();
}
