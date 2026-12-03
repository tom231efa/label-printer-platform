// Loopback TCP/UDP protocol simulators covering all native label printer families
// (Brother PT, QL bicolor/mono, QL2, TD/RJ, FBPL, VC-500W, and Epson LabelWorks).
import {
  startBrotherFbplSim,
  startBrotherQl2Sim,
  startBrotherTdrjSim,
  startEpsonLwSim,
  startTcpServer,
} from './mock-printers-extended.mjs';

const ESC_I_S = Buffer.from([0x1b, 0x69, 0x53]);

/** Builds a 32-byte Brother PT status frame matching PT-P950NW. */
export function buildPtStatusFrame({
  modelCode = 0x70,
  widthMm = 24,
  lengthMm = 0,
  mediaType = 1,
  tapeColor = 1,
  textColor = 8,
  error1 = 0x00,
  statusType = 0x00,
  phase = 0x00,
} = {}) {
  const frame = Buffer.alloc(32, 0);
  frame[0] = 0x80;
  frame[1] = 0x20;
  frame[2] = 0x42;
  frame[3] = 0x30; // PT series
  frame[4] = modelCode;
  frame[5] = 0x30;
  frame[6] = 0x30;
  frame[8] = error1;
  frame[10] = widthMm;
  frame[11] = mediaType;
  frame[17] = lengthMm;
  frame[18] = statusType;
  frame[19] = phase;
  frame[24] = tapeColor;
  frame[25] = textColor;
  return frame;
}

/**
 * Builds a 32-byte Brother QL status frame matching QL-820NWB with a 62 mm continuous roll.
 * Leaving `twoColorDetected=false` keeps `roll_media_confirmable=true` so tests can switch
 * between bicolor (`dk_2251_bicolor`) and monochrome (`dk_2205_mono`) via `/roll-kind`.
 */
export function buildQlStatusFrame({
  modelCode = 0x41,
  widthMm = 62,
  lengthMm = 0,
  mediaType = 0x0a,
  twoColorDetected = false,
  error1 = 0x00,
  statusType = 0x00,
  phase = 0x00,
} = {}) {
  const frame = Buffer.alloc(32, 0);
  frame[0] = 0x80;
  frame[1] = 0x20;
  frame[2] = 0x42;
  frame[3] = 0x34; // QL series ('4')
  frame[4] = modelCode;
  frame[5] = 0x30;
  frame[6] = 0x30;
  frame[8] = error1;
  frame[10] = widthMm;
  frame[11] = mediaType;
  frame[14] = 0x3f;
  frame[17] = lengthMm;
  frame[18] = statusType;
  frame[19] = phase;
  frame[23] = 0x00;
  frame[25] = twoColorDetected ? 0x80 : 0x00;
  return frame;
}

function buildVc500wConfigBody(cassette = '2') {
  return (
    '<?xml version="1.0" encoding="UTF-8"?>' +
    '<config>' +
    '<model_name>VC-500W</model_name>' +
    '<serial_number>SIMSN0001</serial_number>' +
    '<crossweb_dpi>320</crossweb_dpi>' +
    `<mediaFeature><cassette_type>${cassette}</cassette_type></mediaFeature>` +
    '<mediaModes>' +
    '<mediaMode><mode>vivid</mode><speed>0</speed><lpi>317</lpi></mediaMode>' +
    '<mediaMode><mode>color</mode><speed>1</speed><lpi>264</lpi></mediaMode>' +
    '</mediaModes>' +
    '</config>'
  );
}

function buildVc500wStatusBody(state = 'IDLE', stage = 'READY FOR PRINT', error = 'NONE') {
  return (
    '<?xml version="1.0" encoding="UTF-8"?>' +
    '<status>' +
    `<print_state>${state}</print_state>` +
    `<print_job_stage>${stage}</print_job_stage>` +
    `<print_job_error>${error}</print_job_error>` +
    '<remain>12.0</remain>' +
    '</status>'
  );
}

