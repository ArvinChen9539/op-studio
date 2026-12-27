import { createHash } from 'node:crypto';
import { mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { gzipSync } from 'node:zlib';
import { execFileSync } from 'node:child_process';

function checkedOrigin(key) {
  const value = process.env[key] || '';
  if (value) {
    const url = new URL(value);
    if (url.protocol !== 'https:' || url.origin !== value) {
      throw new Error(key + ' must be an HTTPS origin without a path.');
    }
  }
  return value;
}

const hash = (bytes) => createHash('sha256').update(bytes).digest('hex');
const describe = (name, bytes) => ({ name, size: bytes.length, digest: hash(bytes) });

// Only public runtime resources are eligible. Document URLs and handoff
// parameters never participate in building the manifest.
export function writeStudioManifest({ host, studioAssets, resources }) {
  const cdn = checkedOrigin('OP_STUDIO_ASSET_ORIGIN');
  const runtime = resources.map((name, i) =>
    describe(name, readFileSync(join(studioAssets, i + '.gz'))),
  );
  const preview = process.env.OP_STUDIO_PREVIEW_FONT;
  if (preview) {
    const bytes = gzipSync(readFileSync(preview), { level: 9 });
    const index = resources.indexOf('fonts/NotoSansSC-VF.ttf');
    if (index < 0 || bytes.length >= runtime[index].size) {
      throw new Error('Expected a smaller Noto Sans SC preview font');
    }
    writeFileSync(join(studioAssets, 'preview.gz'), bytes);
    runtime[index].preview = describe('preview', bytes);
  }
  writeFileSync(
    join(host, 'studio-manifest.js'),
    'export const runtime = ' +
      JSON.stringify(runtime) +
      ';\n' +
      'export const cdn = ' +
      JSON.stringify(cdn) +
      ';\n',
  );
  return runtime;
}

export function studioHtml(html, code, css) {
  const origin = checkedOrigin('OP_STUDIO_ASSET_ORIGIN');
  if (origin) {
    html = html.replace(
      '<head>',
      '<head>\n    <link rel="preconnect" href="' + origin + '" crossorigin="anonymous" />',
    );
  }
  return html
    .replace('./web/studio.js"', './web/studio.js?v=' + hash(code).slice(0, 16) + '"')
    .replace('./web/studio.css"', './web/studio.css?v=' + hash(css).slice(0, 16) + '"');
}

// Build a fresh archive in a temporary directory so that files left by an
// earlier build, credentials and source maps can never enter the upload.
export function writeStudioPages({ out, studioAssets, runtime, notice }) {
  const origin = checkedOrigin('OP_STUDIO_SITE_ORIGIN');
  if (!origin) return;
  if (!checkedOrigin('OP_STUDIO_ASSET_ORIGIN')) {
    throw new Error('Set OP_STUDIO_ASSET_ORIGIN when building a Pages archive.');
  }
  const tmp = mkdtempSync(join(out, '.studio-pages-'));
  const path = 'studio/web/assets';
  const name = 'op-studio-web-assets.zip';
  try {
    mkdirSync(join(tmp, path), { recursive: true });
    const files = new Set(['_headers', '404.html', 'index.html', 'NOTICE.txt']);
    function include(asset, index) {
      const data = readFileSync(join(studioAssets, index + '.gz'));
      if (hash(data) !== asset.digest || data.length !== asset.size) {
        throw new Error('Asset changed after bundling: ' + asset.name);
      }
      const file = path + '/' + asset.digest + '.bin';
      writeFileSync(join(tmp, file), data);
      files.add(file);
    }
    for (const [index, asset] of runtime.entries()) {
      include(asset, index);
      if (asset.preview) include(asset.preview, 'preview');
    }
    writeFileSync(join(tmp, 'NOTICE.txt'), notice);
    writeFileSync(join(tmp, '404.html'), '<!doctype html><title>404</title>Not found\n');
    writeFileSync(
      join(tmp, 'index.html'),
      '<!doctype html><meta name="robots" content="noindex"><title>OP Studio Web assets</title><p>OP Studio Web · <a href="/NOTICE.txt">Licenses</a></p>\n',
    );
    writeFileSync(
      join(tmp, '_headers'),
      `/${path}/*
  Access-Control-Allow-Origin: ${origin}
  Timing-Allow-Origin: ${origin}
  Cross-Origin-Resource-Policy: cross-origin
  Cache-Control: public, max-age=31536000, immutable, no-transform
  Content-Type: application/octet-stream
  X-Content-Type-Options: nosniff
  Referrer-Policy: no-referrer
/NOTICE.txt
  X-Content-Type-Options: nosniff
`,
    );
    execFileSync('zip', ['-q', '-X', '-0', name, ...files], { cwd: tmp });
    renameSync(join(tmp, name), join(out, name));
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
}
