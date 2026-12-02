import { test } from 'node:test';
import assert from 'node:assert/strict';
import { CaptureSession, FrozenPreview, listenerScope } from '../src/session.ts';
import { pixelateRgba } from '../src/overlay/pixels.ts';
import { AnnotationGesture } from '../src/overlay/gesture.ts';
import { placeToolbar, selectionFromPoints, windowToSelection } from '../src/overlay/layout.ts';

test('leaving capture releases its Blob and snapshot id', async () => {
  const preview = new FrozenPreview();
  preview.start(1);
  const url = URL.createObjectURL(new Blob(['frozen frame']));
  assert.equal(preview.adopt(1, url), true);
  assert.equal(await (await fetch(url)).text(), 'frozen frame');
  preview.clear();
  assert.equal(preview.id, undefined);
  assert.equal(preview.url, '');
  await assert.rejects(fetch(url));
  preview.clear();
});

test('late decode cannot replace the new capture and its Blob is released', async () => {
  const preview = new FrozenPreview();
  preview.start(1);
  const old = URL.createObjectURL(new Blob(['old']));
  preview.start(2);
  const current = URL.createObjectURL(new Blob(['current']));
  preview.adopt(2, current);
  assert.equal(preview.adopt(1, old), false);
  await assert.rejects(fetch(old));
  assert.equal(await (await fetch(current)).text(), 'current');
  preview.clear();
  await assert.rejects(fetch(current));
});

test('cancel and restart discard delayed capture and scroll results', async () => {
  const session = new CaptureSession();
  const old = session.next();
  session.next(); // Esc
  assert.equal(session.isCurrent(old), false);
  const latest = session.next();
  const results = await Promise.all([Promise.resolve(old), Promise.resolve(latest)]);
  assert.deepEqual(results.filter(id => session.isCurrent(id)), [latest]);
});

test('StrictMode cleanup unregisters listeners that resolve after unmount', async () => {
  const scope = listenerScope();
  let resolve;
  let count = 0;
  const registration = scope.add(new Promise(r => { resolve = r; }));
  scope.dispose();
  resolve(() => count++);
  await registration;
  assert.equal(scope.active, false);
  assert.equal(count, 1);
  scope.dispose();
  assert.equal(count, 1);
});

test('mounted listeners clean up exactly once', async () => {
  const scope = listenerScope();
  let count = 0;
  await scope.add(Promise.resolve(() => count++));
  assert.equal(count, 0);
  scope.dispose();
  scope.dispose();
  assert.equal(count, 1);
});

test('mosaic replaces pixels with opaque block averages including partial edges', () => {
  const data = new Uint8ClampedArray([0,0,0,255, 200,100,50,255, 20,30,40,128]);
  pixelateRgba(data, 3, 1, 2);
  assert.deepEqual([...data], [100,50,25,255, 100,50,25,255, 20,30,40,255]);
});

test('quick drag commits the release position even without a rendered move event', () => {
  const gesture = new AnnotationGesture();
  gesture.begin({ tool: 'rect', x: 10, y: 6000, x2: 10, y2: 6000, width: 3, color: '#ff5a3c' });
  const result = gesture.finish(200, 6100);
  assert.deepEqual([result.x, result.y, result.x2, result.y2], [10, 6000, 200, 6100]);
  assert.equal(gesture.shape, null);
});

test('pen keeps successive events before rendering and cancellation cannot commit them', () => {
  const gesture = new AnnotationGesture();
  gesture.begin({ tool: 'pen', x: 1, y: 2, x2: 1, y2: 2, width: 3, color: '#ff5a3c', points: [[1, 2]] });
  gesture.move(3, 4);
  gesture.move(5, 6);
  assert.deepEqual(gesture.finish(7, 8).points, [[1, 2], [3, 4], [5, 6], [7, 8]]);
  gesture.cancel();
  assert.equal(gesture.finish(9, 10), null);
});

