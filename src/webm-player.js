// 内置 WebM（VP9 + Alpha）播放器
//
// 背景：Tauri 内置资源协议不支持 Range 请求，WebKitGTK/GStreamer 无法直接播放
// tauri:// 下的 WebM；即使能播，Linux 上的 VP9 解码链路也会丢失 Alpha 通道。
// 因此这里内置 @libav.js/variant-webm-vp9（FFmpeg + libvpx 的 WASM 构建），
// 在页面内完成解封装、解码、YUVA420P → RGBA 转换与裁剪，再绘制到 <canvas>。
//
// 播放时钟不依赖 requestAnimationFrame / setTimeout：有些 WebKitGTK 环境会挂起
// 页面定时器；改由 Rust 后端在动画激活期间发送 `pet-anim-tick` 事件，前端每次
// 收到事件调用 WebmPlayer.tick() 按时间戳选帧并绘制。

export const WEBM_CROP = { x: 152, y: 0, w: 300, h: 338 };

// libav.js 的像素格式枚举：AV_PIX_FMT_YUVA420P = 33（Y/U/V 三个分量 + 全尺寸 Alpha 平面）
const AV_PIX_FMT_YUVA420P = 33;
const DECODE_BATCH = 16;
const QUEUE_HIGH_WATER = 48;
const QUEUE_LOW_WATER = 24;
const FALLBACK_FRAME_MS = 1000 / 24;
const LIBAV_MODULE_PATH = './vendor/libav/libav-6.11.9.0.2-webm-vp9.wasm.mjs';
const LIBAV_WASM_PATH = './vendor/libav/libav-6.11.9.0.2-webm-vp9.wasm.wasm';

let libavPromise = null;
let fileSerial = 0;
const animationCache = new Map();

// 懒加载并初始化 libav.js（约 3.3MB WASM，只在显示内置 WebM 动画时加载一次）
export async function getLibAV() {
  if (!libavPromise) {
    libavPromise = (async () => {
      const moduleUrl = new URL(LIBAV_MODULE_PATH, import.meta.url).href;
      const mod = await import(moduleUrl);
      const LibAVFactory = mod.default || mod;
      const wasmUrl = new URL(LIBAV_WASM_PATH, import.meta.url).href;
      return await LibAVFactory({ wasmurl: wasmUrl });
    })().catch((error) => {
      libavPromise = null;
      throw error;
    });
  }
  return libavPromise;
}

// 根据视频包时间戳计算帧间隔：优先用首尾跨度求平均（避免毫秒取整导致 41/42ms
// 交替时的中位数偏差），时间戳异常时回退到相邻差值中位数，再回退 24fps。
export function computeFrameMs(packets, video = {}) {
  const times = [];
  const deltas = [];
  let previous = null;
  for (const packet of packets) {
    if (!packet) continue;
    const pts = Number(packet.pts ?? 0) + Number(packet.ptshi ?? 0) * 4294967296;
    const tbNum = Number(packet.time_base_num || video.time_base_num || 1);
    const tbDen = Number(packet.time_base_den || video.time_base_den || 1);
    if (!Number.isFinite(pts) || !tbNum || !tbDen) continue;
    const timeMs = (pts * tbNum * 1000) / tbDen;
    times.push(timeMs);
    if (previous !== null && timeMs > previous) deltas.push(timeMs - previous);
    previous = timeMs;
  }
  const clamp = (value) =>
    Number.isFinite(value) && value > 0 ? Math.min(1000, Math.max(10, value)) : null;

  if (deltas.length && times.length === deltas.length + 1) {
    const average = (times[times.length - 1] - times[0]) / deltas.length;
    const clamped = clamp(average);
    if (clamped !== null) return clamped;
  }
  if (deltas.length) {
    deltas.sort((a, b) => a - b);
    const clamped = clamp(deltas[Math.floor(deltas.length / 2)]);
    if (clamped !== null) return clamped;
  }
  return FALLBACK_FRAME_MS;
}

