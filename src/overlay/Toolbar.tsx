import { useEffect, useRef, useState } from "react";
import { TOOLS, type ToolId } from "./tools";
import { ToolIcon, type ActionIcon } from "./ToolIcon";

interface Props {
  tool: ToolId | null; color: string; strokeWidth: number;
  onColor: (c: string) => void; onStrokeWidth: (n: number) => void; onTool: (t: ToolId) => void;
  onUndo: () => void; onCopy: () => void; onSave: () => void; onPin: () => void;
  onCancel: () => void; onScroll: () => void; onOcr: () => void; onSplit: () => void;
  status: string; picked?: string | null; busy: boolean; ocrBusy?: boolean; canUndo: boolean; canSplit: boolean; canScroll?: boolean;
  menuOpen: boolean; onMenu: (open: boolean) => void;
}
const PRIMARY: ToolId[] = ["rect", "arrow", "pen", "mosaic", "text"];
const COLORS = ["#ff5a3c", "#ffd400", "#2ecc71", "#3498db", "#ffffff", "#10141c"];
export function Toolbar(p: Props) {
  const [width, setWidth] = useState(window.innerWidth);
  const root = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const resize = () => setWidth(window.innerWidth);
    const outside = (e: PointerEvent) => { if (!root.current?.contains(e.target as Node)) p.onMenu(false); };
    window.addEventListener("resize", resize); document.addEventListener("pointerdown", outside);
    return () => { window.removeEventListener("resize", resize); document.removeEventListener("pointerdown", outside); };
  }, [p.onMenu]);
  const count = width < 280 ? 0 : width < 520 ? 3 : 5;
  const primary = PRIMARY.slice(0, count);
  const toolButton = (id: ToolId) => {
    const t = TOOLS.find(t => t.id === id)!;
    return <button key={id} className={`capture-button ${p.tool === id ? "active" : ""}`}
      disabled={p.busy} aria-label={t.label} aria-pressed={p.tool === id} title={`${t.label} (${t.hint})`}
      onClick={() => { p.onTool(id); p.onMenu(false); }}><ToolIcon name={id} /></button>;
  };
  const action = (name: ActionIcon, label: string, run: () => void, disabled = false) =>
    <button className={`capture-button ${name === "close" ? "cancel" : ""}`} key={name}
      aria-label={label} title={label} disabled={name === "close" ? (p.busy && !p.ocrBusy) : (disabled || p.busy)}
      onClick={() => { p.onMenu(false); run(); }}><ToolIcon name={name} /></button>;
  return <div className="capture-toolbar" ref={root} role="toolbar" aria-label="截图标注工具">
    <div className="toolbar-main">
      {primary.map(toolButton)}
      <button className={`capture-button ${p.menuOpen ? "active" : ""}`} aria-label="更多工具" title="更多工具"
        aria-expanded={p.menuOpen} onClick={() => p.onMenu(!p.menuOpen)} disabled={p.busy}><ToolIcon name="more" /></button>
      <span className="capture-separator" />
      {width >= 280 && action("undo", "撤销 (Ctrl+Z)", p.onUndo, !p.canUndo)}
      {width >= 520 && action("save", "保存 (Ctrl+S)", p.onSave)}
      {width >= 520 && action("pin", "贴图", p.onPin)}
      {width >= 520 && action("ocr", "识别文字", p.onOcr)}
      {action("close", "取消 (Esc)", p.onCancel)}
      <button className="capture-button confirm" title="完成并复制 (Enter)" aria-label="完成并复制"
        disabled={p.busy} onClick={p.onCopy}><ToolIcon name="check" /><span>复制</span></button>
    </div>
    {p.menuOpen && <div className="toolbar-menu" role="group" aria-label="更多工具选项">
      {TOOLS.filter(t => !primary.includes(t.id)).map(t => toolButton(t.id))}
      {p.canScroll !== false && action("scroll", "滚动长截图", p.onScroll)}
      {p.canSplit && action("split", "分段复制", p.onSplit)}
      {width < 520 && <>{action("save", "保存 (Ctrl+S)", p.onSave)}{action("pin", "贴图", p.onPin)}{action("ocr", "识别文字", p.onOcr)}</>}
      {width < 280 && action("undo", "撤销 (Ctrl+Z)", p.onUndo, !p.canUndo)}
    </div>}
    {p.tool && <div className="toolbar-options">
      {p.tool === "pick" ? <span className="color-value">{p.picked ?? "点击图像取色"}</span> : <>
        {p.tool !== "mosaic" && <div className="swatches" aria-label="标注颜色">{COLORS.map(c =>
          <button key={c} className={p.color === c ? "sw on" : "sw"} style={{ background: c }}
            aria-label={`颜色 ${c}`} aria-pressed={p.color === c} title={c} disabled={p.busy} onClick={() => p.onColor(c)} />)}</div>}
        <div className="stroke-options" aria-label={p.tool === "mosaic" ? "马赛克颗粒" : "笔宽"}>
          {[2, 4, 7].map(n => <button key={n} title={`${p.tool === "mosaic" ? "颗粒" : "粗细"} ${n}`}
            aria-label={`${p.tool === "mosaic" ? "颗粒" : "粗细"} ${n}`} aria-pressed={p.strokeWidth === n}
            className={p.strokeWidth === n ? "on" : ""} disabled={p.busy} onClick={() => p.onStrokeWidth(n)}>
            <i style={{ width: n + 2, height: n + 2 }} /></button>)}
        </div>
      </>}
    </div>}
    {p.status && <div className="toolbar-status" role="status" title={p.status}>{p.status}</div>}
  </div>;
}