test('commit keeps an unreleased mosaic/pen draft for export', () => {
  const gesture = new AnnotationGesture();
  gesture.begin({ tool: 'mosaic', x: 4, y: 8, x2: 4, y2: 8, width: 4, color: '#000000' });
  gesture.move(40, 24);
  const kept = gesture.commit();
  assert.deepEqual([kept.x, kept.y, kept.x2, kept.y2], [4, 8, 40, 24]);
  assert.equal(gesture.shape, null);
  assert.equal(gesture.commit(), null);
});

test('toolbar stays immediately below selection without moving the captured region', () => {
  const rect = { x: 300, y: 200, w: 400, h: 250 };
  const before = { ...rect };
  const position = placeToolbar(rect, { w: 528, h: 96 }, { w: 1600, h: 900 });
  assert.equal(position.side, 'below');
  assert.equal(position.top, 458);
  assert.equal(position.left + 528, rect.x + rect.w);
  assert.deepEqual(rect, before);
});

test('toolbar flips above a selection near the screen bottom', () => {
  const rect = { x: 1100, y: 760, w: 300, h: 130 };
  const position = placeToolbar(rect, { w: 528, h: 96 }, { w: 1600, h: 900 });
  assert.equal(position.side, 'above');
  assert.equal(position.top + 96, rect.y - 8);
  assert.ok(position.left >= 8 && position.left + 528 <= 1592);
});

test('small selections still keep their larger toolbar on screen', () => {
  const position = placeToolbar({ x: 10, y: 100, w: 40, h: 30 }, { w: 528, h: 96 }, { w: 800, h: 600 });
  assert.equal(position.left, 8);
  assert.equal(position.top, 138);
  assert.equal(position.side, 'below');
});

test('constrained viewport fallback never places toolbar outside the viewport', () => {
  const position = placeToolbar({ x: 0, y: 0, w: 320, h: 180 }, { w: 528, h: 120 }, { w: 320, h: 180 });
  assert.equal(position.side, 'inside');
  assert.equal(position.left, 8);
  assert.equal(position.top, 52);
});

test('reverse drags retain the same top-left screenshot anchor', () => {
  assert.deepEqual(selectionFromPoints({ x: 700, y: 500 }, { x: 300, y: 200 }, { w: 1600, h: 900 }),
    { x: 300, y: 200, w: 400, h: 300 });
});

test('pointer release beyond the screen cannot create an off-screen capture', () => {
  assert.deepEqual(selectionFromPoints({ x: 100, y: 200 }, { x: -50, y: 1200 }, { w: 1600, h: 900 }),
    { x: 0, y: 200, w: 100, h: 700 });
});

test('window hover preview converts physical coordinates at high DPI without jumping', () => {
  assert.deepEqual(windowToSelection({ x: 350, y: 175, w: 700, h: 350 },
    { scale: 1.75, ox: 0, oy: 0 }, { w: 1600, h: 900 }),
    { x: 200, y: 100, w: 400, h: 200 });
});

test('hover window on a negative-origin monitor is clipped to that monitor', () => {
  assert.deepEqual(windowToSelection({ x: -2100, y: 100, w: 1000, h: 400 },
    { scale: 1, ox: -1920, oy: 0 }, { w: 1920, h: 1080 }),
    { x: 0, y: 100, w: 820, h: 400 });
});