function buildVc500wFramedReply(body) {
  const payload = Buffer.from(body, 'utf8');
  const header = Buffer.from(
    `<status><code>0</code><datasize>${payload.length}</datasize></status>`,
    'utf8',
  );
  return Buffer.concat([header, Buffer.from([0x00]), payload]);
}

function tryConsumePtPage(buf) {
  let i = 0;
  while (i < buf.length && buf[i] === 0x00) i += 1;
  if (i + 2 <= buf.length && buf[i] === 0x1b && buf[i + 1] === 0x40) i += 2;
  let sawInfo = false;
  while (i < buf.length) {
    const b = buf[i];
    if (b === 0x1b) {
      if (i + 3 > buf.length) return null;
      if (buf[i + 1] === 0x69) {
        const cmd = buf[i + 2];
        let len = 3;
        if (cmd === 0x7a) {
          len = 13;
          sawInfo = true;
        } else if (cmd === 0x64) len = 5;
        else if (cmd === 0x4c) len = 6;
        else if (cmd === 0x43) len = 7;
        else if (cmd === 0x61 || cmd === 0x21 || cmd === 0x4d || cmd === 0x41 || cmd === 0x4b || cmd === 0x70) len = 4;
        if (i + len > buf.length) return null;
        i += len;
      } else {
        i += 2;
      }
    } else if (b === 0x4d) {
      if (i + 2 > buf.length) return null;
      i += 2;
    } else if (b === 0x47) {
      if (i + 3 > buf.length) return null;
      const n = buf.readUInt16LE(i + 1);
      if (i + 3 + n > buf.length) return null;
      i += 3 + n;
    } else if (b === 0x5a) {
      i += 1;
    } else if ((b === 0x0c || b === 0x1a) && sawInfo) {
      return i + 1;
    } else {
      i += 1;
    }
  }
  return null;
}

function tryConsumeQlPage(buf) {
  let i = 0;
  while (i < buf.length && buf[i] === 0x00) i += 1;
  if (i + 2 <= buf.length && buf[i] === 0x1b && buf[i + 1] === 0x40) i += 2;
  let sawInfo = false;
  while (i < buf.length) {
    const b = buf[i];
    if (b === 0x1b) {
      if (i + 3 > buf.length) return null;
      if (buf[i + 1] === 0x69) {
        const cmd = buf[i + 2];
        let len = 3;
        if (cmd === 0x7a) {
          len = 13;
          sawInfo = true;
        } else if (cmd === 0x64) len = 5;
        else if (cmd === 0x61 || cmd === 0x21 || cmd === 0x4d || cmd === 0x41 || cmd === 0x4b) len = 4;
        if (i + len > buf.length) return null;
        i += len;
      } else {
        i += 2;
      }
    } else if (b === 0x4d) {
      if (i + 2 > buf.length) return null;
      i += 2;
    } else if (b === 0x67 || b === 0x77) {
      if (i + 3 > buf.length) return null;
      const n = buf[i + 2];
      if (i + 3 + n > buf.length) return null;
      i += 3 + n;
    } else if (b === 0x5a) {
      i += 1;
    } else if ((b === 0x0c || b === 0x1a) && sawInfo) {
      let end = i + 1;
      if (
        b === 0x1a &&
        end + 4 <= buf.length &&
        buf[end] === 0x1b &&
        buf[end + 1] === 0x69 &&
        buf[end + 2] === 0x61 &&
        buf[end + 3] === 0xff
      ) {
        end += 4;
      }
      return end;
    } else {
      i += 1;
    }
  }
  return null;
}

