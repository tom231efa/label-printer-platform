import assert from 'node:assert/strict';
import fs from 'node:fs';
import test from 'node:test';

const cssUrl = new URL('../frontend/color-editor/dist/entry.css', import.meta.url);

test('构建产物的样式表包含设计变量、按钮重置规则与裁剪组件样式', { skip: !fs.existsSync(cssUrl) && '未构建前端' }, () => {
  const css = fs.readFileSync(cssUrl, 'utf8');
  assert.match(css, /--ce-brand:/, 'design tokens are missing from the built style sheet');
  assert.match(css, /:where\(\.ce-root\) button\{[^}]*min-height:0/, 'the base button reset is missing from the built style sheet');
  // The platform style sheet no longer styles buttons inside the editor root: the baseline must be complete here.
  const baseRule = css.match(/:where\(\.ce-root\) button\{([^}]*)\}/)?.[1] ?? '';
  assert.match(baseRule, /display:inline-flex/, 'the editor button baseline is incomplete');
  assert.match(baseRule, /border:1px solid/, 'the editor button baseline is incomplete');
  assert.match(css, /:where\(\.ce-root\) button:disabled\{[^}]*color:var\(--ce-disabled\)/, 'disabled buttons in the editor keep their enabled text colour');
  assert.match(css, /reactEasyCrop_Container/, 'the crop component style sheet is missing from the built style sheet');
});
