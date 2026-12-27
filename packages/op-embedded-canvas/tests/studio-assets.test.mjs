import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { gzipSync } from 'node:zlib';
import { studioHtml, writeStudioManifest, writeStudioPages } from '../studio-assets.mjs';

const ASSET = 'OP_STUDIO_ASSET_ORIGIN';
const SITE = 'OP_STUDIO_SITE_ORIGIN';
const PREVIEW = 'OP_STUDIO_PREVIEW_FONT';
const html = '<head><link href="./web/studio.css"><script src="./web/studio.js"></script></head>';

function setup(t) {
  const dir = mkdtempSync(join(tmpdir(), 'studio-assets-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  for (const key of [ASSET, SITE, PREVIEW]) {
    const original = process.env[key];
    delete process.env[key];
    t.after(() => {
      if (original === undefined) delete process.env[key];
      else process.env[key] = original;
    });
  }
  writeFileSync(join(dir, '0.gz'), gzipSync('wasm'));
  writeFileSync(join(dir, '1.gz'), gzipSync('longer complete font data'));
  writeFileSync(join(dir, 'starter.ttf'), 'a');
  const generate = () =>
    writeStudioManifest({
      host: dir,
      studioAssets: dir,
      resources: ['editor.wasm', 'fonts/NotoSansSC-VF.ttf'],
    });
  const pack = (runtime) =>
    writeStudioPages({ out: dir, studioAssets: dir, runtime, notice: 'license' });
  return { dir, generate, pack, archive: join(dir, 'op-studio-web-assets.zip') };
}

test('default build is self-hosted and script URLs track their content', (t) => {
  const { generate, pack, archive } = setup(t);
  const runtime = generate();
  assert.equal(runtime[1].preview, undefined);
  pack(runtime);
  assert.equal(existsSync(archive), false);
  const first = studioHtml(html, 'script one', 'styles');
  assert.doesNotMatch(first, /preconnect/);
  assert.match(first, /studio\.js\?v=[a-f0-9]{16}/);
  assert.notEqual(first, studioHtml(html, 'script two', 'styles'));
});

test('Pages archive is restricted to the manifest and immutable public metadata', (t) => {
  const { dir, generate, pack, archive } = setup(t);
  process.env[ASSET] = 'https://cdn.example.test';
  process.env[SITE] = 'https://studio.example.test';
  process.env[PREVIEW] = join(dir, 'starter.ttf');
  writeFileSync(join(dir, 'user.op'), 'private');
  writeFileSync(join(dir, '99.gz'), 'stale');
  const runtime = generate();
  pack(runtime);
  const entries = execFileSync('unzip', ['-Z1', archive], { encoding: 'utf8' }).trim().split('\n');
  const expected = [runtime[0], runtime[1], runtime[1].preview].map(
    (asset) => 'studio/web/assets/' + asset.digest + '.bin',
  );
  assert.deepEqual(
    entries.sort(),
    ['404.html', 'NOTICE.txt', '_headers', 'index.html', ...expected].sort(),
  );
  assert.deepEqual(
    execFileSync('unzip', ['-p', archive, expected[0]]),
    readFileSync(join(dir, '0.gz')),
  );
  const headers = execFileSync('unzip', ['-p', archive, '_headers'], { encoding: 'utf8' });
  assert.ok(headers.includes('Access-Control-Allow-Origin: ' + process.env[SITE]));
  assert.match(headers, /immutable/);
  assert.ok(studioHtml(html, 'js', 'css').includes('href="https://cdn.example.test" crossorigin'));
  delete process.env[PREVIEW];
  pack(generate());
  assert(!execFileSync('unzip', ['-Z1', archive], { encoding: 'utf8' }).includes(expected[2]));
  writeFileSync(join(dir, '1.gz'), 'modified');
  assert.throws(() => pack(runtime), /changed after bundling/);
});

test('a path, credentials, query or insecure scheme is not an asset origin', (t) => {
  const { generate, pack } = setup(t);
  for (const value of [
    'https://cdn.example.test/p',
    'http://cdn.example.test',
    'https://user@cdn.example.test',
    'https://cdn.example.test?q=1',
  ]) {
    process.env[ASSET] = value;
    assert.throws(generate, /HTTPS origin/);
    assert.throws(() => studioHtml(html, 'js', 'css'), /HTTPS origin/);
  }
  delete process.env[ASSET];
  process.env[SITE] = 'https://studio.example.test';
  assert.throws(() => pack(generate()), /OP_STUDIO_ASSET_ORIGIN/);
});
