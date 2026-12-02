/// 前端 ↔ Rust 的唯一通道。浏览器里直接打开 demo/overlay.html 时用 mock，不报错。

import type { AnnotationPreferences } from "./overlay/preferences";
import type { SelectionRect } from "./overlay/layout";

type CmdResult<T> = { ok: boolean; data?: T; err?: string };

const isTauri = () => typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!isTauri()) throw new Error("当前是原型模式（未接 Rust 内核）");
  const { invoke: tauriInvoke } = await import("@tauri-apps/api/core");
  const r = (await tauriInvoke(cmd, args)) as CmdResult<T>;
  if (!r.ok) throw new Error(r.err ?? "未知后端错误");
  return r.data as T;
}

export interface ImageDto { w: number; h: number; rgb_base64: string }
export interface ScrollFinish {
  image: ImageDto;
  deltas: number[]; skipped: number[]; stop_reason: string;
  copied?: boolean;
  saved?: string;
}
export interface ScrollProgress {
  request_id: number;
  frames: number; delta: number; residual: number; height: number;
}

export interface Hotkeys {
  capture: string; scroll: string; pin: string; color: string; quit: string;
}

export interface SettingsView {
  hotkeys: Hotkeys;
  annotation_preferences?: AnnotationPreferences;
  autostart: boolean;
  onboarding_done: boolean;
  /** 系统实际自启状态（以系统为准） */
  autostart_actual: boolean;
  /** 启动或上次保存时没注册上的全局热键 */
  hotkey_failed?: string[];
  save_dir: string;
  save_dir_default: string;
  save_dir_custom: boolean;
  save_dir_warning?: string;
}

export const ipc = {
  isTauri,

  /** 真实抓屏：mode = area | full | window。
   *  scale = window.scaleFactor()，origin = window.innerPosition()（物理坐标） */
  capture: (a: {
    x: number; y: number; w: number; h: number; mode?: string;
    scale?: number; origin?: [number, number]; snapshot_id?: number;
  }) => invoke<ImageDto>("cmd_capture", { args: a }),

  annotationPreferences: (args: AnnotationPreferences) => invoke<boolean>("cmd_settings_annotation_preferences", { args }),
  timing: (stage: "selection_ready" | "output_hide", elapsed: number) => invoke<boolean>("cmd_capture_timing", { stage, elapsedMs: Math.round(elapsed) }),
  snapshotCrop: async (snapshot_id: number, region: SelectionRect): Promise<string> => {
    const { invoke: rawInvoke } = await import("@tauri-apps/api/core");
    const bytes = await rawInvoke<ArrayBuffer>("cmd_snapshot_crop", { args: { snapshot_id, ...region } });
    return URL.createObjectURL(new Blob([bytes], { type: "image/bmp" }));
  },
  snapshotReady: (id: number, elapsed_ms: number) => invoke<boolean>("cmd_snapshot_ready", { id, elapsedMs: elapsed_ms }),
  snapshotPreview: async (id: number): Promise<string> => {
    const { invoke: rawInvoke } = await import("@tauri-apps/api/core");
    const bytes = await rawInvoke<ArrayBuffer>("cmd_snapshot_preview", { id });
    return URL.createObjectURL(new Blob([bytes], { type: "image/bmp" }));
  },

  hoverWindow: (point: { x: number; y: number }) =>
    invoke<{ x: number; y: number; w: number; h: number } | null>("cmd_hover_window", { args: point }),

  scrollStart: (a: { x: number; y: number; w: number; h: number; max_height?: number; max_frames?: number }) =>
    invoke<{ session: boolean; roi: [number, number] }>("cmd_capture_scroll_start", { args: a }),
  scrollPush: (a: ImageDto) =>
    invoke<{ frames: number; last_delta: number; residual: number }>("cmd_capture_scroll_push", { args: a }),
  scrollFinish: () => invoke<ScrollFinish>("cmd_capture_scroll_finish"),

  /** Rust 主导的完整滚动循环（推荐）。
   *  scale = window.scaleFactor()，origin = window.innerPosition()（物理坐标） */
  scrollRun: (a: {
    request_id: number;
    x: number; y: number; w: number; h: number;
    clicks?: number; settle_ms?: number; max_height?: number; max_frames?: number;
    scale?: number; origin?: [number, number];
    mode?: "auto" | "manual";
  }) => invoke<boolean>("cmd_capture_scroll_run", { args: a }),
  scrollStop: () => invoke<boolean>("cmd_capture_scroll_stop"),
  captureEnd: () => invoke<boolean>("cmd_capture_end"),
  overlayVisible: (visible: boolean) => invoke<boolean>("cmd_overlay_visible", { visible }),

  stitch: (frames: ImageDto[], config?: Record<string, unknown>) =>
    invoke<ScrollFinish>("cmd_stitch_frames", { args: { frames, config: config ?? null } }),

  pickColor: (r: number, g: number, b: number) =>
    invoke<{ hex: string; rgb: string; text: string }>("cmd_pick_color", { args: { r, g, b } }),
  pickColorCopy: (r: number, g: number, b: number, format: "hex" | "rgb") =>
    invoke<{ hex: string; rgb: string; text: string }>("cmd_pick_color", { args: { r, g, b, copy: true, format } }),

  output: (spec: string, image: ImageDto) =>
    invoke<{ targets: string[]; expanded: string[] }>("cmd_output", { args: { spec, image } }),

  ocr: (image: ImageDto) => invoke<{ text: string; segments: number }>("cmd_ocr", { args: image }),
  ocrGet: () => invoke<string>("cmd_ocr_get"),
  ocrCopy: (text: string) => invoke<boolean>("cmd_ocr_copy", { text }),

  saveImage: (image: ImageDto) => invoke<string>("cmd_save_image", { args: image }),

  pin: (image: ImageDto) => invoke<boolean>("cmd_pin", { args: image }),
  pinGet: () => invoke<ImageDto>("cmd_pin_get"),

  pinClipboard: async () => {
    const { readImage } = await import("@tauri-apps/plugin-clipboard-manager");
    const image = await readImage();
    try {
      const [size, rgba] = await Promise.all([image.size(), image.rgba()]);
      await ipc.pin(rgbaToDto(rgba, size.width, size.height));
    } finally { await image.close(); }
  },

  /** 退出整个程序（app.exit），不是只关窗口 */
  quit: () => invoke<boolean>("cmd_quit"),

  /** 把一句话写到托盘气泡。空字符串恢复默认。 */
  trayNotice: (text: string) => invoke<boolean>("cmd_tray_notice", { text }),

  // ---------------- 设置 ----------------
  settingsGet: () => invoke<SettingsView>("cmd_settings_get"),

  /** 保存并立即应用快捷键。返回哪些成功、哪些被占用。 */
  settingsSaveHotkeys: (h: Hotkeys) =>
    invoke<{ saved: boolean; ok: string[]; failed: string[] }>(
      "cmd_settings_save_hotkeys",
      { args: h },
    ),

  settingsSetAutostart: (enabled: boolean) =>
    invoke<{ enabled: boolean }>("cmd_settings_set_autostart", { args: { enabled } }),

  settingsOnboarding: (done: boolean) =>
    invoke<boolean>("cmd_settings_onboarding", { args: { done } }),

  settingsSetSaveDir: (dir: string | null) =>
    invoke<SettingsView>("cmd_settings_set_save_dir", { args: { dir } }),

  settingsPickSaveDir: () =>
    invoke<SettingsView | null>("cmd_settings_pick_save_dir"),

  settingsOpenSaveDir: () =>
    invoke<boolean>("cmd_settings_open_save_dir"),
};

