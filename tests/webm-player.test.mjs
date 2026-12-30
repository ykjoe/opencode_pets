// Node 端回归测试：内置 WebM 解封装/解码/Alpha 转换与 WebmPlayer 时钟驱动播放。
// 运行：node --test tests/webm-player.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { fileURLToPath } from 'node:url';
import LibAVFactory from '../src/vendor/libav/libav-6.11.9.0.2-webm-vp9.wasm.mjs';
import {
  WEBM_CROP,
  WebmPlayer,
  computeFrameMs,
  frameToRgba,
  prepareWebmAnimation,
} from '../src/webm-player.js';

const wasmPath = fileURLToPath(
  new URL('../src/vendor/libav/libav-6.11.9.0.2-webm-vp9.wasm.wasm', import.meta.url),
);
const idlePath = fileURLToPath(
  new URL('../src/assets/skins/deepseek/idle.webm', import.meta.url),
);

const lib = await LibAVFactory({ wasmurl: wasmPath });
const idleAnim = await prepareWebmAnimation(
  lib,
  new Blob([fs.readFileSync(idlePath)]),
  'idle.webm',
);

function makeFakeCanvas() {
  const state = { draws: [], clears: 0, width: WEBM_CROP.w, height: WEBM_CROP.h };
  const ctx = {
    createImageData(w, h) {
      return { width: w, height: h, data: new Uint8ClampedArray(w * h * 4) };
    },
    putImageData(image) {
      state.draws.push(image);
    },
    clearRect() {
      state.clears += 1;
    },
  };
  return { canvas: { width: state.width, height: state.height, getContext: () => ctx }, state };
}

// 让 WASM 解码的 Promise 链与测试循环交替推进（不使用真实时间的长等待）
async function settle(ms = 1) {
  const end = Date.now() + ms;
  do {
    await new Promise((resolve) => setImmediate(resolve));
  } while (Date.now() < end);
}

test('demuxes bundled idle.webm and computes 24fps timing from PTS span', () => {
  assert.equal(idleAnim.packets.length, 241);
  assert.equal(idleAnim.codecpar.width, 640);
  assert.equal(idleAnim.codecpar.height, 360);
  assert.ok(Math.abs(idleAnim.frameMs - 1000 / 24) < 0.05, `frameMs=${idleAnim.frameMs}`);

  // 毫秒时基下 PTS 为 0,41,83,125...，平均间隔应接近 41.67ms 而不是中位数 42ms
  const fakePackets = [0, 41, 83, 125, 166].map((pts) => ({
    pts,
    time_base_num: 1,
    time_base_den: 1000,
  }));
  assert.ok(Math.abs(computeFrameMs(fakePackets) - 41.5) < 0.01);
  assert.ok(Math.abs(computeFrameMs([]) - 1000 / 24) < 0.001);
});

test('decodes VP9 alpha frames and converts cropped YUVA420P to transparent RGBA', async () => {
  const [codec, ctx, pkt, frame] = await lib.ff_init_decoder('libvpx-vp9', {
    codecpar: idleAnim.codecpar,
  });
  const frames = await lib.ff_decode_multi(
    ctx,
    pkt,
    frame,
    idleAnim.packets.slice(0, 8),
    { fin: false, copyoutFrame: 'video' },
  );
  await lib.ff_free_decoder(ctx, pkt, frame);

  assert.ok(frames.length > 0);
  assert.equal(frames[0].format, 33, 'expected AV_PIX_FMT_YUVA420P');
  assert.equal(frames[0].layout.length, 4, 'expected Y/U/V/A planes');

  const rgba = frameToRgba(frames[0], WEBM_CROP);
  assert.equal(rgba.length, WEBM_CROP.w * WEBM_CROP.h * 4);

  // 画布左上角位于角色外，必须透明；角色中心区域必须不透明
  assert.ok(rgba[3] <= 2, `corner alpha=${rgba[3]}`);
  let opaque = 0;
  for (let i = 3; i < rgba.length; i += 4) {
    if (rgba[i] > 200) opaque += 1;
  }
  assert.ok(opaque > 5000, `opaque pixels=${opaque}`);

  // 截掉底部 24px 后不透明像素的下边界不应超过画布高度
  let lastOpaqueRow = -1;
  for (let i = 3; i < rgba.length; i += 4) {
    if (rgba[i] > 32) lastOpaqueRow = Math.floor(i / 4 / WEBM_CROP.w);
  }
  assert.ok(lastOpaqueRow >= 0 && lastOpaqueRow < WEBM_CROP.h);
});