/** Starts a Brother PT two-way TCP status + print completion responder. */
async function startBrotherPtSim(getOpts) {
  let probeCount = 0;
  let pagesPrinted = 0;
  let failAfterPages = null;
  let lastPageBytes = null;
  const tcp = await startTcpServer((socket) => {
    let buf = Buffer.alloc(0);
    let connPages = 0;
    socket.on('data', (chunk) => {
      buf = Buffer.concat([buf, chunk]);
      while (buf.length > 0) {
        if (buf.length >= 3 && buf.subarray(0, 3).equals(ESC_I_S)) {
          buf = buf.subarray(3);
          probeCount += 1;
          socket.write(buildPtStatusFrame({ ...getOpts(), statusType: 0x00, phase: 0x00 }));
          continue;
        }
        const consumed = tryConsumePtPage(buf);
        if (consumed === null) break;
        lastPageBytes = Buffer.from(buf.subarray(0, consumed));
        buf = buf.subarray(consumed);
        if (failAfterPages !== null && connPages >= failAfterPages) {
          failAfterPages = null;
          socket.write(buildPtStatusFrame({ ...getOpts(), error1: 0x02, statusType: 0x02, phase: 0x00 }));
          socket.end();
          return;
        }
        connPages += 1;
        pagesPrinted += 1;
        socket.write(buildPtStatusFrame({ ...getOpts(), statusType: 0x06, phase: 0x01 }));
        socket.write(buildPtStatusFrame({ ...getOpts(), statusType: 0x01, phase: 0x00 }));
      }
    });
    socket.on('error', () => {});
  });
  return {
    ...tcp,
    getProbeCount: () => probeCount,
    getPagesPrinted: () => pagesPrinted,
    getLastPageBytes: () => lastPageBytes,
    setNextJobFailAfterPages: (n) => {
      failAfterPages = typeof n === 'number' && n >= 0 ? n : null;
    },
  };
}

/** Starts a Brother QL two-way TCP status + print completion responder. */
async function startBrotherQlSim(getOpts) {
  let probeCount = 0;
  let pagesPrinted = 0;
  let failAfterPages = null;
  let lastPageBytes = null;
  let capturedPages = [];
  const tcp = await startTcpServer((socket) => {
    let buf = Buffer.alloc(0);
    let connPages = 0;
    socket.on('data', (chunk) => {
      buf = Buffer.concat([buf, chunk]);
      while (buf.length > 0) {
        if (buf.length >= 3 && buf.subarray(0, 3).equals(ESC_I_S)) {
          buf = buf.subarray(3);
          probeCount += 1;
          socket.write(buildQlStatusFrame({ ...getOpts(), statusType: 0x00, phase: 0x00 }));
          continue;
        }
        const consumed = tryConsumeQlPage(buf);
        if (consumed === null) break;
        lastPageBytes = Buffer.from(buf.subarray(0, consumed));
        capturedPages.push(lastPageBytes);
        buf = buf.subarray(consumed);
        if (failAfterPages !== null && connPages >= failAfterPages) {
          failAfterPages = null;
          socket.write(buildQlStatusFrame({ ...getOpts(), error1: 0x02, statusType: 0x02, phase: 0x00 }));
          socket.end();
          return;
        }
        connPages += 1;
        pagesPrinted += 1;
        socket.write(buildQlStatusFrame({ ...getOpts(), statusType: 0x06, phase: 0x01 }));
        socket.write(buildQlStatusFrame({ ...getOpts(), statusType: 0x01, phase: 0x00 }));
        socket.write(buildQlStatusFrame({ ...getOpts(), statusType: 0x06, phase: 0x00 }));
      }
    });
    socket.on('error', () => {});
  });
  return {
    ...tcp,
    getProbeCount: () => probeCount,
    getPagesPrinted: () => pagesPrinted,
    getLastPageBytes: () => lastPageBytes,
    drainCapturedPages: () => {
      const out = capturedPages;
      capturedPages = [];
      return out;
    },
    setNextJobFailAfterPages: (n) => {
      failAfterPages = typeof n === 'number' && n >= 0 ? n : null;
    },
  };
}

