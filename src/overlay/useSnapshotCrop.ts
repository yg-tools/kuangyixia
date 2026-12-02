import { useEffect, useRef } from "react";
import { ipc } from "../ipc";
import type { SelectionRect } from "./layout";

/** One ROI revision owns the response. Decoded images do not keep Blob URLs alive. */
export function useSnapshotCrop(id: number | undefined, region: SelectionRect, moving: boolean, current: () => boolean) {
  const latest = useRef<{ key: string; promise: Promise<HTMLImageElement> }>();
  const key = `${id}:${region.x},${region.y},${region.w},${region.h}`;
  const liveKey = useRef(key); liveKey.current = key;
  const read = async (): Promise<HTMLImageElement | undefined> => {
    if (id === undefined || !ipc.isTauri()) return;
    if (latest.current?.key !== key) {
      const promise = (async () => {
        const url = await ipc.snapshotCrop(id, region);
        try {
          const image = new Image(); image.src = url; await image.decode();
          if (!current() || liveKey.current !== key) throw new Error("选区已更新，请重试");
          return image;
        } finally { URL.revokeObjectURL(url); }
      })();
      latest.current = { key, promise };
    }
    try { return await latest.current.promise; }
    catch (e) { if (latest.current?.key === key) latest.current = undefined; throw e; }
  };
  useEffect(() => { if (!moving && region.w > 0 && region.h > 0) void read().catch(() => {}); }, [key, moving]);
  return read;
}