// 解封装一个 WebM Blob：读取一次并缓存所有压缩包与 codecpar，供每次循环解码复用。
// 返回对象同时携带 lib（解码器实例），调用方不要跨帧保留对压缩包的修改。
export async function prepareWebmAnimation(lib, blob, sourceUrl = '') {
  if (!lib) throw new Error('WebM 解码器未初始化');
  if (!blob || typeof blob.size !== 'number' || blob.size === 0) {
    throw new Error('WebM 文件为空');
  }

  const name = `pet-anim-${++fileSerial}.webm`;
  let fmtCtx = 0;
  let packetPtr = 0;
  let streams = [];
  let video = null;
  let codecpar = null;
  let packets = [];
  let videoIndex = -1;

  await lib.mkreadaheadfile(name, blob);
  try {
    [fmtCtx, streams] = await lib.ff_init_demuxer_file(name);
    video = streams.find((stream) => stream.codec_type === 0);
    if (!video) throw new Error('WebM 中没有视频流');
    videoIndex = video.index;

    // codecpar 属于解封装上下文，关闭输入前先复制出来
    codecpar = await lib.ff_copyout_codecpar(video.codecpar);
    packetPtr = await lib.av_packet_alloc();
    const [, byStream] = await lib.ff_read_frame_multi(fmtCtx, packetPtr, { limit: 1 << 30 });
    packets = (byStream && byStream[videoIndex]) || [];
    if (!packets.length) throw new Error('WebM 中没有可解码的视频帧');

    const frameMs = computeFrameMs(packets, video);
    return { lib, sourceUrl, codecpar, packets, frameMs };
  } finally {
    if (packetPtr) {
      try {
        await lib.av_packet_free_js(packetPtr);
      } catch {
        // 忽略清理失败
      }
    }
    if (fmtCtx) {
      try {
        await lib.avformat_close_input_js(fmtCtx);
      } catch {
        // 忽略清理失败
      }
    }
    try {
      await lib.unlink(name);
    } catch {
      // 忽略清理失败
    }
  }
}

async function fetchAndPrepare(url, { lib, fetchImpl } = {}) {
  const libav = lib || (await getLibAV());
  const fetchFn = fetchImpl || fetch;
  const response = await fetchFn(url);
  if (!response.ok) {
    throw new Error(`WebM 加载失败 (${response.status}): ${url}`);
  }
  const blob = await response.blob();
  return await prepareWebmAnimation(libav, blob, url);
}

// 加载并解封装指定 URL 的 WebM；同一 URL 只解封装一次。
// 选项主要供测试注入；正常调用不传选项，使用内置 WASM 解码器与同源 fetch。
export function loadWebmAnimation(url, options) {
  if (options && (options.lib || options.fetchImpl)) {
    return fetchAndPrepare(url, options);
  }
  let pending = animationCache.get(url);
  if (!pending) {
    pending = fetchAndPrepare(url).catch((error) => {
      animationCache.delete(url);
      throw error;
    });
    animationCache.set(url, pending);
  }
  return pending;
}

// 将 YUVA420P 帧按 crop 区域转换为 RGBA（Uint8ClampedArray）。
// 色彩矩阵使用 BT.601 有限范围（ffmpeg 生成这些素材时的默认 RGB↔YUV 转换），
// Alpha 来自第 4 个平面，保持直通（非预乘）。
export function frameToRgba(frame, crop = WEBM_CROP) {
  if (!frame || !frame.data || !Array.isArray(frame.layout) || frame.layout.length < 4) {
    throw new Error('WebM 帧缺少 YUVA 平面');
  }
  if (frame.format !== AV_PIX_FMT_YUVA420P) {
    throw new Error(`不支持的 WebM 像素格式: ${frame.format}（需要带 Alpha 的 YUVA420P）`);
  }

  const fw = frame.width;
  const fh = frame.height;
  const x0 = crop.x | 0;
  const y0 = crop.y | 0;
  const w = crop.w | 0;
  const h = crop.h | 0;
  if (x0 < 0 || y0 < 0 || w <= 0 || h <= 0 || x0 + w > fw || y0 + h > fh) {
    throw new Error(`WebM 裁剪区域超出帧范围: ${fw}x${fh}`);
  }

  const data = frame.data;
  const yPlane = frame.layout[0];
  const uPlane = frame.layout[1];
  const vPlane = frame.layout[2];
  const aPlane = frame.layout[3];
  const out = new Uint8ClampedArray(w * h * 4);

  for (let y = 0; y < h; y += 1) {
    const sy = y0 + y;
    const yRow = yPlane.offset + sy * yPlane.stride;
    const aRow = aPlane.offset + sy * aPlane.stride;
    const uvRow = sy >> 1;
    const uRow = uPlane.offset + uvRow * uPlane.stride;
    const vRow = vPlane.offset + uvRow * vPlane.stride;
    let o = y * w * 4;
    for (let x = 0; x < w; x += 1) {
      const sx = x0 + x;
      const c = data[yRow + sx] - 16;
      const d = data[uRow + (sx >> 1)] - 128;
      const e = data[vRow + (sx >> 1)] - 128;
      let r = (298 * c + 409 * e + 128) >> 8;
      let g = (298 * c - 100 * d - 208 * e + 128) >> 8;
      let b = (298 * c + 516 * d + 128) >> 8;
      r = r < 0 ? 0 : r > 255 ? 255 : r;
      g = g < 0 ? 0 : g > 255 ? 255 : g;
      b = b < 0 ? 0 : b > 255 ? 255 : b;
      out[o] = r;
      out[o + 1] = g;
      out[o + 2] = b;
      out[o + 3] = data[aRow + sx];
      o += 4;
    }
  }
  return out;
}

