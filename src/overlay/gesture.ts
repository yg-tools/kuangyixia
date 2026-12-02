import type { Shape } from "./tools";

/** 指针事件可能先于 React 提交状态；轨迹必须同步保留，松开时补上最后坐标。 */
export class AnnotationGesture {
  shape: Shape | null = null;

  begin(shape: Shape): Shape {
    this.shape = shape;
    return shape;
  }

  move(x: number, y: number): Shape | null {
    if (!this.shape) return null;
    const shape = this.shape;
    this.shape = {
      ...shape, x2: x, y2: y,
      points: shape.tool === "pen" ? [...(shape.points ?? []), [x, y]] : shape.points,
    };
    return this.shape;
  }

  finish(x: number, y: number): Shape | null {
    const result = this.move(x, y);
    this.shape = null;
    return result;
  }

  /** 导出时把未松手的笔画收进 shapes，坐标用当前草稿的终点。 */
  commit(): Shape | null {
    if (!this.shape) return null;
    return this.finish(this.shape.x2, this.shape.y2);
  }

  cancel(): void { this.shape = null; }
}
