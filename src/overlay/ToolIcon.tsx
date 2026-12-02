import type { ReactNode } from "react";
import type { ToolId } from "./tools";

export type ActionIcon =
  | "undo" | "scroll" | "save" | "pin" | "close" | "check" | "ocr" | "split" | "more";
/** 只在 public/*.html 独立窗口里内联的图标；也登记在这里，保证总览页与路径同源。 */
export type WindowIcon = "zoomIn" | "zoomOut" | "minimize" | "grip";
export type IconName = ToolId | ActionIcon | WindowIcon;

const solid = { fill: "currentColor", stroke: "none" } as const;

/**
 * 框一下 · 界面图标（唯一来源）。
 *
 * 网格 24×24，主体落在 4–20，最外不超过 3–21；线宽 1.7、圆端点、圆折角，描边取 currentColor。
 * 实心只用于小面积（马赛克格、圆点），整排工具条的视觉重量保持一致。
 * 容器类形状圆角 2；标注形状（矩形）圆角 1.5，贴近实际画出的直角框。
 * public/pin.html、scroll.html、scroll-preview.html 内联了同样的路径，改这里时一并同步。
 */
export const ICONS: Record<IconName, ReactNode> = {
  // ---- 标注工具
  rect: <rect x="4" y="5" width="16" height="14" rx="1.5" />,
  ellipse: <ellipse cx="12" cy="12" rx="8" ry="7" />,
  arrow: <path d="M5 19 19 5M9 5h10v10" />,
  // 笔尖对称，箍线不出笔身。
  pen: <><path d="M3.5 19.5 5 15 16 4a2.12 2.12 0 0 1 3 3L8 18Z" /><path d="m14 6 3 3" /></>,
  text: <path d="M5 6V4h14v2M12 4v16M8 20h8" />,
  // 框内两格对角棋盘：认得出是马赛克，又不比相邻线性图标更黑。
  mosaic: <><rect x="4" y="4" width="16" height="16" rx="2" /><path d="M7 7h5v5H7ZM12 12h5v5h-5Z" {...solid} /></>,
  number: <><circle cx="12" cy="12" r="8" /><path d="m10 8.5 2-1v9M10 16.5h4" /></>,
  // 荧光笔 + 一道半透明色带，对应高亮工具实际画出的 35% 透明粗线。
  highlight: <>
    <path d="M9 11 16 4l4 4-7 7Z" /><path d="M9 11 8 14l2 2 3-1" />
    <path d="M4.5 19.5h10" strokeWidth="3" opacity=".4" />
  </>,
  // 滴管：管身、箍环、胶头与一滴。
  pick: <path d="m14 4 6 6M5 16l9-9 3 3-9 9H5v-3ZM4 20l1-1M14 7l3-3a2.1 2.1 0 0 1 3 3l-3 3" />,

  // ---- 动作
  undo: <path d="m8 5-5 5 5 5M3 10h11a6 6 0 0 1 6 6v3" />,
  scroll: <><rect x="5" y="3" width="14" height="18" rx="2" /><path d="M12 7v10m-3-3 3 3 3-3" /></>,
  // 软盘收进 16 单位，与矩形、马赛克同一视觉尺寸。
  save: <><path d="M18 20H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h9l5 5v9a2 2 0 0 1-2 2Z" /><path d="M16 20v-6H8v6M8 4v4h6" /></>,
  // 正立图钉：帽、钉身、外张底座、钉针；小尺寸下比斜钉更利落。
  pin: <path d="M8 3.5h8M9.5 3.5V9l-3 4.5h11l-3-4.5V3.5M12 13.5v7" />,
  close: <path d="m6 6 12 12M18 6 6 18" />,
  check: <path d="m4 12 5 5L20 6" />,
  // 识别文字：四角取景框 + 两行字。
  ocr: <>
    <path d="M4 8V6a2 2 0 0 1 2-2h2M16 4h2a2 2 0 0 1 2 2v2M20 16v2a2 2 0 0 1-2 2h-2M8 20H6a2 2 0 0 1-2-2v-2" />
    <path d="M8 9.5h8M8 14.5h5" />
  </>,
  // 分段复制：一张长图切成上下两段。
  split: <><rect x="5" y="3" width="14" height="7.5" rx="2" /><rect x="5" y="13.5" width="14" height="7.5" rx="2" /></>,
  more: <><circle cx="5.5" cy="12" r="1.6" {...solid} /><circle cx="12" cy="12" r="1.6" {...solid} /><circle cx="18.5" cy="12" r="1.6" {...solid} /></>,

  // ---- 独立窗口（贴图、长截图条、已截预览）
  zoomIn: <><circle cx="11" cy="11" r="7" /><path d="m20 20-4-4M8 11h6M11 8v6" /></>,
  zoomOut: <><circle cx="11" cy="11" r="7" /><path d="m20 20-4-4M8 11h6" /></>,
  minimize: <path d="M5 12h14" />,
  grip: <>
    <circle cx="9" cy="6" r="1.5" {...solid} /><circle cx="15" cy="6" r="1.5" {...solid} />
    <circle cx="9" cy="12" r="1.5" {...solid} /><circle cx="15" cy="12" r="1.5" {...solid} />
    <circle cx="9" cy="18" r="1.5" {...solid} /><circle cx="15" cy="18" r="1.5" {...solid} />
  </>,
};

/** 工具条默认 18px；说明面板与提示条的关闭用 16px。 */
export function ToolIcon({ name, size = 18 }: { name: IconName; size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor"
      strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      {ICONS[name]}
    </svg>
  );
}