test('WebmPlayer advances frames, loops via ticks, and stops', async () => {
  const { canvas, state } = makeFakeCanvas();
  const errors = [];
  const player = new WebmPlayer({
    canvas,
    onError: (error) => errors.push(error),
    loader: async () => idleAnim,
  });

  await player.play('idle.webm');
  assert.equal(player.playing, true);

  const totalTicks = Math.ceil(idleAnim.packets.length * 1.2) + 5;
  const sums = new Set();
  for (let i = 0; i < totalTicks; i += 1) {
    const now = 10_000 + Math.round(i * idleAnim.frameMs);
    player.tick(now);
    await settle(1);
    player.tick(now + 1);
    const latest = state.draws[state.draws.length - 1];
    if (latest) {
      let sum = 0;
      for (let j = 0; j < latest.data.length; j += 4) sum += latest.data[j + 3];
      sums.add(sum);
    }
  }

  assert.deepEqual(errors, []);
  assert.ok(sums.size > 100, `frames drawn should vary, unique alpha sums=${sums.size}`);
  assert.ok(
    state.draws.length > idleAnim.packets.length,
    `should have looped, draws=${state.draws.length}`,
  );
  assert.equal(player.playing, true);

  player.stop();
  assert.equal(player.playing, false);
  assert.equal(state.clears, 1);

  const drawsAfterStop = state.draws.length;
  player.tick(1_000_000);
  await settle(2);
  assert.equal(state.draws.length, drawsAfterStop, 'ticks after stop must not draw');
});

test('WebmPlayer loop:false plays once and invokes onCycleEnd once', async () => {
  const { canvas, state } = makeFakeCanvas();
  const player = new WebmPlayer({
    canvas,
    loader: async () => idleAnim,
  });

  let cycles = 0;
  await player.play('idle.webm', {
    loop: false,
    onCycleEnd: () => {
      cycles += 1;
    },
  });

  const totalTicks = Math.ceil(idleAnim.packets.length * 1.3) + 10;
  for (let i = 0; i < totalTicks; i += 1) {
    const now = 10_000 + Math.round(i * idleAnim.frameMs);
    player.tick(now);
    await settle(1);
    player.tick(now + 1);
  }
  assert.equal(cycles, 1, 'onCycleEnd should fire exactly once');

  const drawsAfterFinish = state.draws.length;
  for (let i = 0; i < 20; i += 1) {
    player.tick(1_000_000 + i * 100);
    await settle(1);
  }
  assert.equal(cycles, 1, 'loop:false must not restart after finishing');
  assert.equal(state.draws.length, drawsAfterFinish, 'no frames should draw after finishing');
  player.stop();
});

test('WebmPlayer surfaces load failures and ignores superseded loads', async () => {
  const { canvas, state } = makeFakeCanvas();
  const failing = new WebmPlayer({
    canvas,
    loader: async () => {
      throw new Error('decode exploded');
    },
  });
  await assert.rejects(failing.play('broken.webm'), /decode exploded/);
  assert.equal(failing.playing, false);

  let resolveA;
  let resolveB;
  const switching = new WebmPlayer({
    canvas,
    loader: (url) =>
      url === 'a.webm'
        ? new Promise((resolve) => {
            resolveA = resolve;
          })
        : new Promise((resolve) => {
            resolveB = resolve;
          }),
  });
  const playA = switching.play('a.webm');
  const playB = switching.play('b.webm');
  resolveB(idleAnim);
  await playB;
  resolveA(idleAnim);
  await playA;
  assert.equal(switching.currentUrl, 'b.webm');

  switching.tick(20_000);
  await settle(20);
  switching.tick(20_001);
  assert.ok(state.draws.length >= 1, 'latest source should render after switching');
  switching.stop();
});
