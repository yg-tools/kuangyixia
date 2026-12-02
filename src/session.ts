/** 同一时刻只有当前用户操作可以发布结果。取消/重选使旧异步任务失效。 */
export class CaptureSession {
  private current = Date.now();
  get id(): number { return this.current; }
  next(): number { return ++this.current; }
  isCurrent(id: number): boolean { return id === this.current; }
}

/** 一次截图独占一个 Blob URL；转设置、取消和重选统一释放。 */
export class FrozenPreview {
  id: number | undefined;
  url = "";

  start(id?: number) {
    this.clear();
    this.id = id;
  }

  adopt(id: number, url: string): boolean {
    if (this.id !== id) { URL.revokeObjectURL(url); return false; }
    if (this.url && this.url !== url) URL.revokeObjectURL(this.url);
    this.url = url;
    return true;
  }

  clear() {
    if (this.url) URL.revokeObjectURL(this.url);
    this.url = "";
    this.id = undefined;
  }
}

/** listen() 异步返回注销函数；StrictMode 清理可能先于注册完成。 */
export function listenerScope() {
  let disposed = false;
  const cleanup: Array<() => void> = [];
  return {
    get active() { return !disposed; },
    async add(pending: Promise<() => void>) {
      const unlisten = await pending;
      if (disposed) unlisten(); else cleanup.push(unlisten);
    },
    dispose() {
      disposed = true;
      for (const unlisten of cleanup.splice(0)) unlisten();
    },
  };
}
