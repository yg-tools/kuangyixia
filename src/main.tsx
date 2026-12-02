import React, { useCallback, useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { CaptureSession, FrozenPreview, listenerScope } from "./session";
import { selectionFromPoints, windowToSelection } from "./overlay/layout";
import { listen } from "@tauri-apps/api/event";
import { annotationPreferences } from "./overlay/preferences";
import { Annotator } from "./overlay/Annotator";
import { SelectionShade } from "./overlay/SelectionShade";
import { GuidePanel } from "./overlay/GuidePanel";
import { ToolIcon } from "./overlay/ToolIcon";
import { Magnifier, type SampledColor } from "./overlay/Magnifier";
import { specMatchesKey } from "./overlay/hotkeys";
import {
  formatPixelColor,
  nextColorFormat,
  sampleImagePixelCoords,
  type ColorFormat,
} from "./overlay/magnifierMath";
import {
  ipc,
  type ImageDto, type ScrollFinish, type ScrollProgress, type SettingsView,
} from "./ipc";
import "./styles.css";

type Phase = "idle" | "selecting" | "capturing" | "annotating" | "scrolling";

function App() {
  const [phase, setPhase] = useState<Phase>("idle");
  const [imageVersion, setImageVersion] = useState(0);
  const [frozenUrl, setFrozenUrl] = useState("");
  const [frozenLoaded, setFrozenLoaded] = useState(false);
  const frozenImg = useRef<HTMLImageElement>(null);
  const frozen = useRef(new FrozenPreview());
  useEffect(() => () => frozen.current.clear(), []);
  const clearFrozenPreview = () => { frozen.current.clear(); setFrozenUrl(""); setFrozenLoaded(false); };
  const [image, setImage] = useState<ImageDto | null>(null);
  const [annotatorStatus, setAnnotatorStatus] = useState("");
  const [selectHint, setSelectHint] = useState("");
  const [toast, setToast] = useState("");
  const [rect, setRect] = useState<{ x: number; y: number; w: number; h: number } | null>(null);
  const [cursor, setCursor] = useState<{ x: number; y: number } | null>(null);
  const [settings, setSettings] = useState<SettingsView | null>(null);
  const [showGuide, setShowGuide] = useState(false);
  const [guideFirstRun, setGuideFirstRun] = useState(false);
  const [colorFormat, setColorFormat] = useState<ColorFormat>("hex");
  const sampledColor = useRef<SampledColor | null>(null);
  /** 递增即请求 Annotator 切到取色工具 */
  const [pickRequest, setPickRequest] = useState(0);
  const [hoverRect, setHoverRect] = useState<typeof rect>(null);
  const hoverQuery = useRef({ pending: false, at: 0 });
  const pointer = useRef({ x: 0, y: 0 });
  const pointerRevision = useRef(0);
  const geometry = useRef({ scale: 1, ox: 0, oy: 0 });
  const drag = useRef<{ x0: number; y0: number } | null>(null);
  const session = useRef(new CaptureSession());
  const scrollMode = useRef(false);
  const activeScroll = useRef<number | null>(null);
  const visibilityRevision = useRef(0);
  const editorEscape = useRef<(() => void) | null>(null);
  const lastEscape = useRef(-1000);
  const selectionReleased = useRef(0);

  const resetCaptureView = () => {
    clearFrozenPreview();
    setImage(null); setAnnotatorStatus(""); setSelectHint(""); setRect(null); setHoverRect(null); setCursor(null);
    setShowGuide(false);
    setPhase("idle");
  };

  const toastTimer = useRef(0);
  const flash = (s: string) => {
    setToast(s);
    window.clearTimeout(toastTimer.current);
    if (s) toastTimer.current = window.setTimeout(() => setToast(""), 4000);
  };

  // 常驻启动只读设置；说明页由用户从托盘主动打开。
  useEffect(() => {
    (async () => {
      try {
        const s = await ipc.settingsGet();
        annotationPreferences.hydrate(s.annotation_preferences ?? {});
        setSettings(s);
      } catch { /* 原型模式 */ }
    })();
  }, []);

  /** 隐藏/显示透明选区窗口。抓屏前必须隐藏，否则遮罩与高亮框会被拍进图里。
   *  显示时要和 Rust 侧 reveal_overlay 做同样三件套：show + 置顶 + 聚焦，
   *  否则标注窗可能被压在下面、键盘焦点不在它身上 → Enter 不生效。 */
  const setOverlay = async (show: boolean) => {
    const revision = ++visibilityRevision.current;
    if (!ipc.isTauri()) return;
    try {
      if (show) {
        await new Promise<void>((resolve) => {
          const timer = setTimeout(resolve, 40);
          requestAnimationFrame(() => { clearTimeout(timer); resolve(); });
        });
      }
      if (revision !== visibilityRevision.current) return;
      await ipc.overlayVisible(show);
    } catch (e) { flash(`窗口操作失败：${e}`); }
  };
  const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

  /** 取窗口的屏幕偏移（物理像素）与缩放因子。
   *
   *  为什么需要偏移：前端拖拽得到的是**相对窗口**的 CSS 坐标；
   *  抓屏 API 要的是**屏幕绝对**物理坐标。窗口铺满显示器时偏移就是显示器原点，
   *  但窗口被移动/未铺满时必须把偏移算进去，否则整片抓错。
   *
   *  注意：必须用 `getCurrentWindow()`（Window 类有这些方法），
   *  `getCurrentWebviewWindow()` 返回的 WebviewWindow **没有**。
   */
  const getGeometry = async (): Promise<{ scale: number; ox: number; oy: number }> => {
    try {
      const { getCurrentWindow } = await import("@tauri-apps/api/window");
      const w = getCurrentWindow();
      const [scale, pos] = await Promise.all([w.scaleFactor(), w.innerPosition()]);
      return { scale, ox: pos.x, oy: pos.y };
    } catch (e) {
      if (ipc.isTauri()) throw e;
      return { scale: 1, ox: 0, oy: 0 };
    }
  };

  // ---------------------------------------------------------- 抓屏 → 标注
  const doCapture = useCallback(async (mode: "area" | "full" | "window" = "area", roi?: typeof rect) => {
    const id = session.current.next();
    activeScroll.current = null;
    setPhase("capturing");
    try {
      const r = roi ?? rect ?? { x: 0, y: 0, w: 800, h: 600 };
      if (frozen.current.id !== undefined) {
        setImage(null); setImageVersion(n => n + 1); setPhase("annotating");
        console.info("KYX selection ready", performance.now()); return;
      }
      flash("正在抓屏…");
      const g = await getGeometry();
      if (!session.current.isCurrent(id)) return;
      const snapshotId = frozen.current.id;
      if (snapshotId === undefined) {
        await setOverlay(false);
        await sleep(140);
      }
      if (!session.current.isCurrent(id)) return;
      const img = await ipc.capture({ ...r, mode, scale: g.scale, origin: [g.ox, g.oy], snapshot_id: snapshotId });
      if (!session.current.isCurrent(id)) return;
      setImageVersion((n) => n + 1);
      setImage(img);
      setPhase("annotating");
      flash("标注后 Enter 复制 · Esc 取消");
      if (snapshotId === undefined) await setOverlay(true);
    } catch (e) {
      if (!session.current.isCurrent(id)) return;
      const msg = `抓屏失败：${e}`;
      void ipc.trayNotice(msg).catch(() => {});
      await finishCapture(msg);
    }
  }, [rect]);

  // ---------------------------------------------------------- 滚动长截图（Rust 主导）
  const doScroll = useCallback(async (roi?: typeof rect, mode: "auto" | "manual" = "manual") => {
    if (activeScroll.current !== null) return;
    const id = session.current.next();
    activeScroll.current = id;
    clearFrozenPreview();
    setAnnotatorStatus("");
    setPhase("scrolling");
    try {
      const r = roi ?? rect;
      if (!r) throw new Error("请先框选滚动区域");
      flash(mode === "manual"
        ? "自己滚页面 · 操作条可识别文字、复制或保存 · Esc 取消"
        : "自动滚动中 · 点「手动」可停住");
      const g = await getGeometry();
      if (!session.current.isCurrent(id)) return;
      await setOverlay(false);
      await sleep(140);
      if (!session.current.isCurrent(id)) return;
      await ipc.scrollRun({
        ...r, request_id: id, clicks: 1, settle_ms: 260, scale: g.scale, origin: [g.ox, g.oy], mode,
      });
    } catch (e) {
      if (!session.current.isCurrent(id)) return;
      activeScroll.current = null;
      const errText = String(e);
      if (errText.includes("太矮")) {
        scrollMode.current = true;
        setRect(null);
        setSelectHint("滚动选区太矮，请框高一点（超过 80 像素）");
        setPhase("selecting");
        await setOverlay(true);
      } else {
        const msg = `启动滚动失败：${errText}`;
        void ipc.trayNotice(msg).catch(() => {});
        await finishCapture(msg);
      }
    }
  }, [rect]);

  // ---------------------------------------------------------- 贴图
  const doPin = useCallback(async () => {
    try {
      await ipc.pinClipboard();
      flash("已贴图 ✓");
    } catch (e) {
      flash(`贴图失败：${e}`);
      void ipc.trayNotice(`贴图失败：${e}`).catch(() => {});
    }
  }, []);

  const beginSelection = (scroll: boolean, snapshotId?: number) => {
    const id = session.current.next();
    visibilityRevision.current++;
    frozen.current.start(snapshotId);
    setFrozenUrl("");
    setFrozenLoaded(false);
    sampledColor.current = null;
    if (snapshotId !== undefined) {
      void (async () => {
        const started = performance.now();
        const url = await ipc.snapshotPreview(snapshotId);
        try {
          const preview = new Image(); preview.src = url;
          await preview.decode();
          if (!session.current.isCurrent(id)) { URL.revokeObjectURL(url); return; }
          if (!frozen.current.adopt(snapshotId, url)) return;
          setFrozenUrl(url);
          await setOverlay(true);
          void ipc.snapshotReady(snapshotId, Math.round(performance.now() - started)).catch(() => {});
        } catch (e) { URL.revokeObjectURL(url); throw e; }
      })().catch((e) => {
        if (!session.current.isCurrent(id)) return;
        const msg = `定格画面加载失败：${e}`;
        void ipc.trayNotice(msg).catch(() => {});
        void finishCapture(msg);
      });
    }
    const revision = ++pointerRevision.current;
    const fallback = { x: window.innerWidth / 2, y: window.innerHeight / 2 };
    pointer.current = fallback;
    setHoverRect(null);
    activeScroll.current = null;
    void ipc.scrollStop().catch(() => {});
    scrollMode.current = scroll;
    drag.current = null;
    setShowGuide(false);
    setImage(null); setAnnotatorStatus(""); setSelectHint(""); setRect(null); setCursor(fallback); setPhase("selecting");
    flash(scroll ? "框选滚动区域 · 松开即开始" : "拖拽框选区域 · 松开即截图");
    // 快捷键一按就显示鼠标附近的提示与窗口预选，不等第一次 mousemove。
    // 如果用户已经移动或开始拖拽，迟到的初始坐标不能覆盖当前手势。
    void (async () => {
      const g = await getGeometry();
      if (!session.current.isCurrent(id)) return;
      geometry.current = g;
      if (!ipc.isTauri()) return;
      const { cursorPosition } = await import("@tauri-apps/api/window");
      const current = await cursorPosition();
      if (!session.current.isCurrent(id) || pointerRevision.current !== revision || drag.current) return;
      const point = {
        x: Math.max(0, Math.min(window.innerWidth, (current.x - g.ox) / g.scale)),
        y: Math.max(0, Math.min(window.innerHeight, (current.y - g.oy) / g.scale)),
      };
      pointer.current = point;
      setCursor(point);
      void updateHover(point);
    })().catch(() => { /* 读不到全局鼠标时，保留提示和普通拖拽。 */ });
  };

  const finishCapture = async (message: string) => {
    const id = session.current.next();
    visibilityRevision.current++;
    activeScroll.current = null;
    drag.current = null;
    scrollMode.current = false;
    const hideStarted = performance.now();
    try {
      await ipc.captureEnd();
      void ipc.timing("output_hide", performance.now() - hideStarted).catch(() => {});
    } catch (e) {
      if (ipc.isTauri()) { flash(`收起窗口失败：${e}`); return; }
    }
    if (!session.current.isCurrent(id)) return;
    // 窗口收起之后才清掉底图和遮罩，结束时不先闪出一帧桌面。
    resetCaptureView();
    flash(message);
  };
  const cancel = () => { void finishCapture("已取消"); };
  const routeEscape = () => {
    const now = performance.now(); if (now - lastEscape.current < 80) return; lastEscape.current = now;
    if (editorEscape.current) editorEscape.current(); else cancel();
  };

  // ---------------------------------------------------------- 全局热键 + 滚动事件
  // 用 ref 持有最新回调，让监听只注册一次。
  // 否则 doPin 依赖 image，每次截图后监听器全部重建，中间会丢事件。
  const doPinRef = useRef(doPin);
  useEffect(() => { doPinRef.current = doPin; }, [doPin]);
  const doScrollRef = useRef(doScroll);
  useEffect(() => { doScrollRef.current = doScroll; }, [doScroll]);
  const rectRef = useRef(rect);
  useEffect(() => { rectRef.current = rect; }, [rect]);

  // phase 同理（pick_color / 悬停取色分支需要最新状态，不重建全局监听）
  const phaseRef = useRef<Phase>("idle");
  useEffect(() => { phaseRef.current = phase; }, [phase]);
  const showGuideRef = useRef(false);
  useEffect(() => { showGuideRef.current = showGuide; }, [showGuide]);
  const colorFormatRef = useRef<ColorFormat>("hex");
  useEffect(() => { colorFormatRef.current = colorFormat; }, [colorFormat]);
  const colorHotkeyRef = useRef("C");
  useEffect(() => { colorHotkeyRef.current = settings?.hotkeys.color || "C"; }, [settings]);

  useEffect(() => {
    const scope = listenerScope();
    void Promise.all([
      scope.add(listen<{ action: string; key: string; snapshot_id?: number }>("kxy://hotkey", (ev) => {
        if (!scope.active) return;
        const a = ev.payload.action;
        if (a === "capture") {
          if (phaseRef.current === "scrolling") return;
          beginSelection(false, ev.payload.snapshot_id);
        }
        else if (a === "capture_error") { const msg = `截图失败：${ev.payload.key}`; void ipc.trayNotice(msg).catch(() => {}); void finishCapture(msg); }
        else if (a === "capture_scroll") {
          if (phaseRef.current === "scrolling") { void ipc.scrollStop(); return; }
          beginSelection(true);
        }
        else if (a === "pin") void doPinRef.current();
        else if (a === "cancel") routeEscape();
        else if (a === "guide") {
          const id = session.current.next(); activeScroll.current = null;
          visibilityRevision.current++;
          drag.current = null; scrollMode.current = false;
          void ipc.scrollStop().catch(() => {});
          resetCaptureView(); setGuideFirstRun(false);
          void ipc.settingsGet().then((s) => {
            if (session.current.isCurrent(id)) { setSettings(s); setShowGuide(true); }
          }).catch((e) => { if (session.current.isCurrent(id)) flash(`读取设置失败：${e}`); });
        } else if (a === "pick_color" && phaseRef.current === "annotating") {
          setPickRequest((n) => n + 1);
        }
      })),
      scope.add(listen<{ request_id: number; result: CmdResultLike<ScrollFinish> }>("kxy://scroll-done", (ev) => {
        if (!scope.active || ev.payload.request_id !== activeScroll.current
          || !session.current.isCurrent(ev.payload.request_id)) return;
        activeScroll.current = null;
        const r = ev.payload.result;
        if (r?.ok && r.data) {
          if (r.data.stop_reason === "cancelled") {
            void finishCapture("已取消");
            return;
          }
          if (r.data.saved) {
            const savedMsg = `长图已保存到 ${folderLabel(r.data.saved)}`;
            void ipc.trayNotice(savedMsg).catch(() => {});
            void finishCapture(savedMsg);
            return;
          }
          if (r.data.copied) {
            void finishCapture(`长图已复制：${r.data.image.w} × ${r.data.image.h} px`);
            return;
          }
          const reasons: Record<string, string> = {
            bottom: "已到底", max_height: "达到高度上限", max_frames: "达到帧数上限",
            user_stop: "已完成", annotate: "框内可滚动标注，Enter 复制",
            unstable: "画面持续变化，保留已拼接部分", exhausted: "完成",
          };
          const summary = `已拼 ${r.data.image.h}px · ${reasons[r.data.stop_reason] ?? r.data.stop_reason}`;
          setAnnotatorStatus(summary);
          setImageVersion((n) => n + 1);
          setImage(r.data.image);
          setPhase("annotating");
          void setOverlay(true);
        } else {
          const msg = `滚动失败：${r?.err ?? "无结果"}`;
          void ipc.trayNotice(msg).catch(() => {});
          void finishCapture(msg);
        }
      })),
      scope.add(listen<ScrollProgress>("kxy://scroll-progress", (ev) => {
        if (!scope.active || ev.payload.request_id !== activeScroll.current) return;
        const p = ev.payload;
        flash(`滚动中 · 第 ${p.frames} 帧 · 位移 ${p.delta}px · 已拼 ${p.height}px`);
      })),
    ]).catch((e) => { if (ipc.isTauri()) flash(`事件监听失败：${e}`); });
    return () => scope.dispose();
  }, []);

  const quickPickColor = async () => {
    const img = frozenImg.current;
    if (!img || img.naturalWidth <= 0) return;
    let sample = sampledColor.current;
    if (!sample) {
      const { px, py } = sampleImagePixelCoords(
        pointer.current,
        { w: window.innerWidth, h: window.innerHeight },
        { w: img.naturalWidth, h: img.naturalHeight },
      );
      const pc = document.createElement("canvas");
      pc.width = 1; pc.height = 1;
      const pg = pc.getContext("2d");
      if (!pg) return;
      pg.drawImage(img, px, py, 1, 1, 0, 0, 1, 1);
      const d = pg.getImageData(0, 0, 1, 1).data;
      sample = { r: d[0] ?? 0, g: d[1] ?? 0, b: d[2] ?? 0, px, py };
    }
    const fmt = colorFormatRef.current;
    const pickedText = formatPixelColor(sample.r, sample.g, sample.b, fmt);
    try {
      if (ipc.isTauri()) {
        await ipc.pickColorCopy(sample.r, sample.g, sample.b, fmt);
      } else {
        await navigator.clipboard?.writeText(pickedText);
      }
      await finishCapture(`已复制 ${pickedText}`);
    } catch (e) {
      flash(`取色复制失败：${e}`);
    }
  };

  // Esc 在没有全局注册权限时仍能取消；F1 选区未开框时支持 Shift 切色值格式、C 键一步取色即走。
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.isComposing || e.defaultPrevented) return;
      const target = e.target as HTMLElement | null;
      if (target && (/^(INPUT|TEXTAREA|SELECT)$/.test(target.tagName) || target.isContentEditable)) return;
      if (e.key === "Escape") { e.preventDefault(); routeEscape(); return; }
      if (phaseRef.current !== "selecting" || showGuideRef.current || scrollMode.current) return;
      if (e.key === "Shift" && !e.repeat) {
        setColorFormat((prev) => nextColorFormat(prev));
        return;
      }
      if (!drag.current && !e.repeat && specMatchesKey(e, colorHotkeyRef.current)) {
        e.preventDefault();
        void quickPickColor();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // ---------------------------------------------------------- 选区拖拽
  const onDown = (e: React.PointerEvent) => {
    if (phase !== "selecting" || e.button !== 0) return;
    drag.current = { x0: e.clientX, y0: e.clientY };
    setRect({ x: e.clientX, y: e.clientY, w: 0, h: 0 });
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  };
  const updateHover = async (point: { x: number; y: number }) => {
    const now = performance.now();
    if (hoverQuery.current.pending || now - hoverQuery.current.at < 100) return;
    hoverQuery.current = { pending: true, at: now };
    const id = session.current.id;
    const g = geometry.current;
    try {
      const candidate = await ipc.hoverWindow({
        x: Math.round(g.ox + point.x * g.scale), y: Math.round(g.oy + point.y * g.scale),
      });
      if (!session.current.isCurrent(id) || drag.current || phaseRef.current !== "selecting") return;
      if (Math.abs(pointer.current.x - point.x) > 8 || Math.abs(pointer.current.y - point.y) > 8) return;
      setHoverRect(candidate ? windowToSelection(candidate, g, { w: window.innerWidth, h: window.innerHeight }) : null);
    } catch { /* 不支持窗口识别的平台仍可正常拖拽框选。 */ }
    finally { hoverQuery.current.pending = false; }
  };

  const onMove = (e: React.PointerEvent) => {
    pointerRevision.current++;
    const point = { x: e.clientX, y: e.clientY };
    pointer.current = point;
    setCursor(point);
    if (!drag.current) { void updateHover(point); return; }
    const { x0, y0 } = drag.current;
    setRect(selectionFromPoints({ x: x0, y: y0 }, { x: e.clientX, y: e.clientY },
      { w: window.innerWidth, h: window.innerHeight }));
  };
  const onUp = (e: React.PointerEvent) => {
    if (!drag.current || phase !== "selecting") return;
    const { x0, y0 } = drag.current;
    drag.current = null;
    let r = selectionFromPoints({ x: x0, y: y0 }, { x: e.clientX, y: e.clientY },
      { w: window.innerWidth, h: window.innerHeight });
    if (r.w < 2 && r.h < 2 && hoverRect) r = hoverRect;
    if (r.w < 2 || r.h < 2) { setRect(null); return; }
    if (scrollMode.current && Math.round(r.h * (geometry.current.scale || 1)) <= 80) {
      setRect(null);
      setSelectHint("滚动选区太矮，请框高一点（超过 80 像素）");
      return;
    }
    setSelectHint("");
    selectionReleased.current = performance.now();
    setRect(r);
    const scroll = scrollMode.current;
    scrollMode.current = false;
    if (scroll) void doScroll(r, "manual");
    else void doCapture("area", r);
  };

  // ---------------------------------------------------------- 渲染
  const showSelector = phase === "selecting" || phase === "capturing";
  const previewRect = rect ?? hoverRect;
  // 原图对象保持稳定，工具切换不会重复解码长图。
  const viewId = session.current.id;
  const imgEl = frozenImg.current;
  const canMagnify = phase === "selecting" && !scrollMode.current && frozenLoaded && !!imgEl && imgEl.naturalWidth > 0 && !!cursor;
  const magPx = canMagnify
    ? sampleImagePixelCoords(cursor!, { w: window.innerWidth, h: window.innerHeight }, { w: imgEl!.naturalWidth, h: imgEl!.naturalHeight })
    : null;
  return (
    <div className="app">
      {frozenUrl && phase !== "idle" && (
        <img ref={frozenImg} className="frozen-desktop" src={frozenUrl} onLoad={() => setFrozenLoaded(true)} alt="" draggable={false} />
      )}
      {phase === "annotating" && (image || frozenUrl) && rect && (
        <Annotator
          key={imageVersion}
          imageSrc=""
          image={image ?? undefined}
          snapshotId={image ? undefined : frozen.current.id}
          started={selectionReleased.current}
          bounds={rect}
          pickRequest={pickRequest}
          frozenSrc={image ? undefined : frozenUrl}
          scale={geometry.current.scale}
          onBounds={setRect}
          isCurrent={() => session.current.isCurrent(viewId)}
          escapeRef={editorEscape}
          onCancel={cancel}
          onComplete={(message) => {
            if (session.current.isCurrent(viewId)) void finishCapture(message);
          }}
          onScroll={() => { if (rect) void doScroll(rect, "manual"); }}
          colorKey={settings?.hotkeys.color}
          initialStatus={annotatorStatus}
        />
      )}
      {showSelector && (
        <div className="selector" onPointerDown={onDown} onPointerMove={onMove} onPointerUp={onUp}
          onContextMenu={(e) => { e.preventDefault(); cancel(); }}
          onPointerCancel={() => { drag.current = null; setRect(null); }}>
          <SelectionShade rect={previewRect} />
          {previewRect && previewRect.w > 0 && previewRect.h > 0 && (
            <div className={`rubber ${rect ? "is-dragging" : "is-hover"}`} style={{ left: previewRect.x, top: previewRect.y, width: previewRect.w, height: previewRect.h }}>
              <span className={`size ${previewRect.y < 34 ? "inside" : ""}`}>{previewRect.w} × {previewRect.h}</span>
            </div>
          )}
          {canMagnify && magPx && cursor && imgEl && (
            <Magnifier
              cursor={cursor}
              viewport={{ w: window.innerWidth, h: window.innerHeight }}
              source={imgEl}
              sourcePixel={magPx}
              displayCoord={{
                x: Math.round(geometry.current.ox) + magPx.px,
                y: Math.round(geometry.current.oy) + magPx.py,
              }}
              format={colorFormat}
              hint={drag.current
                ? "Shift 切 HEX/RGB · 松开完成框选"
                : `${settings?.hotkeys.color || "C"} 复制色值 · Shift 切格式`}
              onSample={(s) => { sampledColor.current = s; }}
            />
          )}
          {cursor && !drag.current && !canMagnify && (
            <div className="cursor-tip" style={{
              left: Math.max(8, Math.min(cursor.x + 18, window.innerWidth - 170)),
              top: Math.max(8, Math.min(cursor.y + 22, window.innerHeight - 40)),
            }}>{selectHint || (scrollMode.current ? "拖拽滚动区域" : hoverRect ? "单击此窗口 / 拖拽框选" : "拖拽截图")}</div>
          )}
        </div>
      )}
      {toast && phase === "idle" && !showGuide && (
        <div className="capture-notice" role="status">
          <span>{toast}</span><button onClick={() => setToast("")} aria-label="关闭提示"><ToolIcon name="close" size={16} /></button>
        </div>
      )}

      {showGuide && settings && (
        <GuidePanel
          settings={settings}
          firstRun={guideFirstRun}
          onClose={() => {
            setShowGuide(false);
            // 引导页关掉后，如果没有进入截图流程，就把窗口收回托盘，
            // 兑现「启动后不占用任何窗口」。
            if (phase === "idle") void finishCapture("");
          }}
          onSaveHotkeys={async (h) => {
            const r = await ipc.settingsSaveHotkeys(h);
            setSettings(await ipc.settingsGet());
            return { ok: r.ok, failed: r.failed };
          }}
          onToggleAutostart={async (enabled) => {
            const r = await ipc.settingsSetAutostart(enabled);
            setSettings((s) => s ? { ...s, autostart: r.enabled, autostart_actual: r.enabled } : s);
            return r.enabled;
          }}
          onDismissOnboarding={async (done) => {
            await ipc.settingsOnboarding(done);
            setSettings((s) => s ? { ...s, onboarding_done: done } : s);
          }}
          onPickSaveDir={async () => {
            const next = await ipc.settingsPickSaveDir();
            if (next) setSettings(next);
            return next;
          }}
          onSaveDir={async (dir) => {
            const next = await ipc.settingsSetSaveDir(dir);
            setSettings(next);
            return next;
          }}
          onOpenSaveDir={() => ipc.settingsOpenSaveDir()}
        />
      )}
    </div>
  );
}

type CmdResultLike<T> = { ok: boolean; data?: T; err?: string };

function folderLabel(filePath: string): string {
  const parts = filePath.split(/[\\/]/).filter(Boolean);
  return parts.length >= 2 ? parts[parts.length - 2]! : "指定文件夹";
}

createRoot(document.getElementById("root")!).render(<React.StrictMode><App /></React.StrictMode>);
