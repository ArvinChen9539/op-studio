// The browser never persists community downloads in the shared runtime cache.
// The grant stays between the edge and Hub. An origin retry goes through the
// same publication and author permission checks as a normal download.
const maxBytes = 32 * 1024 * 1024;
const hash = async (data) =>
  Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256', data)), (n) =>
    n.toString(16).padStart(2, '0'),
  ).join('');

class Refusal extends Error {}

async function receive(path, d, origin) {
  const control = new AbortController();
  let deadline;
  const reset = (ms) => {
    clearTimeout(deadline);
    deadline = setTimeout(() => control.abort(), ms);
  };
  try {
    reset(origin ? 45000 : 55000);
    const res = await fetch(path, {
      credentials: 'same-origin',
      referrerPolicy: 'no-referrer',
      cache: 'no-store',
      signal: control.signal,
      redirect: origin ? 'error' : 'follow',
      headers: origin ? { 'X-OP-Download-Delivery': 'origin' } : {},
    });
    if (res.status !== 200 || !res.body) {
      const message = `源稿下载失败（HTTP ${res.status}）`;
      if (res.status >= 400 && res.status < 500) throw new Refusal(message);
      throw new Error(message);
    }
    const reader = res.body.getReader();
    const bytes = new Uint8Array(d.bytes);
    let offset = 0;
    for (;;) {
      reset(20000);
      const { done, value } = await reader.read();
      if (done) break;
      if (offset + value.byteLength > bytes.byteLength) throw new Error('作品文件大小不匹配');
      bytes.set(value, offset);
      offset += value.byteLength;
    }
    clearTimeout(deadline);
    if (offset !== d.bytes || (await hash(bytes)) !== d.sha256)
      throw new Error('作品版本已更新，请刷新后重试');
    return new TextDecoder('utf-8', { fatal: true }).decode(bytes);
  } finally {
    clearTimeout(deadline);
    control.abort();
  }
}

export async function fetchCommunityCopy(workId) {
  if (!/^[A-Za-z0-9][A-Za-z0-9_-]{1,127}$/.test(workId)) throw new Refusal('作品地址无效');
  const path = '/api/v1/community/works/' + workId;
  const meta = await fetch(path, {
    credentials: 'same-origin',
    cache: 'no-store',
    redirect: 'error',
    signal: AbortSignal.timeout(20000),
  });
  if (!meta.ok) throw new Error(`无法读取社区作品（HTTP ${meta.status}）`);
  const work = await meta.json();
  const d = work.download;
  if (!d || (work.share_mode !== 'open_download' && work.share_mode !== 'official'))
    return { work };
  if (
    (work.work_id || work.id) !== workId ||
    (d.download_url || d.url) !== path + '/download' ||
    !Number.isSafeInteger(d.bytes) ||
    d.bytes < 1 ||
    d.bytes > maxBytes ||
    !/^[a-f0-9]{64}$/.test(d.sha256)
  )
    throw new Refusal('作品下载信息无效');
  try {
    return { work, documentJson: await receive(path + '/download', d, false) };
  } catch (err) {
    if (err instanceof Refusal || work.share_mode !== 'open_download') throw err;
    return { work, documentJson: await receive(path + '/download', d, true) };
  }
}

// Begin IO while the engine boots. Capture early failures so a slow runtime
// cannot turn a handled request error into an unhandled rejection.
export function prepareCommunityCopy(params) {
  const id = params.get('work');
  if (params.get('source') !== 'community' || !id || params.get('file')) return;
  return fetchCommunityCopy(id).catch((error) => ({ error }));
}
