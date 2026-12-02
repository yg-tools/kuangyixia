import { drawShape, type Shape } from "./tools";
import type { SelectionRect } from "./layout";

/** Cache the source + committed marks. Mosaic runs in source coordinates, before cropping. */
export class AnnotationRenderer {
  private committed = document.createElement("canvas");
  private preview = document.createElement("canvas");
  rebuild(source: CanvasImageSource, w: number, h: number, shapes: Shape[]) {
    this.committed.width = w; this.committed.height = h;
    const ctx = this.committed.getContext("2d")!;
    ctx.drawImage(source, 0, 0);
    for (const shape of shapes) drawShape(ctx, shape);
  }
  paint(target: HTMLCanvasElement, region: SelectionRect, draft: Shape | null) {
    let source = this.committed;
    if (draft) {
      if (this.preview.width !== source.width || this.preview.height !== source.height) {
        this.preview.width = source.width; this.preview.height = source.height;
      }
      const ctx = this.preview.getContext("2d")!;
      ctx.clearRect(0, 0, source.width, source.height); ctx.drawImage(source, 0, 0);
      drawShape(ctx, draft); source = this.preview;
    }
    if (target.width !== region.w) target.width = region.w;
    if (target.height !== region.h) target.height = region.h;
    const ctx = target.getContext("2d")!;
    ctx.clearRect(0, 0, region.w, region.h);
    ctx.drawImage(source, region.x, region.y, region.w, region.h, 0, 0, region.w, region.h);
  }
}