// Physical-coordinate contracts: the same mark must survive every crop adjustment.
import { physicalRect, logicalRect, adjustSelection, canvasUnits, HANDLES } from '../src/overlay/selection.ts';
import { OutputGate } from '../src/overlay/output.ts';
for (const scale of [1, 1.25, 1.75]) {
  test(`selection moves exactly one physical pixel at scale ${scale}`, () => {
    const original = { x: 100, y: 80, w: 300, h: 200 };
    const next = adjustSelection(original, 'move', 1, 10, { w: 800, h: 600 });
    assert.deepEqual(physicalRect(logicalRect(next, scale), scale), { x: 101, y: 90, w: 300, h: 200 });
  });
}
test('all eight handles clamp to the frozen monitor and preserve a one-pixel minimum', () => {
  for (const h of HANDLES) for (const delta of [-10000, 10000]) {
    const r = adjustSelection({ x: 10, y: 20, w: 200, h: 100 }, h, delta, delta, { w: 800, h: 600 });
    assert.ok(r.x >= 0 && r.y >= 0 && r.w >= 1 && r.h >= 1);
    assert.ok(r.x + r.w <= 800 && r.y + r.h <= 600);
  }
  assert.deepEqual(adjustSelection({ x: 10, y: 20, w: 200, h: 100 }, 'move', -900, 900, { w: 800, h: 600 }),
    { x: 0, y: 500, w: 200, h: 100 });
});
test('output is single-flight across mounts and late completion cannot close a new capture', async () => {
  const gate = new OutputGate(); let resolve; let active = true; let closed = 0;
  const first = gate.run(() => new Promise(r => { resolve = r; }), () => active, () => closed++);
  assert.equal(await gate.run(async () => assert.fail('duplicate output'), () => true, () => closed++), false);
  active = false; resolve(); await first;
  assert.equal(closed, 0); assert.equal(gate.busy, false);
  await gate.run(async () => {}, () => true, () => closed++);
  assert.equal(closed, 1);
});
test('output errors release the lock and preserve the editor for retry', async () => {
  const gate = new OutputGate(); let closed = false;
  await assert.rejects(gate.run(async () => { throw new Error('clipboard unavailable'); }, () => true, () => { closed = true; }));
  assert.equal(closed, false); assert.equal(gate.busy, false);
  assert.equal(await gate.run(async () => {}, () => true, () => { closed = true; }), true);
  assert.equal(closed, true);
});

import { PreferenceStore } from '../src/overlay/preferences.ts';
import { finishText, textHit } from '../src/overlay/text.ts';
test('late settings cannot overwrite a user style and tools remember separate values', () => {
  const p = new PreferenceStore();
  p.set('pen', { color: '#123456', width: 7 });
  p.hydrate({ pen: { color: '#ffffff', width: 2 }, mosaic: { color: '#ff5a3c', width: 2 } });
  assert.deepEqual(p.get('pen'), { color: '#123456', width: 7 });
  assert.equal(p.get('mosaic').width, 2);
  assert.equal(p.get('arrow').width, 4);
});
test('preference saves are serialized and keep the latest change made during a write', async () => {
  const p = new PreferenceStore(); let release; const writes = [];
  p.set('pen', { width: 2 });
  const save = p.save(async values => { writes.push(values); if (writes.length === 1) await new Promise(r => { release = r; }); }, assert.fail);
  p.set('pen', { width: 7 });
  await p.save(async () => assert.fail('parallel config write'), assert.fail);
  release(); await save;
  assert.equal(writes.length, 2); assert.equal(writes[0].pen.width, 2); assert.equal(writes[1].pen.width, 7);
});
test('failed preference save leaves usable in-memory settings and can retry', async () => {
  const p = new PreferenceStore(); let error = false;
  p.set('rect', { width: 7 });
  await p.save(async () => { throw new Error('read only'); }, () => { error = true; });
  assert.equal(error, true); assert.equal(p.get('rect').width, 7);
  await p.save(async values => assert.equal(values.rect.width, 7), assert.fail);
});
test('multiline Chinese text can be edited without adding a second shape; blank input adds nothing', () => {
  const base = { tool: 'text', x: 100, y: 80, x2: 100, y2: 80, width: 4, color: '#123456' };
  const first = finishText([], null, base, '中文第一行\n第二行');
  assert.equal(first.length, 1); assert.equal(textHit(first[0], 102, 110), true);
  const next = finishText(first, 0, first[0], '修改文字');
  assert.equal(next.length, 1); assert.equal(next[0].text, '修改文字');
  assert.equal(finishText(next, null, base, '  \n ').length, 1);
  assert.equal(textHit(next[0], 99, 80), false);
});

import { SHARE_MAX_H, shouldOfferSplit, splitHeights } from '../src/overlay/share.ts';
test('split is offered only after the long-image share threshold', () => {
  assert.equal(SHARE_MAX_H, 2400);
  assert.equal(shouldOfferSplit(2400), false);
  assert.equal(shouldOfferSplit(2401), false);
  assert.equal(shouldOfferSplit(100), false);
  assert.equal(shouldOfferSplit(3000), true);
  assert.deepEqual(splitHeights(2401), [2401]);
  assert.deepEqual(splitHeights(3000), [2400, 600]);
  assert.deepEqual(splitHeights(5000), [2400, 2600]);
});

