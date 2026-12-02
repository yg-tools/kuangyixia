import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { Toolbar } from "./Toolbar";
import { SelectionShade } from "./SelectionShade";
import { ACCENT, TOOLS, type Shape, type ToolId } from "./tools";
import { ipc, canvasToDto, rgbToCanvas, type ImageDto } from "../ipc";
import { AnnotationGesture } from "./gesture";
import { placeToolbar, type SelectionRect } from "./layout";
import { HANDLES, adjustSelection, canvasUnits, logicalRect, physicalRect, type Handle } from "./selection";
import { AnnotationRenderer } from "./render";
import { outputGate } from "./output";
import { annotationPreferences } from "./preferences";
import { finishText, textHit, textMetrics } from "./text";
import { useSnapshotCrop } from "./useSnapshotCrop";
import { shouldOfferSplit } from "./share";
import { specMatchesKey } from "./hotkeys";
import { Magnifier } from "./Magnifier";
import { formatPixelColor, nextColorFormat, type ColorFormat } from "./magnifierMath";

interface Props {
  imageSrc: string; image?: ImageDto; snapshotId?: number; started?: number; bounds: SelectionRect; frozenSrc?: string; scale: number;
  onBounds: (r: SelectionRect) => void; onComplete: (message: string) => void; onCancel: () => void; onScroll: () => void;
  isCurrent: () => boolean; escapeRef: React.MutableRefObject<(() => void) | null>; pickRequest?: number;
  /** 设置里的取色键，只在标注窗本地匹配，不注册全局。 */
  colorKey?: string;
  initialStatus?: string;
}
export function Annotator(p: Props) {
  const full = !!p.frozenSrc;
  const canvas = useRef<HTMLCanvasElement>(null);
  const renderer = useRef<AnnotationRenderer>();
  if (!renderer.current) renderer.current = new AnnotationRenderer();
  const source = useRef<HTMLImageElement | HTMLCanvasElement | null>(null);
  const [size, setSize] = useState({ w: 0, h: 0 });
  const [tool, setTool] = useState<ToolId | null>(null);
  const [color, setColor] = useState(ACCENT);
  const [strokeWidth, setStrokeWidth] = useState(4);
  const [shapes, setShapes] = useState<Shape[]>([]);
  const shapesRef = useRef(shapes);
  const updateShapes = (next: Shape[]) => { shapesRef.current = next; setShapes(next); };
  type TextEdit = { index: number | null; shape: Shape; text: string };
  const [editing, setEditingState] = useState<TextEdit | null>(null);
  const editingRef = useRef<TextEdit | null>(null);
  const setEditing = (value: TextEdit | null) => { editingRef.current = value; setEditingState(value); };
  const textInput = useRef<HTMLTextAreaElement>(null);
  const [draft, setDraft] = useState<Shape | null>(null);
  const gesture = useRef(new AnnotationGesture());
  const [status, setStatus] = useState(p.initialStatus ?? "");
  const [picked, setPicked] = useState<string | null>(null);
  const [colorFormat, setColorFormat] = useState<ColorFormat>("hex");
  const [pickHover, setPickHover] = useState<{ cx: number; cy: number; px: number; py: number } | null>(null);
  const [busy, setBusy] = useState(false);
  const [ocrBusy, setOcrBusy] = useState(false);
  const [menu, setMenu] = useState(false);
  const alive = useRef(true);
  useEffect(() => { alive.current = true; return () => { alive.current = false; outputGate.release(); }; }, []);
  const current = () => alive.current && p.isCurrent();
  const toolbar = useRef<HTMLDivElement>(null);
  const [toolbarSize, setToolbarSize] = useState({ w: 388, h: 42 });
  const [viewport, setViewport] = useState({ w: window.innerWidth, h: window.innerHeight });
  const adjusting = useRef<{ start: SelectionRect; handle: Handle; x: number; y: number } | null>(null);
  const [moving, setMoving] = useState(false);
  const suppressDouble = useRef(0);
  const region = full ? physicalRect(p.bounds, p.scale, size.w > 0 ? size : undefined) : { x: 0, y: 0, ...size };
  const state = useRef({ region, draft }); state.current = { region, draft };
  const readyLogged = useRef(false);
  const ready = size.w > 0 && size.h > 0;
  const readCrop = useSnapshotCrop(p.snapshotId, region, moving || !ready, current);
  const commitEditing = () => {
    const edit = editingRef.current;
    if (edit) { updateShapes(finishText(shapesRef.current, edit.index, edit.shape, edit.text)); setEditing(null); }
    return shapesRef.current;
  };
  const changeStyle = (change: { color?: string; width?: number }) => {
    if (!tool) return;
    setStatus(""); annotationPreferences.set(tool, change);
    const value = annotationPreferences.get(tool); setColor(value.color); setStrokeWidth(value.width);
    void annotationPreferences.save(ipc.annotationPreferences, e => { if (current()) setStatus(`偏好暂未保存：${e}`); });
  };
  useLayoutEffect(() => {
    const resize = () => setViewport({ w: window.innerWidth, h: window.innerHeight });
    window.addEventListener("resize", resize);
    const observer = new ResizeObserver(() => {
      const r = toolbar.current?.getBoundingClientRect();
      if (r) setToolbarSize(old => old.w === r.width && old.h === r.height ? old : { w: r.width, h: r.height });
    });
    if (toolbar.current) observer.observe(toolbar.current);
    return () => { observer.disconnect(); window.removeEventListener("resize", resize); };
  }, []);
  useEffect(() => {
    let stopped = false;
    if (p.image) {
      try { const cv = rgbToCanvas(p.image); source.current = cv; setSize({ w: cv.width, h: cv.height }); }
      catch (e) { setStatus(`图片加载失败：${e}`); }
      return;
    }
    const image = new Image();
    image.onload = () => { if (!stopped) { source.current = image; setSize({ w: image.naturalWidth, h: image.naturalHeight }); } };
    image.onerror = () => { if (!stopped) setStatus("图片加载失败，请重新截图"); };
    image.src = p.frozenSrc || p.imageSrc;
    return () => { stopped = true; };
  }, [p.frozenSrc, p.imageSrc, p.image]);
  useLayoutEffect(() => {
    if (!source.current || !ready) return;
    renderer.current!.rebuild(source.current, size.w, size.h, shapes.filter((_, i) => i !== editing?.index));
  }, [size, shapes, editing?.index]);
  useLayoutEffect(() => {
    const frame = requestAnimationFrame(() => {
      if (canvas.current && ready) renderer.current!.paint(canvas.current, state.current.region, state.current.draft);
      if (ready && p.started && !readyLogged.current) { readyLogged.current = true; void ipc.timing("selection_ready", performance.now() - p.started).catch(() => {}); }
    });
    return () => cancelAnimationFrame(frame);
  }, [size, shapes, draft, editing?.index, region.x, region.y, region.w, region.h]);
  useEffect(() => { if (p.pickRequest && !editingRef.current) { const pref = annotationPreferences.get("pick"); setTool("pick"); setColor(pref.color); setStrokeWidth(pref.width); } }, [p.pickRequest]);
  useEffect(() => { if (editing) { textInput.current?.focus({ preventScroll: true }); textInput.current?.setSelectionRange(editing.text.length, editing.text.length); } }, [editing?.index, editing?.shape]);
  const choose = (t: ToolId) => {
    commitEditing(); setStatus(""); const pref = annotationPreferences.get(t);
    setColor(pref.color); setStrokeWidth(pref.width);
    setTool(old => { const next = old === t ? null : t; if (next !== "pick") setPickHover(null); return next; });
  };
  const escape = () => {
    if (editingRef.current) { setEditing(null); return; }
    if (menu) { setMenu(false); return; }
    if (busy) {
      if (ocrBusy) { outputGate.release(); setOcrBusy(false); setBusy(false); p.onCancel(); }
      return;
    }
    if (gesture.current.shape || draft) { gesture.current.cancel(); setDraft(null); return; }
    if (tool) { setTool(null); return; }
    p.onCancel();
  };
  useLayoutEffect(() => {
    p.escapeRef.current = escape;
    return () => { if (p.escapeRef.current === escape) p.escapeRef.current = null; };
  });
  const output = async (kind: "copy" | "save" | "pin" | "ocr" | "split") => {
    if (!ready || !canvas.current || outputGate.busy || adjusting.current) return;
    const cv = canvas.current;
    setStatus(""); setBusy(true); setOcrBusy(kind === "ocr");
    const started = performance.now();
    const timer = setTimeout(() => { if (current()) setStatus(kind === "ocr" ? "正在识别…" : "正在处理…"); }, 150);
    let ocrDone = "";
    let savedFolder = "";
    try {
      await outputGate.run(async () => {
        let committed = commitEditing();
        const pending = gesture.current.commit();
        if (pending) {
          committed = [...committed, pending];
          updateShapes(committed);
          setDraft(null);
        }
        const crop = await readCrop();
        if (!current()) return;
        renderer.current!.rebuild(source.current!, size.w, size.h, committed);
        renderer.current!.paint(cv, state.current.region, null);
        if (crop && committed.length === 0) cv.getContext("2d")!.drawImage(crop, 0, 0);
        const dto = canvasToDto(cv);
        if (kind === "ocr") {
          const result = await ipc.ocr(dto);
          const text = result.text.trim();
          if (!current()) return;
          if (!text) { setStatus("未识别到文字"); return; }
          const n = Array.from(text.replace(/\s/g, "")).length;
          ocrDone = `已识别 ${n} 字，已复制`;
          return;
        }
        if (kind === "copy") await ipc.output("clip", dto);
        else if (kind === "split") await ipc.output("clip-split", dto);
        else if (kind === "save") {
          const savedPath = await ipc.saveImage(dto);
          const parts = savedPath.split(/[\\/]/).filter(Boolean);
          savedFolder = parts.length >= 2 ? parts[parts.length - 2]! : "";
        }
        else await ipc.pin(dto);
      }, current, () => {
        console.info(`KYX output ${kind} ${Math.round(performance.now() - started)}ms`);
        if (kind === "ocr") { if (ocrDone) p.onComplete(ocrDone); return; }
        const done = kind === "copy" ? "已复制" : kind === "split" ? "已分段复制" : kind === "save" ? (savedFolder ? `已保存到 ${savedFolder}` : "已保存") : "已贴图";
        if (kind === "save") void ipc.trayNotice(done).catch(() => {});
        p.onComplete(done);
      });
    } catch (e) { if (current()) setStatus(`操作失败：${e}`); }
    finally { clearTimeout(timer); if (current()) { setBusy(false); setOcrBusy(false); } }
  };
  const point = (e: React.PointerEvent) => {
    const r = canvas.current!.getBoundingClientRect();
    return { x: region.x + (e.clientX - r.left) * region.w / r.width,
      y: region.y + (e.clientY - r.top) * region.h / r.height };
  };
  const beginAdjust = (e: React.PointerEvent, handle: Handle) => {
    if (!full || !ready || busy || e.button !== 0) return;
    e.stopPropagation(); e.currentTarget.setPointerCapture(e.pointerId);
    adjusting.current = { start: region, handle, x: e.clientX, y: e.clientY }; setStatus("");
  };
  const move = (e: React.PointerEvent) => {
    const a = adjusting.current;
    if (a) {
      const dx = (e.clientX - a.x) * p.scale, dy = (e.clientY - a.y) * p.scale;
      if (Math.abs(e.clientX - a.x) + Math.abs(e.clientY - a.y) >= 4) { setMoving(true); suppressDouble.current = performance.now() + 400; }
      p.onBounds(logicalRect(adjustSelection(a.start, a.handle, dx, dy, size), p.scale)); return;
    }
    if (gesture.current.shape) { const q = point(e); setDraft(gesture.current.move(q.x, q.y)); }
    else if (tool === "pick" && ready && canvas.current) {
      const cv = canvas.current, r = cv.getBoundingClientRect();
      if (e.clientX >= r.left && e.clientX <= r.right && e.clientY >= r.top && e.clientY <= r.bottom) {
        const px = Math.max(0, Math.min(cv.width - 1, Math.floor((e.clientX - r.left) * cv.width / Math.max(1, r.width))));
        const py = Math.max(0, Math.min(cv.height - 1, Math.floor((e.clientY - r.top) * cv.height / Math.max(1, r.height))));
        setPickHover({ cx: e.clientX, cy: e.clientY, px, py });
        const q = cv.getContext("2d")!.getImageData(px, py, 1, 1).data;
        setPicked(formatPixelColor(q[0] ?? 0, q[1] ?? 0, q[2] ?? 0, colorFormat));
      } else {
        setPickHover(null);
      }
    }
  };
  const down = (e: React.PointerEvent) => {
    if (!ready || busy || e.button !== 0) return;
    setStatus("");
    if (editingRef.current) commitEditing();
    if (!tool) { beginAdjust(e, "move"); return; }
    const q = point(e);
    if (tool === "pick") { void pick(q.x, q.y); return; }
    const units = canvasUnits(full, p.scale, size.w, p.bounds.w, canvas.current?.clientWidth);
    const shape: Shape = { tool, x: q.x, y: q.y, x2: q.x, y2: q.y, color, width: strokeWidth * units };
    if (tool === "pen") shape.points = [[q.x, q.y]];
    if (tool === "number") shape.text = String(shapes.filter(s => s.tool === "number").length + 1);
    if (tool === "text") { e.preventDefault();
      const found = shapesRef.current.map((s, i) => ({ s, i })).reverse().find(({ s }) => textHit(s, q.x, q.y));
      const editShape = found?.s ?? shape;
      setEditing({ index: found?.i ?? null, shape: editShape, text: editShape.text ?? "" }); return;
    }
    e.currentTarget.setPointerCapture(e.pointerId);
    setDraft(gesture.current.begin(shape));
  };
  const up = (e: React.PointerEvent) => {
    if (adjusting.current) { move(e); adjusting.current = null; setMoving(false); return; }
    if (gesture.current.shape) { const q = point(e); const s = gesture.current.finish(q.x, q.y); if (s) updateShapes([...shapesRef.current, s]); setDraft(null); }
  };
  const sampleRgb = (x: number, y: number): [number, number, number] => {
    const q = canvas.current!.getContext("2d")!.getImageData(
      Math.max(0, Math.min(region.w - 1, Math.floor(x - region.x))),
      Math.max(0, Math.min(region.h - 1, Math.floor(y - region.y))), 1, 1,
    ).data;
    return [q[0] ?? 0, q[1] ?? 0, q[2] ?? 0];
  };
  const pick = async (x: number, y: number) => {
    const [r, g, b] = sampleRgb(x, y);
    const hex = formatPixelColor(r, g, b, "hex");
    const copied = formatPixelColor(r, g, b, colorFormat);
    setPicked(copied);
    changeStyle({ color: hex });
    try {
      const { writeText } = await import("@tauri-apps/plugin-clipboard-manager");
      await writeText(copied);
      if (current()) setStatus(`已复制 ${copied}`);
    } catch (e) { if (current()) setStatus(`取色复制失败：${e}`); }
  };
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.isComposing || /^(INPUT|TEXTAREA|SELECT)$/.test((e.target as HTMLElement)?.tagName) || (e.target as HTMLElement)?.isContentEditable) return;
      if (busy) return;
      if (e.key === "Enter") { e.preventDefault(); void output("copy"); }
      else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "c") { e.preventDefault(); void output("copy"); }
      else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "z") { e.preventDefault(); updateShapes(shapesRef.current.slice(0, -1)); setStatus(""); }
      else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") { e.preventDefault(); void output("save"); }
      else if (tool === "pick" && e.key === "Shift" && !e.repeat) {
        setColorFormat(prev => nextColorFormat(prev));
      } else if (!e.ctrlKey && !e.metaKey && !e.altKey) {
        const t = TOOLS.find(t => t.hint.toLowerCase() === e.key.toLowerCase());
        if (t && !e.repeat) choose(t.id);
        else if (p.colorKey && specMatchesKey(e, p.colorKey) && !e.repeat) choose("pick");
        else if (full && !tool && e.key.startsWith("Arrow")) {
          e.preventDefault(); const n = e.shiftKey ? 10 : 1;
          const dx = e.key === "ArrowLeft" ? -n : e.key === "ArrowRight" ? n : 0;
          const dy = e.key === "ArrowUp" ? -n : e.key === "ArrowDown" ? n : 0;
          p.onBounds(logicalRect(adjustSelection(region, "move", dx, dy, size), p.scale));
        }
      }
    };
    window.addEventListener("keydown", key); return () => window.removeEventListener("keydown", key);
  });
  const position = placeToolbar(p.bounds, toolbarSize, viewport);
  const isLong = !full && size.w > 0 && size.h / size.w * p.bounds.w > p.bounds.h + 2;
  const tinySelection = p.bounds.w < 24 || p.bounds.h < 24;
  const visibleHandles = HANDLES.filter(h => {
    if ((h === "n" || h === "s") && p.bounds.w < 48) return false;
    if ((h === "e" || h === "w") && p.bounds.h < 48) return false;
    return true;
  });
  const editUnits = canvasUnits(full, p.scale, size.w, p.bounds.w, canvas.current?.clientWidth);
  const stageClientW = canvas.current?.clientWidth || p.bounds.w;
  return <div className="inline-annotator" onContextMenu={e => {
    e.preventDefault();
    if (busy && !ocrBusy) return;
    if (ocrBusy) { outputGate.release(); setOcrBusy(false); setBusy(false); p.onCancel(); return; }
    if (editingRef.current) setEditing(null);
    else if (menu) setMenu(false);
    else if (tool) { gesture.current.cancel(); setDraft(null); setTool(null); }
    else p.onCancel();
  }}>
    <SelectionShade rect={p.bounds} />
    <div className={`capture-frame${tinySelection ? " is-tiny" : ""}`} style={{ left: p.bounds.x, top: p.bounds.y, width: p.bounds.w, height: p.bounds.h }}>
      <span className={`capture-size ${p.bounds.y < 34 ? "inside" : ""}`}>{region.w} × {region.h}</span>
      <div className="stage"><canvas ref={canvas} aria-label="选区标注画布" style={{ width: "100%", height: isLong ? "auto" : "100%", cursor: tool ? "crosshair" : full ? "move" : "default" }}
        onPointerDown={down} onPointerMove={move} onPointerUp={up}
        onPointerLeave={() => setPickHover(null)}
        onPointerCancel={() => { adjusting.current = null; setMoving(false); gesture.current.cancel(); setDraft(null); setPickHover(null); }}
        onDoubleClick={() => { if (!tool && performance.now() > suppressDouble.current) void output("copy"); }} />
        {editing && <textarea ref={textInput} className="inline-text-editor" aria-label="截图文字编辑" value={editing.text}
          style={{ left: (editing.shape.x - region.x) / editUnits, top: (editing.shape.y - region.y) / editUnits,
            maxWidth: Math.max(48, stageClientW - (editing.shape.x - region.x) / editUnits - 4),
            fontSize: textMetrics(editing.shape).font / editUnits, color: editing.shape.color }}
          onChange={e => setEditing({ ...editing, text: e.target.value })} onBlur={commitEditing}
          onKeyDown={e => { if (e.key === "Escape") { if (e.nativeEvent.isComposing) e.stopPropagation(); return; }
            e.stopPropagation(); if (e.nativeEvent.isComposing) return;
            if ((e.ctrlKey || e.metaKey) && e.key === "Enter") { e.preventDefault(); commitEditing(); }
          }} />}
      </div>
      {full && visibleHandles.map(handle => <div key={handle} className={`selection-handle handle-${handle}`} role="button" aria-label={`调整选区 ${handle}`}
        onPointerDown={e => beginAdjust(e, handle)} onPointerMove={move} onPointerUp={up}
        onPointerCancel={() => { adjusting.current = null; setMoving(false); }} />)}
    </div>
    <div ref={toolbar} className="floating-toolbar" data-side={position.side} style={{ left: position.left, top: position.top, maxWidth: viewport.w - 16, visibility: moving ? "hidden" : "visible" }}>
      <Toolbar tool={tool} color={color} strokeWidth={strokeWidth} onColor={c => changeStyle({ color: c })} onStrokeWidth={n => changeStyle({ width: n })} onTool={choose}
        onUndo={() => { updateShapes(shapesRef.current.slice(0, -1)); setStatus(""); }} onCopy={() => void output("copy")} onSave={() => void output("save")}
        onPin={() => void output("pin")}
        onCancel={() => { if (ocrBusy) { outputGate.release(); setOcrBusy(false); setBusy(false); } p.onCancel(); }}
        onScroll={p.onScroll} onOcr={() => void output("ocr")} onSplit={() => void output("split")}
        status={status} picked={picked} busy={busy || !ready} ocrBusy={ocrBusy}
        canUndo={shapes.length > 0} canSplit={shouldOfferSplit(region.h)} canScroll={full}
        menuOpen={menu} onMenu={setMenu} />
    </div>
    {tool === "pick" && pickHover && canvas.current && (
      <Magnifier
        cursor={{ x: pickHover.cx, y: pickHover.cy }}
        viewport={viewport}
        source={canvas.current}
        sourcePixel={{ px: pickHover.px, py: pickHover.py }}
        displayCoord={{ x: region.x + pickHover.px, y: region.y + pickHover.py }}
        format={colorFormat}
        hint="点击复制色值 · Shift 切格式"
      />
    )}
  </div>;
}