/** RGB 裸字节 base64 → dataURL（canvas 可画） */
export function rgbToDataUrl(d: ImageDto): string {
  const bin = atob(d.rgb_base64);
  const bytes = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
  const c = document.createElement("canvas");
  c.width = d.w; c.height = d.h;
  const g = c.getContext("2d")!;
  const id = g.createImageData(d.w, d.h);
  for (let i = 0; i < d.w * d.h; i++) {
    id.data[i * 4] = bytes[i * 3];
    id.data[i * 4 + 1] = bytes[i * 3 + 1];
    id.data[i * 4 + 2] = bytes[i * 3 + 2];
    id.data[i * 4 + 3] = 255;
  }
  g.putImageData(id, 0, 0);
  return c.toDataURL("image/png");
}

/** canvas → ImageDto（给输出/贴图命令） */
export function canvasToDto(cv: HTMLCanvasElement): ImageDto {
  const g = cv.getContext("2d")!;
  const id = g.getImageData(0, 0, cv.width, cv.height);
  return rgbaToDto(id.data, cv.width, cv.height);
}

export function rgbaToDto(rgba: Uint8Array | Uint8ClampedArray, w: number, h: number): ImageDto {
  const rgb = new Uint8Array(w * h * 3);
  for (let i = 0; i < w * h; i++) {
    rgb[i * 3] = rgba[i * 4];
    rgb[i * 3 + 1] = rgba[i * 4 + 1];
    rgb[i * 3 + 2] = rgba[i * 4 + 2];
  }
  let bin = "";
  const CH = 0x8000;
  for (let i = 0; i < rgb.length; i += CH) {
    bin += String.fromCharCode(...rgb.subarray(i, i + CH));
  }
  return { w, h, rgb_base64: btoa(bin) };
}

/** Decode once straight into ImageData; scrolling images never roundtrip through PNG. */
export function rgbToCanvas(d: ImageDto): HTMLCanvasElement {
  const bin = atob(d.rgb_base64);
  if (d.w < 1 || d.h < 1 || bin.length !== d.w * d.h * 3) throw new Error("图像尺寸与像素数据不匹配");
  const cv = document.createElement("canvas"); cv.width = d.w; cv.height = d.h;
  const ctx = cv.getContext("2d")!; const pixels = ctx.createImageData(d.w, d.h);
  for (let i = 0, j = 0; i < bin.length; i += 3, j += 4) {
    pixels.data[j] = bin.charCodeAt(i); pixels.data[j + 1] = bin.charCodeAt(i + 1);
    pixels.data[j + 2] = bin.charCodeAt(i + 2); pixels.data[j + 3] = 255;
  }
  ctx.putImageData(pixels, 0, 0); return cv;
}