test('OutputGate release unblocks next session without allowing cancelled job to trigger done', async () => {
  const gate = new OutputGate();
  let finishSlow;
  let oldDone = 0;
  let newDone = 0;
  const slowJob = gate.run(() => new Promise(r => { finishSlow = r; }), () => true, () => oldDone++);
  assert.equal(gate.busy, true);
  gate.release();
  assert.equal(gate.busy, false);
  assert.equal(await gate.run(async () => {}, () => true, () => newDone++), true);
  assert.equal(newDone, 1);
  finishSlow();
  await slowJob;
  assert.equal(oldDone, 0);
  assert.equal(gate.busy, false);
});

test('canvasUnits accounts for stage vertical scrollbar width on tall stitched images', () => {
  // 175% DPI 下 300 CSS px 选框产生 525 物理像素宽长图，出现 17px 滚动条后画布客户宽为 283px
  const u = canvasUnits(false, 1.75, 525, 300, 283);
  assert.ok(Math.abs(u - 525 / 283) < 1e-9);
  const cssTop = 5000 / u;
  const expectedCanvasHeight = 283 * (5250 / 525);
  assert.ok(cssTop < expectedCanvasHeight, '底部文字坐标必须落在缩窄后的画布高度内');
  assert.equal(canvasUnits(true, 1.75, 3840, 300, 283), 1.75);
});

import { formatPixelColor, nextColorFormat, placeMagnifier, sampleImagePixelCoords } from '../src/overlay/magnifierMath.ts';
import { specMatchesKey } from '../src/overlay/hotkeys.ts';

test('magnifier pixel sampling clamps cleanly at 175% DPI and screen edges', () => {
  assert.deepEqual(sampleImagePixelCoords({ x: 0, y: 0 }, { w: 2194, h: 1234 }, { w: 3840, h: 2160 }), { px: 0, py: 0 });
  assert.deepEqual(sampleImagePixelCoords({ x: 2194, y: 1234 }, { w: 2194, h: 1234 }, { w: 3840, h: 2160 }), { px: 3839, py: 2159 });
  assert.deepEqual(sampleImagePixelCoords({ x: 1097, y: 617 }, { w: 2194, h: 1234 }, { w: 3840, h: 2160 }), { px: 1920, py: 1080 });
});

test('magnifier placement stays inside viewport near right and bottom edges', () => {
  const normal = placeMagnifier({ x: 200, y: 200 }, { w: 162, h: 196 }, { w: 1600, h: 900 });
  assert.deepEqual(normal, { left: 218, top: 218 });
  const corner = placeMagnifier({ x: 1580, y: 880 }, { w: 162, h: 196 }, { w: 1600, h: 900 });
  assert.ok(corner.left + 162 <= 1592 && corner.left < 1580);
  assert.ok(corner.top + 196 <= 892 && corner.top < 880);
});

test('color formatting toggles cleanly between uppercase HEX and RGB string', () => {
  assert.equal(formatPixelColor(36, 148, 255, 'hex'), '#2494FF');
  assert.equal(formatPixelColor(36, 148, 255, 'rgb'), 'rgb(36, 148, 255)');
  assert.equal(nextColorFormat('hex'), 'rgb');
  assert.equal(nextColorFormat('rgb'), 'hex');
});

test('hotkey matcher supports bare C and modifier chords consistently', () => {
  const mk = (key, opts = {}) => ({
    key, code: key.length === 1 ? `Key${key.toUpperCase()}` : key,
    ctrlKey: !!opts.ctrl, altKey: !!opts.alt, shiftKey: !!opts.shift, metaKey: !!opts.meta,
  });
  assert.equal(specMatchesKey(mk('c'), 'C'), true);
  assert.equal(specMatchesKey(mk('c', { ctrl: true }), 'C'), false);
  assert.equal(specMatchesKey(mk('x', { ctrl: true, shift: true }), 'Ctrl+Shift+X'), true);
});