// WebmPlayer：按时间戳驱动、可循环的单动画播放器。
// 用法：await player.play(url)；之后在外部 tick 事件中调用 player.tick()。
// 可选 play(url, { loop, onCycleEnd })：loop = false 时只播放一遍；
// onCycleEnd 在每轮播放到结尾时回调（循环动画每圈都会回调），供“完成一次动作后退出”的状态使用。
export class WebmPlayer {
  #canvas;
  #ctx;
  #loader;
  #onError;
  #generation = 0;
  #sourceUrl = '';
  #session = null;
  #pumping = false;

  constructor({ canvas, onError = null, loader = loadWebmAnimation } = {}) {
    if (!canvas || typeof canvas.getContext !== 'function') {
      throw new Error('WebmPlayer 需要一个 canvas 元素');
    }
    const ctx = canvas.getContext('2d');
    if (!ctx) throw new Error('无法获取 canvas 2D 上下文');
    this.#canvas = canvas;
    this.#ctx = ctx;
    this.#loader = loader;
    this.#onError = onError;
  }

  get currentUrl() {
    return this.#sourceUrl;
  }

  get playing() {
    return Boolean(this.#session);
  }

  // 切换到新的 WebM。加载/解码失败会 reject（若已被更新的 play/stop 取代则静默返回）。
  // 同一 URL 且尚未播完时重复调用 play：只更新循环与周期回调，不重新解码。
  async play(url, { loop = true, onCycleEnd = null } = {}) {
    if (!url) throw new Error('缺少 WebM 地址');
    const current = this.#session;
    if (this.#sourceUrl === url && current && !current.finished) {
      current.loop = loop;
      current.onCycleEnd = onCycleEnd;
      return;
    }
    const generation = ++this.#generation;
    this.#sourceUrl = url;
    this.#discardSession();

    let anim;
    try {
      anim = await this.#loader(url);
    } catch (error) {
      if (generation !== this.#generation) return;
      this.#sourceUrl = '';
      throw error;
    }
    if (generation !== this.#generation) return;

    const session = this.#newSession(anim);
    session.loop = loop;
    session.onCycleEnd = onCycleEnd;
    this.#session = session;
    void this.#pump(session);
  }

  // 停止播放并清空画布（切到自定义形象或降级 GIF 时调用）
  stop() {
    this.#generation += 1;
    this.#sourceUrl = '';
    this.#discardSession();
    try {
      this.#ctx.clearRect(0, 0, this.#canvas.width, this.#canvas.height);
    } catch {
      // 忽略
    }
  }

  // 由外部 tick 事件驱动：按经过时间选择应显示的帧并绘制。
  tick(now = Date.now()) {
    const session = this.#session;
    if (!session || session.stale) return;
    const { anim } = session;
    const queue = session.queue;

    // 新一轮循环在第一帧就绪时才开始计时，避免解码启动时间造成跳帧
    if (session.loopStart === 0) {
      if (!queue.length) {
        this.#maybePump(session);
        return;
      }
      session.loopStart = now;
    }

    const total = session.exhausted ? session.count : anim.packets.length;
    if (total <= 0) {
      this.#maybePump(session);
      return;
    }

    const elapsed = Math.max(0, now - session.loopStart);
    let desired = Math.floor(elapsed / anim.frameMs);
    if (desired >= total) {
      if (session.exhausted) {
        if (!session.finished) {
          session.finished = true;
          const onCycleEnd = session.onCycleEnd;
          session.onCycleEnd = null;
          if (typeof onCycleEnd === 'function') {
            try {
              onCycleEnd();
            } catch (error) {
              console.error('[OpenCode Pets] WebM 周期回调执行失败:', error);
            }
          }
        }
        // 周期回调可能已同步切换播放源；只有仍在当前会话时才继续循环
        if (session !== this.#session || session.stale) return;
        if (session.loop === false) return;
        this.#resetLoop(session);
        this.#maybePump(session);
        return;
      }
      // 解码尚未追上时间：先显示范围内的最后一帧，等解码器追上来
      desired = total - 1;
    }

    // 丢弃已经过时的帧，缓冲区保持有界
    while (session.base < desired && queue.length > 0) {
      queue.shift();
      session.base += 1;
    }

    if (queue.length > 0 && session.base === desired) {
      const frame = queue[0];
      if (session.lastDrawn !== frame) {
        this.#ctx.putImageData(frame, 0, 0);
        session.lastDrawn = frame;
      }
    }
    this.#maybePump(session);
  }

  // ---------- 内部实现 ----------

  #newSession(anim) {
    return {
      anim,
      queue: [],
      base: 0,
      next: 0,
      count: 0,
      exhausted: false,
      loopStart: 0,
      dec: null,
      lastDrawn: null,
      stale: false,
      // loop = false 时只播放一遍；onCycleEnd 在每轮播完时回调一次
      loop: true,
      onCycleEnd: null,
      finished: false,
    };
  }

  #resetLoop(session) {
    session.queue = [];
    session.base = 0;
    session.next = 0;
    session.count = 0;
    session.exhausted = false;
    session.loopStart = 0;
    session.lastDrawn = null;
    session.finished = false;
  }

  #discardSession() {
    const session = this.#session;
    this.#session = null;
    if (!session) return;
    session.stale = true;
    session.queue = [];
    // 若当前没有解码任务在跑，直接释放；否则由 #pump 在 await 返回后释放
    if (!this.#pumping && session.dec) {
      const dec = session.dec;
      session.dec = null;
      void this.#freeDecoder(session.anim.lib, dec);
    }
  }

  #maybePump(session) {
    if (session !== this.#session || session.stale || session.exhausted) return;
    if (this.#pumping) return;
    if (session.queue.length <= QUEUE_LOW_WATER) {
      void this.#pump(session);
    }
  }

  async #freeDecoder(lib, dec) {
    if (!dec) return;
    try {
      await lib.ff_free_decoder(dec.ctx, dec.pkt, dec.frame);
    } catch {
      // 忽略释放失败
    }
  }

  async #releaseDecoder(session) {
    const dec = session.dec;
    session.dec = null;
    if (dec) await this.#freeDecoder(session.anim.lib, dec);
  }

