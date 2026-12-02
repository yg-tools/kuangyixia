// Run with scripts/run-raster-tests.mjs. Skia tests exercise production canvas
// composition; they do not verify WebView events, IME, native windows or flicker.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createCanvas } from '@napi-rs/canvas';
import { AnnotationRenderer } from '../src/overlay/render.ts';
import { rgbToCanvas, canvasToDto } from '../src/ipc.ts';

globalThis.document = { createElement: () => createCanvas(1, 1) };
function source(w, h) {
  const cv = createCanvas(w, h), ctx = cv.getContext('2d');
  const data = ctx.createImageData(w, h);
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    const i = (y * w + x) * 4;
    data.data.set([(x * 17) % 256, (y * 23) % 256, (x * y * 13) % 256, 255], i);
  }
  ctx.putImageData(data, 0, 0); return cv;
}
const pixels = cv => [...cv.getContext('2d').getImageData(0, 0, cv.width, cv.height).data];
test('arrow and mosaic stay at source pixels across shrink/expand and crop exports no outside pixels', () => {
  const bg = source(96, 64), renderer = new AnnotationRenderer();
  renderer.rebuild(bg, 96, 64, [
    { tool: 'arrow', x: 20, y: 20, x2: 45, y2: 35, width: 3, color: '#ff0000' },
    { tool: 'mosaic', x: 8, y: 14, x2: 68, y2: 52, width: 2, color: '#ff0000' },
  ]);
  const full = createCanvas(1, 1); renderer.paint(full, { x: 0, y: 0, w: 96, h: 64 }, null);
  const region = { x: 13, y: 17, w: 40, h: 30 }, crop = createCanvas(1, 1);
  renderer.paint(crop, region, null); const before = pixels(crop);
  assert.deepEqual(before, [...full.getContext('2d').getImageData(13, 17, 40, 30).data]);
  renderer.paint(crop, { x: 24, y: 28, w: 6, h: 7 }, null);
  renderer.paint(crop, region, null); assert.deepEqual(pixels(crop), before);
  const dto = canvasToDto(crop);
  assert.equal(dto.w, 40); assert.equal(dto.h, 30);
  assert.equal(Buffer.from(dto.rgb_base64, 'base64').length, 40 * 30 * 3);
});
test('draft preview leaves committed image intact and long image tail annotation remains in output', () => {
  const renderer = new AnnotationRenderer(), bg = source(40, 7000), out = createCanvas(1, 1);
  renderer.rebuild(bg, 40, 7000, []);
  const region = { x: 0, y: 0, w: 40, h: 7000 };
  renderer.paint(out, region, null); const before = pixels(out);
  const mark = { tool: 'rect', x: 5, y: 6900, x2: 30, y2: 6950, width: 2, color: '#ff0000' };
  renderer.paint(out, region, mark);
  assert.notDeepEqual(pixels(out), before);
  renderer.paint(out, region, null); assert.deepEqual(pixels(out), before);
  renderer.rebuild(bg, 40, 7000, [mark]); renderer.paint(out, region, null);
  const tail = out.getContext('2d').getImageData(5, 6920, 1, 1).data;
  assert.ok(tail[0] > 200 && tail[1] < 80 && tail[2] < 80);
});
test('RGB ImageData path roundtrips exact pixels and rejects malformed data', () => {
  const dto = { w: 2, h: 2, rgb_base64: Buffer.from([255,0,0, 0,255,0, 0,0,255, 12,34,56]).toString('base64') };
  assert.deepEqual(canvasToDto(rgbToCanvas(dto)), dto);
  assert.throws(() => rgbToCanvas({ ...dto, w: 3 }), /不匹配/);
});
