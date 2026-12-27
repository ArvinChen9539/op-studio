const ALLOWED_HANDOFF_ORIGINS = new Set([
  'https://finiyang.com',
  'https://www.finiyang.com',
  'https://op.zseven.tech',
  'https://op.zseven.cn',
]);

const el = (id) => document.getElementById(id);

function isAllowedHandoffOrigin(origin) {
  if (!origin) return false;
  if (origin === location.origin) return true;
  if (ALLOWED_HANDOFF_ORIGINS.has(origin)) return true;
  return /^http:\/\/(127\.0\.0\.1|localhost)(:\d+)?$/.test(origin);
}

export async function loadCommunityCopy(workId, boardName, params, openCopyDocument) {
  const staticFile = params.get('file') || '';
  if (
    staticFile &&
    staticFile.startsWith('/community-templates/files/') &&
    staticFile.endsWith('.op')
  ) {
    const title = params.get('title') || workId;
    const authorName = params.get('author') || 'OP Studio';
    const licenseId = params.get('license') || 'CC0-1.0';
    el('phase').textContent = `正在加载官方模板「${title}」并创建独立副本…`;
    const opRes = await fetch(staticFile, { credentials: 'same-origin' });
    if (!opRes.ok) {
      throw new Error(`模板源稿下载失败（HTTP ${opRes.status}）`);
    }
    const documentJson = await opRes.text();
    const workUrl = `${location.origin}/community/w/${encodeURIComponent(workId)}`;
    await openCopyDocument({
      name: `${title}（副本）`,
      documentJson,
      requestedBoardName: boardName || '',
      source: {
        kind: 'community',
        workId,
        workUrl,
        originalTitle: title,
        authorName,
        licenseId,
        licenseUri: '',
        attributionText: `「${title}」by ${authorName} (${workUrl}) · ${licenseId}`,
      },
      autoSave: true,
    });
    return true;
  }

  el('phase').textContent = '正在校验社区作品许可并加载独立副本…';
  const metaRes = await fetch(`/api/v1/community/works/${encodeURIComponent(workId)}`, {
    credentials: 'same-origin',
  });
  if (!metaRes.ok) {
    throw new Error(`无法读取社区作品（HTTP ${metaRes.status}）`);
  }
  const work = await metaRes.json();
  const downloadUrl = work.download?.download_url || work.download?.url || '';

  // Strict Redline #1: View-only works cannot be opened for editing or download.
  if (work.share_mode === 'showcase_only' || !downloadUrl) {
    const backHref = `/community/w/${encodeURIComponent(workId)}`;
    el('boot-progress').hidden = true;
    el('phase').textContent =
      '该社区作品为仅供观赏（View Only），源稿由作者保留，不开放 Web 编辑或下载。';
    el('boot-back-link').href = backHref;
    el('boot-actions').hidden = false;
    document.body.dataset.editor = 'view-only-blocked';
    return false;
  }

  el('phase').textContent = `正在下载「${work.title}」源稿并创建独立副本…`;
  const opRes = await fetch(downloadUrl, { credentials: 'same-origin' });
  if (!opRes.ok) {
    throw new Error(`源稿下载失败（HTTP ${opRes.status}）`);
  }
  const documentJson = await opRes.text();
  const authorName = work.author?.display_name || work.author?.handle || 'Community Author';
  const licenseId = work.license?.id || '';
  const licenseUri = work.license?.uri || '';
  const workUrl = `${location.origin}/community/w/${encodeURIComponent(work.id || work.work_id || workId)}`;
  const attributionText = licenseId
    ? `「${work.title}」by ${authorName} (${workUrl}) · ${licenseId}${licenseUri ? ` (${licenseUri})` : ''}`
    : `「${work.title}」by ${authorName} (${workUrl})`;

  await openCopyDocument({
    name: `${work.title}（副本）`,
    documentJson,
    requestedBoardName: boardName || '',
    source: {
      kind: 'community',
      workId: work.id || work.work_id || workId,
      workUrl,
      originalTitle: work.title,
      authorName,
      licenseId,
      licenseUri,
      attributionText,
    },
    autoSave: true,
  });
  return true;
}

export function waitForExternalHandoff() {
  return new Promise((resolve, reject) => {
    const ping = () => {
      if (window.opener && !window.opener.closed) {
        window.opener.postMessage({ type: 'op-studio/handoff-ready', version: 1 }, '*');
      }
    };
    const heartbeat = setInterval(ping, 350);
    const timeout = setTimeout(() => {
      clearInterval(heartbeat);
      window.removeEventListener('message', onMessage);
      reject(new Error('等待练习页传入副本超时，请返回原页重试或直接下载 .op 文件。'));
    }, 25000);

    function onMessage(event) {
      if (!isAllowedHandoffOrigin(event.origin)) return;
      const data = event.data;
      if (!data || data.type !== 'op-studio/open-copy') return;
      clearInterval(heartbeat);
      clearTimeout(timeout);
      window.removeEventListener('message', onMessage);
      resolve({ event, payload: data });
    }

    window.addEventListener('message', onMessage);
    ping();
  });
}
