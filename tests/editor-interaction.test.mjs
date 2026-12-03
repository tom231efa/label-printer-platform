import test from 'node:test';
import assert from 'node:assert/strict';
import {
  addObject, createState, moveSelectionWithSnap, resizeSelectionFromCorner,
  selectionBounds, validateDocument,
} from '../web/editor-model.js';
import {
  hitGuide, hitRulerGuide, MAX_GUIDES, resolveGuideDrop,
  snapRectToGuides, snapResizeDeltaToGuides, validateDocumentGuides,
} from '../web/editor-canvas-guides.js';

const near = (actual, expected, tolerance = 1e-4) => {
  assert.ok(Math.abs(actual - expected) <= tolerance, `${actual} != ${expected}`);
};

test('标尺辅助线校验、拖入/移动/拖出删除，以及拖动与角点缩放吸附（含 Shift 等比与 Alt 关闭）', () => {
  // Validation: legacy docs valid, valid guides accepted, invalid rejected
  const state = createState();
  assert.doesNotThrow(() => validateDocument(state.document));
  state.document.guides = [{ id: 'g1', axis: 'x', pos_mm: 20 }, { id: 'g2', axis: 'y', pos_mm: 10 }];
  state.document.guides_locked = false;
  assert.doesNotThrow(() => validateDocument(state.document));

  assert.throws(() => validateDocumentGuides({ guides_locked: 'yes' }), /辅助线锁定/);
  assert.throws(() => validateDocumentGuides({ guides: [{ id: 'a', axis: 'z', pos_mm: 5 }] }), /方向/);
  assert.throws(() => validateDocumentGuides({ guides: [{ id: 'a', axis: 'x', pos_mm: -1 }] }), /0–1000/);
  assert.throws(() => validateDocumentGuides({ guides: [{ id: 'dup', axis: 'x', pos_mm: 5 }, { id: 'dup', axis: 'y', pos_mm: 5 }] }), /重复/);
  const tooMany = Array.from({ length: MAX_GUIDES + 1 }, (_, i) => ({ id: `g-${i}`, axis: 'x', pos_mm: i }));
  assert.throws(() => validateDocumentGuides({ guides: tooMany }), /100/);

  // Guide drop: add, move, delete outside paper
  const added = resolveGuideDrop([], { axis: 'x', posMm: 15.234, maxMm: 60, createId: () => 'gx-1' });
  assert.equal(added.action, 'add');
  assert.deepEqual(added.guides, [{ id: 'gx-1', axis: 'x', pos_mm: 15.23 }]);
  assert.equal(resolveGuideDrop([], { axis: 'x', posMm: -2, maxMm: 60 }).action, 'noop');
  const moved = resolveGuideDrop(added.guides, { id: 'gx-1', axis: 'x', posMm: 22.5, maxMm: 60 });
  assert.equal(moved.action, 'move');
  assert.equal(moved.guides[0].pos_mm, 22.5);
  const deleted = resolveGuideDrop(moved.guides, { id: 'gx-1', axis: 'x', posMm: -1, maxMm: 60 });
  assert.equal(deleted.action, 'delete');
  assert.equal(deleted.guides.length, 0);

  // Hit test on canvas and ruler
  const guides = [{ id: 'gx', axis: 'x', pos_mm: 20 }, { id: 'gy', axis: 'y', pos_mm: 10 }];
  assert.equal(hitGuide(guides, { x: 20.4, y: 3 }, 1)?.id, 'gx');
  assert.equal(hitGuide(guides, { x: 5, y: 10.3 }, 1)?.id, 'gy');
  assert.equal(hitGuide(guides, { x: 5, y: 3 }, 1), null);
  assert.equal(hitRulerGuide(guides, 'x', 19.6, 1)?.id, 'gx');
  assert.equal(hitRulerGuide(guides, 'y', 19.6, 1), null);

  // Move snapping: center/left/right & top/middle/bottom + Alt bypass
  const obj = addObject(state, 'rect', { x_mm: 5, y_mm: 4, width_mm: 10, height_mm: 6 });
  const snapCenter = snapRectToGuides({ x_mm: 15.3, y_mm: 6.7, width_mm: 10, height_mm: 6 }, guides, 1);
  assert.equal(snapCenter.snappedX, true);
  assert.equal(snapCenter.snappedY, true);
  near(snapCenter.x, 15); // center 15 + 5 = 20
  near(snapCenter.y, 7); // middle 7 + 3 = 10

  const orig = [structuredClone(obj)];
  const b = selectionBounds(orig);
  const mvSnap = moveSelectionWithSnap(state.document, orig, b, 14.6, 5.7, {
    guides, guideThresholdMm: 1,
  });
  near(obj.x_mm, 20); // left edge snapped to gx=20
  near(obj.y_mm, 10); // top edge snapped to gy=10
  assert.equal(mvSnap.snappedGuides.length, 2);

  // Passing empty guides (Alt held) disables snapping
  moveSelectionWithSnap(state.document, orig, b, 14.6, 5.7, { guides: [], guideThresholdMm: 1 });
  near(obj.x_mm, 19.6);
  near(obj.y_mm, 9.7);

  // Corner resize snapping: free resize snaps moving SE edges to both guides
  const rSnap = snapResizeDeltaToGuides({ x_mm: 5, y_mm: 4, width_mm: 10, height_mm: 6 }, 'se', 4.6, 0.3, guides, 1);
  near(rSnap.dx, 5); // 5 + 10 + 5 = 20
  near(rSnap.dy, 0); // 4 + 6 + 0 = 10
  assert.equal(rSnap.snappedGuides.length, 2);

  const rsRes = resizeSelectionFromCorner(state.document, orig, b, 'se', 4.6, 0.3, {
    proportional: false, guides, guideThresholdMm: 1,
  });
  near(obj.x_mm + obj.width_mm, 20);
  near(obj.y_mm + obj.height_mm, 10);
  assert.equal(rsRes.snappedGuides.length, 2);

  // Proportional Shift resize keeps exact aspect ratio (10:6) while snapping the closer edge
  resizeSelectionFromCorner(state.document, orig, b, 'se', 4.8, 3.0, {
    proportional: true, guides: [{ id: 'gx', axis: 'x', pos_mm: 20 }], guideThresholdMm: 1,
  });
  near(obj.x_mm + obj.width_mm, 20);
  near(obj.width_mm / obj.height_mm, 10 / 6);
});