  #fail(session, error) {
    session.stale = true;
    session.queue = [];
    if (this.#session === session) this.#session = null;
    if (this.#sourceUrl) this.#sourceUrl = '';
    if (typeof this.#onError === 'function') {
      try {
        this.#onError(error);
      } catch (callbackError) {
        console.error('[OpenCode Pets] WebmPlayer onError 回调异常:', callbackError);
      }
    }
  }

  async #pump(session) {
    if (this.#pumping || session !== this.#session || session.stale) return;
    this.#pumping = true;
    try {
      const { anim } = session;
      const lib = anim.lib;

      while (session === this.#session && !session.stale && !session.exhausted) {
        if (session.queue.length >= QUEUE_HIGH_WATER) break;

        if (!session.dec) {
          const [codec, ctx, pkt, frame] = await lib.ff_init_decoder('libvpx-vp9', {
            codecpar: anim.codecpar,
          });
          if (session !== this.#session || session.stale) {
            await this.#freeDecoder(lib, { ctx, pkt, frame });
            break;
          }
          session.dec = { ctx, pkt, frame };
        }

        const start = session.next;
        if (start >= anim.packets.length) {
          await this.#releaseDecoder(session);
          session.exhausted = true;
          break;
        }
        const end = Math.min(start + DECODE_BATCH, anim.packets.length);
        const fin = end >= anim.packets.length;
        const batch = anim.packets.slice(start, end);
        const dec = session.dec;
        const frames = await lib.ff_decode_multi(dec.ctx, dec.pkt, dec.frame, batch, {
          fin,
          copyoutFrame: 'video',
        });

        if (session !== this.#session || session.stale) {
          await this.#releaseDecoder(session);
          break;
        }

        for (const frame of frames) {
          const rgba = frameToRgba(frame, WEBM_CROP);
          const image = this.#ctx.createImageData(WEBM_CROP.w, WEBM_CROP.h);
          image.data.set(rgba);
          session.queue.push(image);
          session.count += 1;
        }
        session.next = end;

        if (fin) {
          await this.#releaseDecoder(session);
          session.exhausted = true;
          break;
        }
      }
    } catch (error) {
      if (session === this.#session && !session.stale) {
        await this.#releaseDecoder(session);
        this.#fail(session, error);
      }
    } finally {
      this.#pumping = false;
      const current = this.#session;
      // 若播放源在解码期间被切换，立刻接着为当前会话预解码
      if (current && !current.stale && current !== session) {
        void this.#pump(current);
      }
    }
  }
}
