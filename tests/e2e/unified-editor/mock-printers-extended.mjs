// Extended loopback protocol simulators for Epson LabelWorks (UDP+TCP TPRT),
// Brother QL2, Brother TD/RJ, and Brother FBPL printers used by the cutover gate suite.
import dgram from 'node:dgram';
import net from 'node:net';

const ESC_I_S = Buffer.from([0x1b, 0x69, 0x53]);
const FBPL_CMD_STATUS_EXT = Buffer.from([0x1b, 0x21, 0x53]);
const FBPL_CMD_MODEL_INQ = Buffer.from('~!T\r\n', 'ascii');
const TDRJ_MEDIA_PREFIX = Buffer.from([0x1b, 0x69, 0x55, 0x77, 0x01]);
const EPSON_PRINT_END = Buffer.from([0x1b, 0x7b, 0x03, 0x40, 0x40, 0x7d]);

export async function startTcpServer(onConnection, { host = '127.0.0.1', port = 0 } = {}) {
  const server = net.createServer(onConnection);
  const sockets = new Set();
  server.on('connection', (socket) => {
    sockets.add(socket);
    socket.on('close', () => sockets.delete(socket));
  });
  await new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(port, host, resolve);
  });
  const addr = server.address();
  return {
    host,
    port: addr.port,
    endpoint: `tcp://${host}:${addr.port}`,
    close: () =>
      new Promise((resolve) => {
        for (const s of sockets) s.destroy();
        server.close(() => resolve());
      }),
  };
}

/**
 * Binds TCP and UDP sockets on port 9100 of an unused `127.0.0.x` loopback address.
 * Backend policy (`src/config.rs`) enforces port 9100 for `epson_labelworks`.
 */
async function bindTcpUdpPair(onTcpConnection) {
  const baseOctet = 20 + Math.floor(Math.random() * 180);
  for (let offset = 0; offset < 40; offset += 1) {
    const host = `127.0.0.${((baseOctet + offset) % 230) + 10}`;
    let tcp = null;
    try {
      tcp = await startTcpServer(onTcpConnection, { host, port: 9100 });
      const udp = dgram.createSocket('udp4');
      await new Promise((resolve, reject) => {
        udp.once('error', reject);
        udp.bind(9100, host, () => {
          udp.off('error', reject);
          resolve();
        });
      });
      return {
        host,
        port: tcp.port,
        endpoint: `tcp://${host}:${tcp.port}`,
        udp,
        close: async () => {
          await new Promise((resolve) => udp.close(() => resolve()));
          await tcp.close();
        },
      };
    } catch {
      if (tcp) await tcp.close().catch(() => {});
    }
  }
  throw new Error('Failed to bind matching TCP+UDP loopback 9100 port for Epson simulator');
}

function buildEpsonStatusPayload({ state = 0, widthCode = 5, mediaType = 0, pages = 0 }) {
  const buf = Buffer.alloc(78, 0);
  buf[0] = 78;
  buf[1] = state;
  buf[3] = widthCode;
  buf[4] = mediaType;
  buf.writeUInt16BE(pages & 0xffff, 12);
  buf.writeUInt32BE(31000, 25);
  buf[31] = 1;
  return buf;
}

function buildEpsonReply(request, payload) {
  const header = Buffer.from(request.subarray(0, 32));
  header.write('tprt', 0, 4, 'ascii');
  header.writeUInt32BE(payload.length, 20);
  return Buffer.concat([header, payload]);
}

/**
 * Starts an authentic Epson LabelWorks UDP+TCP TPRT simulator (default LW-Z5000, 24 mm tape).
 * Handles probe (`cmd=5`, `cmd=1`), ownership (`cmd=2/3/4`), reset (`cmd=0x101/0x100`),
 * TCP raster reception, and page completion counter progression.
 */
