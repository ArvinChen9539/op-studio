import test from 'node:test';
import assert from 'node:assert/strict';
import { gzipSync } from 'node:zlib';
import { createHash } from 'node:crypto';
import { loadRuntime } from '../web/asset-loader.js';

const home = 'https://studio.example.test';
const edge = 'https://cdn.example.test';
const archive = new Map();
function item(name, source) {
  const payload = gzipSync(source);
  const digest = createHash('sha256').update(payload).digest('hex');
  archive.set(digest, payload);
  return { name, digest, size: payload.length };
}
const starter = item('preview', 'starter');
const full = { ...item('fonts/NotoSansSC-VF.ttf', 'complete'), preview: starter };
const engine = item('editor.wasm', 'engine');
const runtime = [engine, full, item('ui.json', 'ui')];
const decode = (bytes) => new TextDecoder().decode(bytes);

function setup(t, request) {
  const seen = [];
  const cache = new Map();
  const api = {
    match: async (key) => cache.get(key)?.clone(),
    put: async (key, response) => cache.set(key, response.clone()),
  };
  const originals = new Map();
  for (const [key, value] of Object.entries({
    location: { href: home + '/studio/?source=community&work=PRIVATE' },
    caches: { open: async () => api },
    fetch: async (address, config) => {
      const url = new URL(address);
      assert.equal(config.referrerPolicy, 'no-referrer');
      assert.equal(config.credentials, 'omit');
      assert.equal(config.redirect, 'error');
      assert(!url.href.includes('PRIVATE'));
      const remote = url.origin === edge;
      if (remote) assert.equal(url.search, '');
      const digest = remote
        ? url.pathname.split('/').pop().split('.')[0]
        : url.searchParams.get('v');
      assert(archive.has(digest));
      seen.push({ remote, digest });
      return request({ remote, digest, payload: archive.get(digest) });
    },
  })) {
    originals.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, { value, writable: true, configurable: true });
  }
  t.after(() => {
    for (const [key, descriptor] of originals) {
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else delete globalThis[key];
    }
  });
  const load = () =>
    loadRuntime({
      cdn: edge,
      runtime,
      init: async (args) => assert.equal(decode(args.module_or_path), 'engine'),
      progress() {},
    });
  return { load, seen, cache };
}

test('first paint only needs the starter; late registration is shared and cached', async (t) => {
  const { load, seen, cache } = setup(t, ({ payload }) => new Response(payload));
  const page = await load();
  assert.equal(decode(page.assets[full.name]), 'starter');
  assert.equal(seen.length, 3);
  assert.equal(
    seen.some((v) => v.digest === full.digest),
    false,
  );
  let count = 0;
  const editor = {
    complete_cjk_font(data) {
      assert.equal(decode(data), 'complete');
      count++;
    },
  };
  await Promise.all([page.completeFont(editor), page.completeFont(editor)]);
  assert.equal(count, 1);
  assert.equal(cache.size, 4);
  const next = await load();
  assert.equal(decode(next.assets[full.name]), 'complete');
  await next.completeFont(editor);
  assert.equal(count, 1);
  assert.equal(seen.length, 4);
});

test('the cached digest is rechecked and same-size CDN corruption only retries that asset', async (t) => {
  const { load, seen, cache } = setup(t, ({ remote, digest, payload }) => {
    if (remote && digest === engine.digest) return new Response(new Uint8Array(payload.length));
    return new Response(payload);
  });
  cache.set(home + '/studio/web/cache/0', new Response(new Uint8Array(engine.size)));
  await load();
  assert.deepEqual(
    seen.filter((v) => !v.remote),
    [{ remote: false, digest: engine.digest }],
  );
});

test('falls back without persistent storage, including a missing preview font', async (t) => {
  const { load, seen } = setup(t, ({ remote, digest, payload }) => {
    if (remote || digest === starter.digest) return new Response(null, { status: 404 });
    return new Response(payload);
  });
  globalThis.caches = {
    open() {
      throw new Error('No storage');
    },
  };
  const page = await load();
  assert.equal(decode(page.assets[full.name]), 'complete');
  assert.equal(seen.filter((v) => !v.remote).length, 4);
});

test('rejects bad bytes from both hosts before initializing the editor', async (t) => {
  const { load } = setup(
    t,
    ({ payload, digest }) =>
      new Response(digest === engine.digest ? payload.subarray(0, 2) : payload),
  );
  await assert.rejects(load, /Unexpected asset length/);
});
