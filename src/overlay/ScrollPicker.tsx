import { useLayoutEffect, useRef, useState } from "react";
import { placeToolbar, type SelectionRect } from "./layout";
import { ToolIcon } from "./ToolIcon";

/** 和 F1 工具条共用贴边定位，操作始终跟着本次选框。 */
export function ScrollPicker({ bounds, onStart, onCancel }: {
  bounds: SelectionRect;
  onStart: (mode: "manual" | "auto") => void;
  onCancel: () => void;
}) {
  const toolbar = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ w: 220, h: 42 });
  const [viewport, setViewport] = useState({ w: window.innerWidth, h: window.innerHeight });
  useLayoutEffect(() => {
    const element = toolbar.current;
    if (!element) return;
    const measure = () => {
      const r = element.getBoundingClientRect();
      setSize(previous => previous.w === r.width && previous.h === r.height
        ? previous : { w: r.width, h: r.height });
    };
    const resize = () => setViewport({ w: window.innerWidth, h: window.innerHeight });
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    window.addEventListener("resize", resize);
    return () => { observer.disconnect(); window.removeEventListener("resize", resize); };
  }, []);
  const position = placeToolbar(bounds, size, viewport);
  return <div ref={toolbar} className="floating-toolbar capture-toolbar scroll-pick"
    role="toolbar" aria-label="长截图方式" data-side={position.side}
    style={{ left: position.left, top: position.top, maxWidth: viewport.w - 16 }}
    onPointerDown={e => e.stopPropagation()} onPointerUp={e => e.stopPropagation()}
    onPointerMove={e => e.stopPropagation()} onPointerCancel={e => e.stopPropagation()}>
    <button type="button" className="capture-button scroll-mode" title="自己滚动页面，程序自动拼接"
      onClick={() => onStart("manual")}>手动滚动</button>
    <button type="button" className="capture-button scroll-mode" title="自动向下滚动，也可随时切回手动"
      onClick={() => onStart("auto")}>自动滚动</button>
    <span className="capture-separator" />
    <button type="button" className="capture-button cancel" aria-label="取消长截图" title="取消 (Esc)"
      onClick={onCancel}><ToolIcon name="close" /></button>
  </div>;
}