export async function startEpsonLwSim({
  modelName = 'EPSON LW-Z5000',
  widthCode = 5,
  mediaType = 0,
} = {}) {
  let currentWidthCode = widthCode;
  let currentMediaType = mediaType;
  let completedPages = 0;
  let pendingGroupPages = 0;
  let motionReported = false;
  let lastJobBytes = null;

  const pair = await bindTcpUdpPair((socket) => {
    let totalBytes = 0;
    let markedComplete = false;
    let tail = Buffer.alloc(0);
    const chunks = [];
    socket.on('data', (chunk) => {
      chunks.push(Buffer.from(chunk));
      totalBytes += chunk.length;
      tail = Buffer.concat([tail, chunk]).subarray(-32);
      // `JOB_PREFIX` begins with `ESC { 03 @@ }` too, so only treat a trailing `PRINT_END`
      // after raster payload bytes (> 32 B) as page completion.
      if (!markedComplete && totalBytes > 32 && tail.includes(EPSON_PRINT_END)) {
        markedComplete = true;
        lastJobBytes = Buffer.concat(chunks);
        pendingGroupPages = 1;
      }
    });
    socket.on('end', () => {
      if (chunks.length > 0 && totalBytes > 32) {
        lastJobBytes = Buffer.concat(chunks);
      }
      if (!markedComplete && totalBytes > 0 && pendingGroupPages === 0) {
        markedComplete = true;
        pendingGroupPages = 1;
      }
    });
    socket.on('error', () => {});
  });

  pair.udp.on('message', (msg, rinfo) => {
    if (msg.length < 32) return;
    const command = msg.readUInt32BE(16);
    let body;
    if (command === 5) {
      body = Buffer.alloc(64, 0);
      body.write(modelName, 0, 'ascii');
    } else if (command === 2 || command === 3 || command === 4) {
      body = Buffer.from([3, 0, 0]);
    } else if (command === 0x101) {
      pendingGroupPages = 0;
      motionReported = false;
      body = Buffer.alloc(0);
    } else if (command === 0x100) {
      body = Buffer.from([0x10]);
    } else if (command === 1) {
      let state = 0;
      if (pendingGroupPages > 0 && !motionReported) {
        state = 2;
        motionReported = true;
      } else if (pendingGroupPages > 0 && motionReported) {
        completedPages += pendingGroupPages;
        pendingGroupPages = 0;
        motionReported = false;
        state = 0;
      }
      body = buildEpsonStatusPayload({
        state,
        widthCode: currentWidthCode,
        mediaType: currentMediaType,
        pages: completedPages,
      });
    } else {
      body = Buffer.alloc(0);
    }
    pair.udp.send(buildEpsonReply(msg, body), rinfo.port, rinfo.address);
  });

  return {
    port: pair.port,
    endpoint: pair.endpoint,
    setMedia: ({ widthCode: nextW, mediaType: nextType } = {}) => {
      if (typeof nextW === 'number') currentWidthCode = nextW;
      if (typeof nextType === 'number') currentMediaType = nextType;
    },
    getCompletedPages: () => completedPages,
    getLastJobBytes: () => lastJobBytes,
    close: pair.close,
  };
}

/** Builds a 32-byte Brother QL2 status frame (`QL-2150NWB` default, series `0x44`, model `0x35`). */
export function buildQl2StatusFrame({
  modelCode = 0x35,
  widthCode = 62,
  mediaType = 0x4a,
  lengthCode = 0,
  twoColor = false,
  supportsMode9 = true,
  statusType = 0x00,
  phase = 0x00,
} = {}) {
  const f = Buffer.alloc(32, 0);
  f[0] = 0x80;
  f[1] = 0x20;
  f[2] = 0x42;
  f[3] = 0x44; // QL2 series ('D')
  f[4] = modelCode;
  f[5] = 0x30;
  f[10] = widthCode;
  f[11] = mediaType;
  f[15] = supportsMode9 ? 1 : 0;
  f[16] = 0x55;
  f[17] = lengthCode;
  f[18] = statusType;
  f[19] = phase;
  f[25] = twoColor ? 0x81 : 0x01;
  return f;
}

