import assert from 'node:assert/strict';
import { after, describe, it } from 'node:test';
import { openTextFrameSession } from './text-frame-harness.mjs';

describe('UI3 text frame clipping, dynamic sizing, and bounds detection', { timeout: 120_000 }, async () => {
  const session = await openTextFrameSession();

  it('T2: fixed boxes strictly clip overflowing text and all effects across monochrome, bicolor, and full_color (canvas + export + rotated + inline edit)', async () => {
    const result = await session.page.evaluate(async () => {
      const H = globalThis.__UI3_TEXT__;
      const countOutsideBox = (canvas, docCanvas, dpi, box, rotationDeg = 0, padPx = 2) => {
        const ctx = canvas.getContext('2d', { willReadFrequently: true });
        const d = ctx.getImageData(0, 0, canvas.width, canvas.height).data;
        const scale = dpi / 25.4;
        const offsetX = Math.max(0, (canvas.width - docCanvas.width_mm * scale) / 2);
        const offsetY = Math.max(0, (canvas.height - docCanvas.height_mm * scale) / 2);
        const cx = offsetX + (box.x_mm + box.width_mm / 2) * scale;
        const cy = offsetY + (box.y_mm + box.height_mm / 2) * scale;
        const halfW = (box.width_mm * scale) / 2 + padPx;
        const halfH = (box.height_mm * scale) / 2 + padPx;
        const rad = (-rotationDeg * Math.PI) / 180;
        const cos = Math.cos(rad);
        const sin = Math.sin(rad);
        let outside = 0;
        let inside = 0;
        for (let y = 0; y < canvas.height; y++) {
          for (let x = 0; x < canvas.width; x++) {
            const i = (y * canvas.width + x) * 4;
            const isInk = d[i + 3] > 20 && (d[i] < 245 || d[i + 1] < 245 || d[i + 2] < 245);
            if (!isInk) continue;
            const dx = x + 0.5 - cx;
            const dy = y + 0.5 - cy;
            const lx = dx * cos - dy * sin;
            const ly = dx * sin + dy * cos;
            if (Math.abs(lx) > halfW || Math.abs(ly) > halfH) {
              outside += 1;
            } else {
              inside += 1;
            }
          }
        }
        return { inside, outside };
      };

      const scenarios = [
        // 1. Monochrome strict export (draft: false) with clipped box smaller than text
        {
          name: 'mono-clip-strict',
          colorMode: 'monochrome',
          draft: false,
          obj: {
            x_mm: 10,
            y_mm: 6,
            width_mm: 12,
            height_mm: 6,
            font_size_mm: 6,
            text_box_mode: 'clip',
            fix_frame_size: true,
            content: '这是一段非常长的需要严格裁切的测试文字',
          },
        },
        // 2. Bicolor export with clipped box + color outline
        {
          name: 'bicolor-clip-outline',
          colorMode: 'bicolor_black_red',
          draft: false,
          obj: {
            x_mm: 10,
            y_mm: 6,
            width_mm: 12,
            height_mm: 7,
            font_size_mm: 6,
            text_box_mode: 'clip',
            fix_frame_size: true,
            color: '#D62828',
            color_deco: {
              style: 'outline',
              stroke_color: '#000000',
              stroke_width_mm: 0.8,
              shadow_color: '#000000',
              shadow_opacity: 0.5,
              shadow_blur_mm: 0,
              shadow_offset_x_mm: 0,
              shadow_offset_y_mm: 0,
            },
            content: '超长双色描边文字测试',
          },
        },
        // 3. Full-color fixed_frame with shadow + outline deco (must NOT bleed outside box!)
        {
          name: 'fullcolor-fixed-frame-deco-bleed',
          colorMode: 'full_color',
          draft: false,
          obj: {
            x_mm: 15,
            y_mm: 7,
            width_mm: 16,
            height_mm: 7,
            font_size_mm: 6,
            text_box_mode: 'fixed_frame',
            fix_frame_size: true,
            color: '#1D4ED8',
            color_deco: {
              style: 'shadow_outline',
              stroke_color: '#DC2626',
              stroke_width_mm: 1.5,
              shadow_color: '#000000',
              shadow_opacity: 0.8,
              shadow_blur_mm: 1.5,
              shadow_offset_x_mm: 2.0,
              shadow_offset_y_mm: 2.0,
            },
            content: '描边阴影测试',
          },
        },
        // 4. Monochrome effects: surround + shadow + invert + solid bg
        {
          name: 'mono-effects-invert',
          colorMode: 'monochrome',
          draft: false,
          obj: {
            x_mm: 12,
            y_mm: 6,
            width_mm: 14,
            height_mm: 7,
            font_size_mm: 6,
            text_box_mode: 'clip',
            fix_frame_size: true,
            mono_effect: 'surround',
            mono_shadow: true,
            mono_shadow_x_mm: 1.5,
            mono_shadow_y_mm: 1.5,
            outline_width_mm: 0.8,
            invert_text: true,
            background_fill: 'solid',
            content: '反白双廓阴影超长文字',
          },
        },
        // 5. Arc text on default free_size mode must clip to its box
        {
          name: 'fullcolor-arc-clip',
          colorMode: 'full_color',
          draft: false,
          obj: {
            x_mm: 15,
            y_mm: 6,
            width_mm: 14,
            height_mm: 8,
            font_size_mm: 4,
            text_path: 'arc',
            arc_radius_mm: 18,
            arc_degrees: 120,
            text_box_mode: 'free_size',
            fix_frame_size: false,
            content: 'ARC TEXT CLIP',
          },
        },
        // 6. Vertical text clipped strictly
        {
          name: 'mono-vertical-clip',
          colorMode: 'monochrome',
          draft: false,
          obj: {
            x_mm: 15,
            y_mm: 5,
            width_mm: 7,
            height_mm: 10,
            font_size_mm: 5,
            vertical: true,
            text_box_mode: 'clip',
            fix_frame_size: true,
            content: '竖排超长裁切文字',
          },
        },
        // 7. Rotated fixed box clips strictly to rotated rectangle
        {
          name: 'fullcolor-rotated-clip',
          colorMode: 'full_color',
          draft: false,
          obj: {
            x_mm: 20,
            y_mm: 8,
            width_mm: 14,
            height_mm: 6,
            rotation_deg: 30,
            font_size_mm: 5,
            text_box_mode: 'clip',
            fix_frame_size: true,
            content: '旋转固定框严格裁切测试文字',
          },
        },
      ];

      const reports = [];
      for (const sc of scenarios) {
        const dpi = 300;
        const doc = H.createDefaultUnifiedDocument({
          colorMode: sc.colorMode,
          widthMm: 60,
          heightMm: 24,
          dpi,
        });
        const store = H.createUnifiedEditorStore(doc);
        const created = store.getState().createAndAddObject('text', sc.obj);
        const obj = created.value;
        try {
          const exported = await H.exportUnifiedPage(
            store.getState().document,
            {
              colorMode: sc.colorMode,
              dpi,
              draft: sc.draft,
              previewMode: 'exact',
            },
            { assets: H.EMPTY_ASSET_REGISTRY },
          );
          const counts = countOutsideBox(
            exported.canvas,
            store.getState().document.canvas,
            dpi,
            obj,
            obj.rotation_deg || 0,
            2,
          );
          reports.push({
            name: sc.name,
            error: null,
            inside: counts.inside,
            outside: counts.outside,
            warnings: exported.warnings,
          });
        } catch (err) {
          reports.push({ name: sc.name, error: String(err?.message || err), inside: 0, outside: -1 });
        }
      }

      // 8. Inline edit on clipped box temporarily expands textarea and restores clipping on exit
      const docEdit = H.createDefaultUnifiedDocument({ colorMode: 'monochrome', widthMm: 60, heightMm: 20, dpi: 360 });
      const editStore = H.createUnifiedEditorStore(docEdit);
      const editRes = editStore.getState().createAndAddObject('text', {
        x_mm: 5,
        y_mm: 5,
        width_mm: 10,
        height_mm: 6,
        font_size_mm: 5,
        text_box_mode: 'clip',
        fix_frame_size: true,
        content: '这是一段很长的被裁切的固定框文字内容',
      });
      const editId = editRes.value.id;
      editStore.getState().selectObject(editId);
      const cache = new H.ImageCache();

      function EditApp() {
        const [state, setState] = H.React.useState(() => editStore.getState());
        H.React.useEffect(() => editStore.subscribe(setState), []);
        return H.React.createElement(H.UnifiedStageCanvas, {
          document: state.document,
          selectedIds: state.selectedIds,
          width: 900,
          height: 300,
          viewport: { zoom: 2, panX: 40, panY: 40 },
          autoFitOnMount: false,
          showRulers: false,
          assets: H.EMPTY_ASSET_REGISTRY,
          imageCache: cache,
          onCommitInlineText: (target, nextText) => {
            if (target.kind === 'text') {
              editStore.getState().updateObject(target.objectId, { content: nextText });
            }
          },
          renderObjectNode: (props) =>
            H.React.createElement(H.UnifiedObjectNode, {
              object: props.object,
              colorMode: state.document.color_mode,
              pxPerMm: props.pxPerMm,
              interactive: props.interactive,
              groups: state.document.groups,
              assets: H.EMPTY_ASSET_REGISTRY,
              imageCache: cache,
              dpi: state.document.canvas.dpi,
              dataContext: { row: {}, sequence: state.document.sequence, index: 0 },
              onSelect: props.onSelect,
              onDragStart: props.onDragStart,
              onDragMove: props.onDragMove,
              onDragEnd: props.onDragEnd,
              onDoubleClick: props.onDoubleClick,
              registerNodeRef: props.registerNodeRef,
            }),
        });
      }

      const rootEl = document.getElementById('root');
      rootEl.innerHTML = '';
      const root = H.createRoot(rootEl);
      root.render(H.React.createElement(EditApp));
      await new Promise((r) => setTimeout(r, 150));

      // Trigger F2 inline edit
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'F2', bubbles: true }));
      await new Promise((r) => setTimeout(r, 100));
      const textarea = document.querySelector('[data-testid="unified-inline-text-editor"]');
      const expandedWidthPx = textarea ? textarea.getBoundingClientRect().width : 0;
      const boxWidthPx = 10 * 4 * 2; // 10mm * 4 pxPerMm * zoom 2 = 80px
      if (textarea) {
        textarea.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
      }
      await new Promise((r) => setTimeout(r, 100));
      const textareaAfterClose = document.querySelector('[data-testid="unified-inline-text-editor"]');
      const stage = globalThis.Konva?.stages?.[0];
      const layer = stage.findOne('.unified-content-layer') || stage.getLayers()[1];
      const stageCanvas = layer.getCanvas()._canvas;
      const stageCtx = stageCanvas.getContext('2d', { willReadFrequently: true });
      const sd = stageCtx.getImageData(0, 0, stageCanvas.width, stageCanvas.height).data;
      const dpr = stageCanvas.width / 900;
      // Box right edge in canvas pixels: panX(40) + (x(5)+w(10))*4*zoom(2) = 40 + 120 = 160 CSS px
      const maxAllowedCanvasX = Math.ceil((40 + (5 + 10) * 4 * 2 + 2) * dpr);
      let canvasOverflowPx = 0;
      for (let y = 0; y < stageCanvas.height; y++) {
        for (let x = maxAllowedCanvasX; x < stageCanvas.width; x++) {
          const i = (y * stageCanvas.width + x) * 4;
          if (sd[i + 3] > 20 && sd[i] < 180) canvasOverflowPx += 1;
        }
      }
      root.unmount();

      return {
        reports,
        inlineEdit: {
          opened: Boolean(textarea),
          expandedWidthPx,
          boxWidthPx,
          closed: !textareaAfterClose,
          canvasOverflowPx,
        },
      };
    });

    for (const r of result.reports) {
      assert.equal(r.error, null, `T2 scenario ${r.name} threw: ${r.error}`);
      assert.ok(r.inside > 0, `T2 scenario ${r.name} drew no pixels inside box`);
      assert.equal(
        r.outside,
        0,
        `T2 scenario ${r.name} leaked ${r.outside} pixels outside fixed box`,
      );
    }
    assert.equal(result.inlineEdit.opened, true, 'F2 inline editor did not open');
    assert.ok(
      result.inlineEdit.expandedWidthPx > result.inlineEdit.boxWidthPx + 40,
      `inline editor did not expand to show full content: expanded=${result.inlineEdit.expandedWidthPx}px box=${result.inlineEdit.boxWidthPx}px`,
    );
    assert.equal(result.inlineEdit.closed, true, 'Escape did not close inline editor');
    assert.equal(
      result.inlineEdit.canvasOverflowPx,
      0,
      `canvas leaked ${result.inlineEdit.canvasOverflowPx}px outside fixed box after closing inline edit`,
    );
  });

  it('T3: auto-sized text & datetime measure active merged record and expand per-record in batch export across all 3 color modes', async () => {
    const res = await session.page.evaluate(async () => {
      const H = globalThis.__UI3_TEXT__;
      const measureInkSpanX = (canvas) => {
        const ctx = canvas.getContext('2d', { willReadFrequently: true });
        const d = ctx.getImageData(0, 0, canvas.width, canvas.height).data;
        let minX = canvas.width;
        let maxX = -1;
        for (let y = 0; y < canvas.height; y++) {
          for (let x = 0; x < canvas.width; x++) {
            const i = (y * canvas.width + x) * 4;
            if (d[i + 3] > 20 && (d[i] < 220 || d[i + 1] < 220 || d[i + 2] < 220)) {
              if (x < minX) minX = x;
              if (x > maxX) maxX = x;
            }
          }
        }
        return maxX >= minX ? maxX - minX + 1 : 0;
      };

      const decodePngToCanvas = (b64) =>
        new Promise((resolve, reject) => {
          const img = new Image();
          img.onload = () => {
            const c = document.createElement('canvas');
            c.width = img.width;
            c.height = img.height;
            c.getContext('2d').drawImage(img, 0, 0);
            resolve(c);
          };
          img.onerror = reject;
          img.src = `data:image/png;base64,${b64}`;
        });

      const modes = ['monochrome', 'bicolor_black_red', 'full_color'];
      const modeReports = [];
      for (const colorMode of modes) {
        const doc = H.createDefaultUnifiedDocument({
          colorMode,
          widthMm: 90,
          heightMm: 20,
          dpi: 300,
        });
        doc.canvas.length_mode = 'fixed';
        doc.canvas.bleed_mm = 0;
        const store = H.createUnifiedEditorStore(doc);
        // Set active record 0 to short value "1"
        store.getState().setTextMeasureContext?.({
          row: { code: '1' },
          sequence: store.getState().document.sequence,
          index: 0,
        });
        const tAuto = store.getState().createAndAddObject('text', {
          x_mm: 3,
          y_mm: 3,
          font_size_mm: 4.5,
          content: '型号:{{code}}',
        });
        const dtAuto = store.getState().createAndAddObject('datetime', {
          x_mm: 3,
          y_mm: 11,
          font_size_mm: 3.5,
          dt_format: 'YYYY-MM-DD',
          dt_update_mode: 'manual',
          dt_fixed_value: '2026-01-01T00:00:00',
          dt_half_width: false,
        });
        // Effective display box for active record 0 ("1") reflects merged "型号:1",
        // while stored design box stays record-independent (R3c Should-Fix #1).
        const effShortLayout = H.resolveEffectiveDocumentLayout(store.getState().document, {
          row: { code: '1' },
          sequence: store.getState().document.sequence,
          index: 0,
        });
        const shortBoxWidthMm = effShortLayout.objectsById.get(tAuto.value.id).effectiveObject.width_mm;

        // Verify creating the same field on a long active record yields identical stored design params
        const docLongCtx = H.createDefaultUnifiedDocument({
          colorMode,
          widthMm: 90,
          heightMm: 20,
          dpi: 300,
        });
        docLongCtx.canvas.length_mode = 'fixed';
        docLongCtx.canvas.bleed_mm = 0;
        const storeLongCtx = H.createUnifiedEditorStore(docLongCtx);
        storeLongCtx.getState().setTextMeasureContext?.({
          row: { code: 'ABCDEFGH-12345678' },
          sequence: storeLongCtx.getState().document.sequence,
          index: 1,
        });
        const tAutoOnLong = storeLongCtx.getState().createAndAddObject('text', {
          x_mm: 3,
          y_mm: 3,
          font_size_mm: 4.5,
          content: '型号:{{code}}',
        });
        const designIndependent =
          tAuto.value.font_size_mm === tAutoOnLong.value.font_size_mm &&
          tAuto.value.x_mm === tAutoOnLong.value.x_mm &&
          tAuto.value.y_mm === tAutoOnLong.value.y_mm &&
          tAuto.value.width_mm === tAutoOnLong.value.width_mm;

        // Export 2 records: row 0 ("1") and row 1 ("ABCDEFGH-12345678")
        const dataView = {
          allRows: [{ code: '1' }, { code: 'ABCDEFGH-12345678' }],
          visibleRows: [
            { sourceIndex: 0, row: { code: '1' }, copies: 1 },
            { sourceIndex: 1, row: { code: 'ABCDEFGH-12345678' }, copies: 1 },
          ],
          visibleIndices: [0, 1],
          selectedIndices: [],
          totalRows: 2,
          visibleCount: 2,
          selectedCount: 0,
        };
        const batch = await H.exportUnifiedPages(
          store.getState().document,
          { dataView, now: new Date('2026-01-01T00:00:00') },
          {
            dpiOverride: 300,
            includeBleed: false,
            rasterizeMonochrome: false,
            draft: false,
          },
          { assets: H.EMPTY_ASSET_REGISTRY },
        );
        const c0 = await decodePngToCanvas(batch.pages[0].pngBase64);
        const c1 = await decodePngToCanvas(batch.pages[1].pngBase64);
        const span0 = measureInkSpanX(c0);
        const span1 = measureInkSpanX(c1);
        const shortBoxPx = shortBoxWidthMm * (300 / 25.4);
        modeReports.push({
          colorMode,
          shortBoxWidthMm,
          shortBoxPx,
          span0,
          span1,
          dtWidthMm: dtAuto.value.width_mm,
          designIndependent,
        });
      }
      return { modeReports };
    });

    for (const r of res.modeReports) {
      assert.ok(
        r.designIndependent,
        `${r.colorMode}: creating field on short vs long record mutated stored design`,
      );
      assert.ok(
        r.shortBoxWidthMm < 22,
        `${r.colorMode}: effective auto text measured literal placeholder instead of merged "型号:1": width=${r.shortBoxWidthMm}mm`,
      );
      assert.ok(
        r.span1 > r.shortBoxPx + 150,
        `${r.colorMode}: record 2 was clipped by record 1's short box! span1=${r.span1}px shortBoxPx=${r.shortBoxPx.toFixed(1)}px`,
      );
    }
  });

  it('T4: screenshot 2 scenario reports 0 issues, fixed-box truncation reports text_truncated consistently across status bar and all 3 export modes', async () => {
    const res = await session.page.evaluate(async () => {
      const H = globalThis.__UI3_TEXT__;
      // 1. Exact screenshot 2 setup: 12mm tape (44.87 x 10.58mm, 360 DPI, 1mm margins), fitted text + {{列1}} with 列1="1"
      const doc = H.createDefaultUnifiedDocument({
        colorMode: 'monochrome',
        widthMm: 44.87,
        heightMm: 10.58,
        dpi: 360,
        marginPreset: 'custom',
      });
      doc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };
      doc.canvas.length_mode = 'fixed';
      const store = H.createUnifiedEditorStore(doc);
      const dataContext = { row: { 列1: '1' }, sequence: store.getState().document.sequence, index: 0 };
      store.getState().setTextMeasureContext(dataContext);

      const created = store.getState().createAndAddObject('text', {
        content: '标签文字',
        align: 'center',
        valign: 'middle',
      });
      const id = created.value.id;
      store.getState().selectObject(id);
      H.fitObjectToPrintAreaInStore(store, id, { previewRow: dataContext.row });
      H.insertFieldPlaceholderInStore(store, '列1');

      const docAfter = store.getState().document;
      const objAfter = docAfter.objects.find((o) => o.id === id);
      const shot2Issues = H.collectDocumentIssues(docAfter, { dataContext });
      const shot2Batch = await H.exportUnifiedPages(
        docAfter,
        { currentRow: dataContext.row, currentIndex: 0 },
        { rasterizeMonochrome: false, draft: false },
        { assets: H.EMPTY_ASSET_REGISTRY },
      );

      // 2. Fixed-box truncated text inside safe area across all 3 color modes
      const truncReports = [];
      for (const colorMode of ['monochrome', 'bicolor_black_red', 'full_color']) {
        const d2 = H.createDefaultUnifiedDocument({
          colorMode,
          widthMm: 50,
          heightMm: 18,
          dpi: 300,
          marginPreset: 'small',
        });
        d2.canvas.bleed_mm = 0;
        const s2 = H.createUnifiedEditorStore(d2);
        s2.getState().createAndAddObject('text', {
          x_mm: 5,
          y_mm: 4,
          width_mm: 10,
          height_mm: 6,
          font_size_mm: 5,
          text_box_mode: 'clip',
          fix_frame_size: true,
          content: '超出固定文本框的长文字测试内容',
        });
        const issues = H.collectDocumentIssues(s2.getState().document);
        const exp = await H.exportUnifiedPages(
          s2.getState().document,
          {},
          { dpiOverride: 300, includeBleed: false, rasterizeMonochrome: false, draft: false },
          { assets: H.EMPTY_ASSET_REGISTRY },
        );
        truncReports.push({
          colorMode,
          issueCodes: issues.map((i) => i.code),
          issueMessages: issues.map((i) => i.message),
          exportWarnings: exp.warnings,
        });
      }

      return {
        shot2Box: {
          x: objAfter.x_mm,
          y: objAfter.y_mm,
          w: objAfter.width_mm,
          h: objAfter.height_mm,
          fontSize: objAfter.font_size_mm,
        },
        shot2Issues: shot2Issues.map((i) => ({ code: i.code, message: i.message })),
        shot2ExportWarnings: shot2Batch.warnings,
        truncReports,
      };
    });

    assert.deepEqual(
      res.shot2Issues,
      [],
      `screenshot 2 scenario must report 0 issues, got: ${JSON.stringify(res.shot2Issues)} box=${JSON.stringify(res.shot2Box)}`,
    );
    assert.deepEqual(
      res.shot2ExportWarnings,
      [],
      `screenshot 2 export must report 0 warnings, got: ${JSON.stringify(res.shot2ExportWarnings)}`,
    );
    for (const r of res.truncReports) {
      assert.deepEqual(r.issueCodes, ['text_truncated'], `${r.colorMode} status issues mismatch`);
      assert.deepEqual(r.issueMessages, ['文字超出文本框'], `${r.colorMode} status message mismatch`);
      assert.ok(
        r.exportWarnings.includes('文字超出文本框'),
        `${r.colorMode} export warnings missing text_truncated: ${JSON.stringify(r.exportWarnings)}`,
      );
      assert.ok(
        !r.exportWarnings.some((w) => w.includes('标签范围') || w.includes('可打印范围') || w.includes('纸面') || w.includes('边距')),
        `${r.colorMode} export reported false overflow for clipped box inside margins: ${JSON.stringify(r.exportWarnings)}`,
      );
    }
  });

  after(async () => {
    await session.close();
  });
});