/** Starts a Brother VC-500W XML config/status/rawrgb print responder on loopback TCP. */
async function startVc500wSim({ cassette = '2' } = {}) {
  let currentCassette = cassette;
  let configCalls = 0;
  let statusCalls = 0;
  let printJobs = 0;
  let lastNonWhitePixels = 0;
  let lastTotalPixels = 0;
  let failAfterPrints = null;
  let failPrintsSeen = 0;
  let lastPrintJob = null;
  const pendingStages = [];
  const ackOk = Buffer.from('<status><code>0</code></status>\0', 'utf8');

  const enqueuePrintOutcome = () => {
    if (failAfterPrints !== null) {
      if (failPrintsSeen >= failAfterPrints) {
        failAfterPrints = null;
        failPrintsSeen = 0;
        pendingStages.push(['IDLE', 'PRINTING', 'NO MEDIA']);
        return;
      }
      failPrintsSeen += 1;
    }
    pendingStages.push(['BUSY', 'PRINTING', 'NONE'], ['IDLE', 'SUCCESS', 'NONE']);
  };

  const tcp = await startTcpServer((socket) => {
    let acc = Buffer.alloc(0);
    let awaitingRgb = false;
    let expectedRgbBytes = 0;
    let receivedRgbBytes = 0;
    let currentXml = '';
    let rgbChunks = [];
    let rgbCarry = Buffer.alloc(0);
    let curNonWhite = 0;
    let curTotal = 0;

    const scanRgbChunk = (buf) => {
      const merged = rgbCarry.length > 0 ? Buffer.concat([rgbCarry, buf]) : buf;
      const fullLen = merged.length - (merged.length % 3);
      for (let i = 0; i < fullLen; i += 3) {
        curTotal += 1;
        if (merged[i] < 255 || merged[i + 1] < 255 || merged[i + 2] < 255) {
          curNonWhite += 1;
        }
      }
      rgbCarry = fullLen < merged.length ? Buffer.from(merged.subarray(fullLen)) : Buffer.alloc(0);
    };

    socket.on('data', (chunk) => {
      if (awaitingRgb) {
        rgbChunks.push(Buffer.from(chunk));
        receivedRgbBytes += chunk.length;
        scanRgbChunk(chunk);
        if (receivedRgbBytes >= expectedRgbBytes) {
          awaitingRgb = false;
          lastNonWhitePixels = curNonWhite;
          lastTotalPixels = curTotal;
          printJobs += 1;
          lastPrintJob = {
            xml: currentXml,
            rgb: Buffer.concat(rgbChunks).subarray(0, expectedRgbBytes),
          };
          rgbChunks = [];
          enqueuePrintOutcome();
          socket.end(ackOk);
        }
        return;
      }
      acc = Buffer.concat([acc, chunk]);
      const readEnd = acc.indexOf('</read>');
      if (readEnd >= 0) {
        const text = acc.subarray(0, readEnd + 7).toString('utf8');
        acc = acc.subarray(readEnd + 7);
        if (text.includes('/config.xml')) {
          configCalls += 1;
          socket.end(buildVc500wFramedReply(buildVc500wConfigBody(currentCassette)));
        } else if (text.includes('/status.xml')) {
          statusCalls += 1;
          const next = pendingStages.shift() ?? ['IDLE', 'READY FOR PRINT', 'NONE'];
          socket.end(buildVc500wFramedReply(buildVc500wStatusBody(next[0], next[1], next[2] ?? 'NONE')));
        } else {
          socket.end();
        }
        return;
      }
      const printEnd = acc.indexOf('</print>');
      if (printEnd >= 0) {
        const xml = acc.subarray(0, printEnd + 8).toString('utf8');
        const remainder = acc.subarray(printEnd + 8);
        acc = Buffer.alloc(0);
        currentXml = xml;
        const match = xml.match(/<datasize>(\d+)<\/datasize>/);
        expectedRgbBytes = match ? Number(match[1]) : 0;
        receivedRgbBytes = remainder.length;
        rgbChunks = remainder.length > 0 ? [Buffer.from(remainder)] : [];
        rgbCarry = Buffer.alloc(0);
        curNonWhite = 0;
        curTotal = 0;
        if (remainder.length > 0) scanRgbChunk(remainder);
        socket.write(ackOk);
        if (receivedRgbBytes >= expectedRgbBytes) {
          lastNonWhitePixels = curNonWhite;
          lastTotalPixels = curTotal;
          printJobs += 1;
          lastPrintJob = {
            xml: currentXml,
            rgb: Buffer.concat(rgbChunks).subarray(0, expectedRgbBytes),
          };
          rgbChunks = [];
          enqueuePrintOutcome();
          socket.end(ackOk);
        } else {
          awaitingRgb = true;
        }
      }
    });
    socket.on('error', () => {});
  });
  return {
    ...tcp,
    setCassette: (next) => {
      currentCassette = next;
    },
    setNextJobFailAfterPages: (n) => {
      failAfterPrints = typeof n === 'number' && n >= 0 ? n : null;
      failPrintsSeen = 0;
    },
    getStats: () => ({ configCalls, statusCalls, printJobs }),
    getLastPrintJob: () => lastPrintJob,
    getLastRgbStats: () => ({ nonWhitePixels: lastNonWhitePixels, totalPixels: lastTotalPixels }),
  };
}