function tryConsumeQl2Page(buf) {
  let i = 0;
  while (i < buf.length && buf[i] === 0x00) i += 1;
  if (i + 2 <= buf.length && buf[i] === 0x1b && buf[i + 1] === 0x40) i += 2;
  let sawInfo = false;
  while (i < buf.length) {
    const b = buf[i];
    if (b === 0x1b) {
      if (i + 3 > buf.length) return null;
      if (buf[i + 1] === 0x5e && buf[i + 2] === 0x39) {
        if (i + 5 > buf.length) return null;
        const n = buf.readUInt16LE(i + 3);
        if (i + 5 + n > buf.length) return null;
        i += 5 + n;
      } else if (buf[i + 1] === 0x69) {
        const cmd = buf[i + 2];
        let len = 3;
        if (cmd === 0x7a) {
          len = 13;
          sawInfo = true;
        } else if (cmd === 0x55 || cmd === 0x4c) len = 6;
        else if (cmd === 0x64) len = 5;
        else if (cmd === 0x61 || cmd === 0x21 || cmd === 0x70 || cmd === 0x4b || cmd === 0x4d || cmd === 0x41) len = 4;
        else if (cmd === 0x11) {
          if (i + 8 > buf.length) return null;
          len = 8 + buf.readUInt16LE(i + 6);
        } else if (cmd === 0x43) {
          if (i + 4 > buf.length) return null;
          len = 4 + 3 * buf[i + 3];
        }
        if (i + len > buf.length) return null;
        i += len;
      } else {
        i += 2;
      }
    } else if (b === 0x4d) {
      if (i + 2 > buf.length) return null;
      i += 2;
    } else if (b === 0x67) {
      if (i + 3 > buf.length) return null;
      const n = buf.readUInt16BE(i + 1);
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

/** Starts a Brother QL2 bidirectional TCP simulator (`QL-2150NWB` default). */
export async function startBrotherQl2Sim(initial = {}) {
  let state = {
    modelCode: 0x35,
    widthCode: 62,
    mediaType: 0x4a,
    lengthCode: 0,
    twoColor: false,
    supportsMode9: true,
    ...initial,
  };
  let pagesPrinted = 0;

  const tcp = await startTcpServer((socket) => {
    let buf = Buffer.alloc(0);
    socket.on('data', (chunk) => {
      buf = Buffer.concat([buf, chunk]);
      while (buf.length > 0) {
        if (buf.length >= 3 && buf.subarray(0, 3).equals(ESC_I_S)) {
          buf = buf.subarray(3);
          socket.write(buildQl2StatusFrame({ ...state, statusType: 0x00, phase: 0x00 }));
          continue;
        }
        const consumed = tryConsumeQl2Page(buf);
        if (consumed === null) break;
        buf = buf.subarray(consumed);
        pagesPrinted += 1;
        socket.write(buildQl2StatusFrame({ ...state, statusType: 0x06, phase: 0x01 }));
        socket.write(buildQl2StatusFrame({ ...state, statusType: 0x01, phase: 0x00 }));
        socket.write(buildQl2StatusFrame({ ...state, statusType: 0x06, phase: 0x00 }));
      }
    });
    socket.on('error', () => {});
  });

  return {
    ...tcp,
    setMedia: (patch) => {
      state = { ...state, ...patch };
    },
    getPagesPrinted: () => pagesPrinted,
  };
}

/** Builds a 32-byte Brother TD/RJ status frame (`TD-4550DNWB` default, series `0x35`, model `0x42`). */
export function buildTdrjStatusFrame({
  seriesCode = 0x35,
  modelCode = 0x42,
  widthMm = 58,
  mediaType = 0x4a,
  lengthMm = 0,
  statusType = 0x00,
  phase = 0x00,
} = {}) {
  const f = Buffer.alloc(32, 0);
  f[0] = 0x80;
  f[1] = 0x20;
  f[2] = 0x42;
  f[3] = seriesCode;
  f[4] = modelCode;
  f[5] = 0x30;
  f[10] = widthMm;
  f[11] = mediaType;
  f[17] = lengthMm;
  f[18] = statusType;
  f[19] = phase;
  return f;
}

function tryConsumeTdrjPage(buf) {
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
        if (cmd === 0x55) {
          if (i + 132 > buf.length) return null;
          i += 132;
          continue;
        }
        let len = 3;
        if (cmd === 0x7a) {
          len = 13;
          sawInfo = true;
        } else if (cmd === 0x64) len = 5;
        else if (cmd === 0x61 || cmd === 0x21 || cmd === 0x4d || cmd === 0x41 || cmd === 0x4b || cmd === 0x77) len = 4;
        if (i + len > buf.length) return null;
        i += len;
      } else {
        i += 2;
      }
    } else if (b === 0x4d) {
      if (i + 2 > buf.length) return null;
      i += 2;
    } else if (b === 0x67) {
      if (i + 3 > buf.length) return null;
      const n = buf[i + 2];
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

/** Starts a Brother TD/RJ bidirectional TCP simulator (`TD-4550DNWB` default). */
export async function startBrotherTdrjSim(initial = {}) {
  let state = {
    seriesCode: 0x35,
    modelCode: 0x42,
    widthMm: 58,
    mediaType: 0x4a,
    lengthMm: 0,
    ...initial,
  };
  let pagesPrinted = 0;

  const tcp = await startTcpServer((socket) => {
    let buf = Buffer.alloc(0);
    socket.on('data', (chunk) => {
      buf = Buffer.concat([buf, chunk]);
      while (buf.length > 0) {
        if (buf.length >= 3 && buf.subarray(0, 3).equals(ESC_I_S)) {
          buf = buf.subarray(3);
          socket.write(buildTdrjStatusFrame({ ...state, statusType: 0x00, phase: 0x00 }));
          continue;
        }
        if (buf.length >= 4 && buf[0] === 0x1b && buf[1] === 0x69 && buf[2] === 0x61 && buf[3] === 0xff) {
          buf = buf.subarray(4);
          continue;
        }
        const consumed = tryConsumeTdrjPage(buf);
        if (consumed === null) break;
        const pageBytes = buf.subarray(0, consumed);
        const mediaPos = pageBytes.indexOf(TDRJ_MEDIA_PREFIX);
        if (mediaPos >= 0 && mediaPos + 132 <= pageBytes.length) {
          const blkWidth = pageBytes[mediaPos + 11];
          const blkLen = pageBytes[mediaPos + 12];
          if (blkWidth > 0) {
            state = { ...state, widthMm: blkWidth, lengthMm: blkLen };
          }
        }
        buf = buf.subarray(consumed);
        pagesPrinted += 1;
        socket.write(buildTdrjStatusFrame({ ...state, statusType: 0x06, phase: 0x01 }));
        socket.write(buildTdrjStatusFrame({ ...state, statusType: 0x01, phase: 0x00 }));
        socket.write(buildTdrjStatusFrame({ ...state, statusType: 0x06, phase: 0x00 }));
      }
    });
    socket.on('error', () => {});
  });

  return {
    ...tcp,
    setMedia: (patch) => {
      state = { ...state, ...patch };
    },
    getPagesPrinted: () => pagesPrinted,
  };
}

function buildFbplFrame(b1, b2, b3, b4) {
  return Buffer.from([0x02, b1, b2, b3, b4, 0x03, 0x0d, 0x0a]);
}

/** Starts a Brother FBPL bidirectional TCP simulator (`TD-4420TN` default). */
export async function startBrotherFbplSim({ modelReply = 'TD-4420TN\r\n' } = {}) {
  const modelBuf = Buffer.from(modelReply, 'ascii');
  let jobsPrinted = 0;

  const tcp = await startTcpServer((socket) => {
    let buf = Buffer.alloc(0);
    let sawPrint = false;
    let postPolls = 0;
    socket.on('data', (chunk) => {
      buf = Buffer.concat([buf, chunk]);
      while (buf.length > 0) {
        if (buf.length >= 3 && buf.subarray(0, 3).equals(FBPL_CMD_STATUS_EXT)) {
          buf = buf.subarray(3);
          if (sawPrint) {
            const p = postPolls;
            postPolls += 1;
            socket.write(
              p === 0
                ? buildFbplFrame(0x50, 0x40, 0x40, 0x40)
                : buildFbplFrame(0x40, 0x40, 0x40, 0x40),
            );
          } else {
            socket.write(buildFbplFrame(0x40, 0x40, 0x40, 0x40));
          }
        } else if (buf.length >= FBPL_CMD_MODEL_INQ.length && buf.subarray(0, FBPL_CMD_MODEL_INQ.length).equals(FBPL_CMD_MODEL_INQ)) {
          buf = buf.subarray(FBPL_CMD_MODEL_INQ.length);
          socket.write(modelBuf);
        } else {
          const nextStatus = buf.indexOf(FBPL_CMD_STATUS_EXT);
          const nextModel = buf.indexOf(FBPL_CMD_MODEL_INQ);
          let split = buf.length;
          if (nextStatus > 0) split = Math.min(split, nextStatus);
          if (nextModel > 0) split = Math.min(split, nextModel);
          const payload = buf.subarray(0, split);
          buf = buf.subarray(split);
          if (payload.includes(Buffer.from('PRINT ', 'ascii'))) {
            sawPrint = true;
            postPolls = 0;
            jobsPrinted += 1;
          }
        }
      }
    });
    socket.on('error', () => {});
  });

  return {
    ...tcp,
    getJobsPrinted: () => jobsPrinted,
  };
}
