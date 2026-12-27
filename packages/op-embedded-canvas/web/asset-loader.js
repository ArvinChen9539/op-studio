// No document, preview, authentication or user response ever goes through this
// loader. The build manifest is its only source of names and digests.
const CACHE = 'op-studio-web-runtime-v1';
const CDN_IDLE_MS = 6500;
const ORIGIN_IDLE_MS = 30000;
const CJK = 'fonts/NotoSansSC-VF.ttf';

const toHex = (bytes) => Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');

async function verify(bytes, item) {
  if (bytes.byteLength !== item.size) throw new Error('Unexpected asset length');
  const digest = await crypto.subtle.digest('SHA-256', bytes);
  if (toHex(new Uint8Array(digest)) !== item.digest) throw new Error('Unexpected asset digest');
  return bytes;
}

async function requestBytes(url, item, idleMs, priority) {
  const control = new AbortController();
  let timer;
  function reset() {
    clearTimeout(timer);
    timer = setTimeout(() => control.abort(), idleMs);
  }
  try {
    reset();
    const response = await fetch(url, {
      signal: control.signal,
      credentials: 'omit',
      referrerPolicy: 'no-referrer',
      redirect: 'error',
      priority,
    });
    if (!response.ok || !response.body) throw new Error('Asset HTTP ' + response.status);
    const reader = response.body.getReader();
    const bytes = new Uint8Array(item.size);
    let offset = 0;
    for (;;) {
      const { value, done } = await reader.read();
      if (done) break;
      if (value.length === 0) continue;
      reset();
      if (offset + value.length > item.size) {
        control.abort();
        throw new Error('Oversize asset');
      }
      bytes.set(value, offset);
      offset += value.length;
    }
    return await verify(bytes.subarray(0, offset), item);
  } finally {
    clearTimeout(timer);
  }
}

async function cached(cache, key, item) {
  try {
    const hit = await cache?.match(key);
    if (hit) return await verify(new Uint8Array(await hit.arrayBuffer()), item);
  } catch {
    // Corrupt data, disabled storage and exhausted quotas are cache misses.
  }
  return undefined;
}

async function expand(data) {
  const stream = new Blob([data]).stream().pipeThrough(new DecompressionStream('gzip'));
  return new Uint8Array(await new Response(stream).arrayBuffer());
}

export async function loadRuntime({ runtime, cdn, init, progress }) {
  let cache;
  try {
    cache = await globalThis.caches?.open(CACHE);
  } catch {
    /* private browsing */
  }
  const localURL = (path, item) =>
    new URL('./web/assets/' + path + '.gz?v=' + item.digest, location.href).href;
  const cacheKey = (path) => new URL('./web/cache/' + path, location.href).href;
  async function load(item, path, priority) {
    const key = cacheKey(path);
    const hit = await cached(cache, key, item);
    if (hit) return expand(hit);
    let bytes;
    if (cdn) {
      try {
        bytes = await requestBytes(
          cdn + '/studio/web/assets/' + item.digest + '.bin',
          item,
          CDN_IDLE_MS,
          priority,
        );
      } catch {
        // Retry only this resource through the same-origin server.
      }
    }
    bytes ??= await requestBytes(localURL(path, item), item, ORIGIN_IDLE_MS, priority);
    const data = await expand(bytes);
    // Each fixed asset has a single cache slot; the digest is checked on every
    // read. Changing versions cannot mix engine code with a stale binary.
    if (cache) void cache.put(key, new Response(bytes)).catch(() => {});
    return data;
  }

  const assets = {};
  let completed = 0;
  let deferred;
  progress(completed, runtime.length);
  await Promise.all(
    runtime.map(async (item, index) => {
      if (item.name === 'editor.wasm') {
        await init({ module_or_path: await load(item, index, 'high') });
      } else if (item.name === CJK && item.preview) {
        const full = await cached(cache, cacheKey(index), item);
        if (full) {
          assets[item.name] = await expand(full);
        } else {
          try {
            assets[item.name] = await load(item.preview, 'preview', 'high');
            deferred = () => load(item, index, 'low');
          } catch {
            assets[item.name] = await load(item, index, 'high');
          }
        }
      } else {
        assets[item.name] = await load(item, index, 'auto');
      }
      progress(++completed, runtime.length);
    }),
  );

  let loading;
  return {
    assets,
    async completeFont(editor) {
      if (!deferred) return;
      loading ??= deferred()
        .then((bytes) => editor.complete_cjk_font(bytes))
        .then(() => {
          deferred = undefined;
        })
        .catch((error) => {
          loading = undefined;
          throw error;
        });
      return loading;
    },
  };
}

// Keep downloads independent of the document. Late font registration only
// invalidates layout: it does not re-open or write the user's working copy.
export function finishFont(loader, editor, notify) {
  const complete = () =>
    loader
      .completeFont(editor)
      .then(() => {
        document.body.dataset.fonts = 'ready';
      })
      .catch(() => {
        document.body.dataset.fonts = 'pending';
        window.addEventListener('online', complete, { once: true });
        notify('完整中文字体尚未载入，已保留当前编辑内容。');
      });
  void complete();
}