/**
 * Starts the complete loopback simulator fleet covering all native protocol families:
 * - `pt`: PT-P950NW (24 mm laminated, `brother_raster`)
 * - `pt12`: PT-P950NW (12 mm laminated, `brother_raster`, printable 150 dots @ 360 dpi = 10.583 mm)
 * - `epson`: LW-Z5000 (24 mm normal, `epson_labelworks`, printable 240 dots @ 300 dpi = 20.32 mm)
 * - `ql`: QL-820NWB (62 mm continuous, `brother_ql`, bicolor/mono confirmable)
 * - `ql2`: QL-2150NWB (62 mm continuous, `brother_ql2`, mono)
 * - `tdrj`: TD-4550DNWB (58 mm continuous, `brother_tdrj`, mono)
 * - `fbpl`: TD-4420TN (upright bitmap, `brother_fbpl`, mono)
 * - `vc`: VC-500W (50 mm CZ roll, `brother_vc500w`, full color)
 */
export async function startMockPrinterFleet() {
  let ptOpts = { modelCode: 0x70, widthMm: 24, mediaType: 1 };
  let pt12Opts = { modelCode: 0x70, widthMm: 12, mediaType: 1 };
  let qlOpts = { modelCode: 0x41, widthMm: 62, mediaType: 0x0a, twoColorDetected: false };

  const [pt, pt12, epson, ql, ql2, tdrj, fbpl, vc] = await Promise.all([
    startBrotherPtSim(() => ptOpts),
    startBrotherPtSim(() => pt12Opts),
    startEpsonLwSim({ modelName: 'EPSON LW-Z5000', widthCode: 5, mediaType: 0 }),
    startBrotherQlSim(() => qlOpts),
    startBrotherQl2Sim({ modelCode: 0x35, widthCode: 62, mediaType: 0x4a }),
    startBrotherTdrjSim({ seriesCode: 0x35, modelCode: 0x42, widthMm: 58, mediaType: 0x4a }),
    startBrotherFbplSim({ modelReply: 'TD-4420TN\r\n' }),
    startVc500wSim({ cassette: '2' }),
  ]);

  const allSims = [pt, pt12, epson, ql, ql2, tdrj, fbpl, vc];

  return {
    pt: {
      ...pt,
      setFrame: (opts) => {
        ptOpts = { ...ptOpts, ...opts };
      },
    },
    pt12: {
      ...pt12,
      setFrame: (opts) => {
        pt12Opts = { ...pt12Opts, ...opts };
      },
    },
    epson,
    ql: {
      ...ql,
      setFrame: (opts) => {
        qlOpts = { ...qlOpts, ...opts };
      },
    },
    ql2,
    tdrj,
    fbpl,
    vc,
    allowedPortsCsv: allSims.map((s) => s.port).join(','),
    close: async () => {
      await Promise.all(allSims.map((s) => s.close()));
    },
  };
}
