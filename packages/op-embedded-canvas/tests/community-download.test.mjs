import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { prepareCommunityCopy, fetchCommunityCopy } from '../web/community-download.js';

const id = 'wrk_' + '5'.repeat(32),
  base = '/api/v1/community/works/' + id;
const text = '{"pages":[{"title":"小红书"}]}';
const detail = {
  work_id: id,
  share_mode: 'open_download',
  download: {
    download_url: base + '/download',
    bytes: Buffer.byteLength(text),
    sha256: createHash('sha256').update(text).digest('hex'),
  },
};
function mock(t, meta = detail, send = () => new Response(text)) {
  const old = globalThis.fetch,
    requests = [];
  t.after(() => {
    globalThis.fetch = old;
  });
  globalThis.fetch = async (path, opts) => {
    requests.push([path, opts]);
    assert.equal(opts.cache, 'no-store');
    if (path === base) return Response.json(meta);
    assert.equal(path, base + '/download');
    return send(opts);
  };
  return requests;
}
test('starts the authorized file concurrently with runtime initialization and verifies multibyte content', async (t) => {
  const calls = mock(t);
  const pending = prepareCommunityCopy(new URLSearchParams({ source: 'community', work: id }));
  assert.equal(calls.length, 1);
  const result = await pending;
  assert.equal(result.documentJson, text);
  assert.equal(calls.length, 2);
  assert.equal(calls[1][1].referrerPolicy, 'no-referrer');
});
test('skips official static handoffs, empty documents and view-only works', async (t) => {
  const calls = mock(t, { ...detail, share_mode: 'showcase_only' });
  for (const params of [
    { new: '1' },
    { work: id },
    { source: 'community', work: id, file: '/community-templates/files/example.op' },
  ]) {
    assert.equal(prepareCommunityCopy(new URLSearchParams(params)), undefined);
  }
  assert.equal((await fetchCommunityCopy(id)).documentJson, undefined);
  assert.equal(calls.length, 1);
});
test('network, server and integrity errors can retry once through authorized origin', async (t) => {
  for (const send of [
    () => {
      throw new TypeError('offline');
    },
    () => new Response(null, { status: 502 }),
    () => new Response(text.replace('书', '猫')),
    () => new Response(text + '!'),
  ]) {
    const calls = mock(t, detail, (opts) =>
      opts.headers['X-OP-Download-Delivery'] === 'origin' ? new Response(text) : send(),
    );
    assert.equal((await fetchCommunityCopy(id)).documentJson, text);
    assert.equal(calls.length, 3);
    assert.equal(calls[2][1].redirect, 'error');
  }
});
test('no retry after refusal, no unsigned external URL or stale/corrupt copy', async (t) => {
  const calls = mock(t, detail, () => new Response(null, { status: 404 }));
  await assert.rejects(fetchCommunityCopy(id), /404/);
  assert.equal(calls.length, 2);
  const wrong = mock(t, {
    ...detail,
    download: { ...detail.download, download_url: 'https://other.example.test/api' },
  });
  await assert.rejects(fetchCommunityCopy(id), /下载信息/);
  assert.equal(wrong.length, 1);
  const stale = mock(t, detail, () => new Response('bad'));
  await assert.rejects(fetchCommunityCopy(id), /更新/);
  assert.equal(stale.length, 3);
});
