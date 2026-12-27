// OP Studio Web Host — reuses the canonical PortableCanvas WASM engine
// for community copy editing, Design series handoff, local IndexedDB copies,
// artboard focus by name, image/text editing, and PNG/SVG/.op export.

import init, { mount_portable } from './op_host_web.js';
import { icon } from './catalog.js';
import { cdn, runtime } from './studio-manifest.js';
import { loadRuntime, finishFont } from './asset-loader.js';
import { prepareCommunityCopy } from './community-download.js';
import { loadCommunityCopy, waitForExternalHandoff } from './studio-sources.js';
import {
  collectEditableLayers,
  createBlankCopyDocument,
  findBoardInDoc,
  listBoards,
  replaceLayerImageInDoc,
  updateLayerTextInDoc,
} from './board-tools.js';
import { createCopyId, deleteCopy, getCopy, listCopies, putCopy } from './copy-store.js';
import {
  exportBoardSvg,
  rasterizeSvgToPngBlob,
  sanitizeDownloadName,
  triggerBlobDownload,
} from './web-export.js';

const MAX_OP_BYTES = 32 * 1024 * 1024;
const el = (id) => document.getElementById(id);

let editor = null;
let activeCopy = null;
let focusedBoard = null;
let baselineRevision = '';
let noticeTimer = null;
let pendingImageTarget = null;

function showNotice(message) {
  clearTimeout(noticeTimer);
  const box = el('notice');
  box.textContent = String(message);
  box.hidden = false;
  noticeTimer = setTimeout(() => {
    box.hidden = true;
  }, 4500);
}

function readStatus() {
  return JSON.parse(editor.status());
}

function revisionKey() {
  const s = readStatus();
  return `${s.generation}/${s.revision}`;
}

function updateHeaderState() {
  if (!editor) return;
  const dirty = Boolean(baselineRevision && revisionKey() !== baselineRevision);
  const badge = el('copy-state');
  badge.dataset.dirty = String(dirty);
  badge.textContent = dirty ? '有未保存修改' : activeCopy?.saved ? '本地副本 · 已保存' : '独立副本';
}

function parseDocOrThrow(json) {
  if (typeof json !== 'string' || new Blob([json]).size > MAX_OP_BYTES) {
    throw new Error('仅支持 32 MB 以内的 .op 文档');
  }
  const doc = JSON.parse(json);
  if (!doc || (!Array.isArray(doc.children) && !Array.isArray(doc.pages))) {
    throw new Error('文档缺少有效的 OP Studio 画板或图层');
  }
  return doc;
}

function renderSourceBanner(source) {
  const banner = el('source-banner');
  const tag = el('source-tag');
  const text = el('source-text');
  const originLink = el('source-origin-link');
  const copyAttrBtn = el('btn-copy-attribution');

  if (!source || source.kind === 'blank') {
    banner.hidden = true;
    return;
  }

  banner.hidden = false;
  if (source.kind === 'community') {
    tag.textContent = '社区独立副本';
    const parts = [source.originalTitle || '社区作品'];
    if (source.authorName) parts.push(`作者 ${source.authorName}`);
    if (source.licenseId) parts.push(source.licenseId);
    parts.push('本地副本不覆盖原稿，也不会自动上传');
    text.textContent = parts.join(' · ');
    if (source.workUrl) {
      originLink.href = source.workUrl;
      originLink.textContent = '查看社区原稿';
      originLink.hidden = false;
    } else {
      originLink.hidden = true;
    }
    copyAttrBtn.hidden = !source.attributionText;
  } else if (source.kind === 'design-exercise') {
    tag.textContent = '平面志练习副本';
    text.textContent = source.summary || '保留当前试排修改，其余对比画板维持原稿 · 本地独立副本';
    if (source.exerciseUrl) {
      originLink.href = source.exerciseUrl;
      originLink.textContent = '返回平面志练习';
      originLink.hidden = false;
    } else {
      originLink.hidden = true;
    }
    copyAttrBtn.hidden = true;
  } else {
    tag.textContent = '本地独立副本';
    text.textContent = source.summary || '本地打开的 .op 文件副本';
    originLink.hidden = true;
    copyAttrBtn.hidden = true;
  }
}

function syncBoardSelector(doc, selectedId) {
  const select = el('board-select');
  const boards = listBoards(doc);
  select.replaceChildren();
  for (const board of boards) {
    const opt = document.createElement('option');
    opt.value = `${board.pageIndex}:${board.id}`;
    opt.textContent = board.name;
    opt.dataset.boardId = board.id;
    opt.dataset.boardName = board.name;
    opt.dataset.pageIndex = String(board.pageIndex);
    if (selectedId && board.id === selectedId) {
      opt.selected = true;
    }
    select.append(opt);
  }
  select.disabled = boards.length === 0;
  return boards;
}

function renderQuickEditDrawer() {
  if (!editor || el('quick-drawer').hidden) return;
  const snapshotJson = editor.snapshot();
  const doc = JSON.parse(snapshotJson);
  const boards = listBoards(doc);
  const target =
    (focusedBoard && findBoardInDoc(doc, focusedBoard.id)) ||
    (boards[0] && findBoardInDoc(doc, boards[0].id));
  const boardNode = target?.node;
  el('drawer-board-name').textContent = boardNode
    ? `当前聚焦：${boardNode.name || boardNode.id}`
    : '当前页面没有画板';

  const imgContainer = el('image-layers-list');
  const txtContainer = el('text-layers-list');
  imgContainer.replaceChildren();
  txtContainer.replaceChildren();

  if (!boardNode) return;
  const { images, texts } = collectEditableLayers(boardNode, doc.images || {});

  if (images.length === 0) {
    const empty = document.createElement('p');
    empty.className = 'ws-muted';
    empty.textContent = '当前画板没有可替换的图片图层。';
    imgContainer.append(empty);
  } else {
    for (const img of images) {
      const card = document.createElement('div');
      card.className = 'ws-layer-card';
      card.dataset.layerId = img.id;

      const head = document.createElement('div');
      head.className = 'ws-layer-head';
      const label = document.createElement('span');
      label.textContent = img.name;
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.textContent = '替换图片';
      btn.dataset.action = 'replace-image';
      btn.dataset.layerId = img.id;
      btn.onclick = () => {
        pendingImageTarget = { nodeId: img.id, fillIndex: img.fillIndex ?? null };
        el('replace-image-input').click();
      };
      head.append(label, btn);
      card.append(head);

      if (img.previewUrl) {
        const preview = document.createElement('img');
        preview.className = 'ws-layer-thumb';
        preview.alt = img.name;
        preview.src = img.previewUrl;
        card.append(preview);
      }
      imgContainer.append(card);
    }
  }

  if (texts.length === 0) {
    const empty = document.createElement('p');
    empty.className = 'ws-muted';
    empty.textContent = '当前画板没有文字图层。';
    txtContainer.append(empty);
  } else {
    for (const item of texts) {
      const card = document.createElement('div');
      card.className = 'ws-layer-card';
      card.dataset.layerId = item.id;

      const head = document.createElement('div');
      head.className = 'ws-layer-head';
      const label = document.createElement('span');
      label.textContent = item.name;
      head.append(label);

      const textarea = document.createElement('textarea');
      textarea.value = item.content;
      textarea.setAttribute('aria-label', `${item.name} 文字内容`);
      textarea.dataset.textLayerId = item.id;

      const row = document.createElement('div');
      row.className = 'ws-layer-row';
      const sizeLabel = document.createElement('label');
      sizeLabel.textContent = '字号';
      const sizeInput = document.createElement('input');
      sizeInput.type = 'number';
      sizeInput.min = '8';
      sizeInput.max = '600';
      sizeInput.value = String(item.fontSize);
      sizeInput.setAttribute('aria-label', `${item.name} 字号`);
      sizeLabel.append(sizeInput);

      const applyBtn = document.createElement('button');
      applyBtn.type = 'button';
      applyBtn.textContent = '应用修改';
      applyBtn.dataset.action = 'apply-text';
      applyBtn.dataset.layerId = item.id;
      applyBtn.onclick = () => {
        commitTextEdit(item.id, textarea.value, Number(sizeInput.value));
      };

      row.append(sizeLabel, applyBtn);
      card.append(head, textarea, row);
      txtContainer.append(card);
    }
  }
}

function focusBoardByNameOrDefault(doc, requestedBoardName) {
  const boards = listBoards(doc);
  if (requestedBoardName) {
    try {
      const hit = JSON.parse(editor.select_board_by_name(requestedBoardName));
      focusedBoard = hit;
      syncBoardSelector(doc, hit.id);
      return { matched: true, board: hit };
    } catch {
      // Fall through to first board if requested name is missing.
    }
  }
  if (boards.length > 0) {
    const first = boards[0];
    editor.select_node_and_fit(first.pageIndex, first.id);
    focusedBoard = { id: first.id, name: first.name, pageIndex: first.pageIndex };
    syncBoardSelector(doc, first.id);
    return { matched: !requestedBoardName, board: focusedBoard };
  }
  focusedBoard = null;
  syncBoardSelector(doc, null);
  return { matched: false, board: null };
}

async function openCopyDocument({
  id,
  name,
  documentJson,
  requestedBoardName,
  source,
  autoSave = false,
  alreadySaved = false,
}) {
  const doc = parseDocOrThrow(documentJson);
  editor.open(documentJson);
  editor.dismiss_missing_fonts?.();
  const { matched, board } = focusBoardByNameOrDefault(doc, requestedBoardName);

  activeCopy = {
    id: id || createCopyId(),
    name: name || doc.name || '未命名副本',
    activeBoardName: board?.name || requestedBoardName || '',
    source: source || { kind: 'blank' },
    saved: alreadySaved,
  };

  el('copy-title').textContent = activeCopy.name;
  document.title = `${activeCopy.name} · OP Studio Web`;
  renderSourceBanner(activeCopy.source);
  baselineRevision = revisionKey();

  if (autoSave) {
    await saveCurrentCopy({ silent: true });
  } else {
    updateHeaderState();
  }

  renderQuickEditDrawer();
  document.body.dataset.copyId = activeCopy.id;
  document.body.dataset.focusedBoard = focusedBoard?.name || '';
  document.body.dataset.focusedBoardId = focusedBoard?.id || '';

  if (requestedBoardName && !matched) {
    showNotice(`未找到画板「${requestedBoardName}」，已定位到首个画板。`);
  }
  return { copyId: activeCopy.id, focusedBoard };
}

async function saveCurrentCopy({ silent = false } = {}) {
  if (!editor || !activeCopy) return null;
  const documentJson = editor.snapshot();
  const saved = await putCopy({
    id: activeCopy.id,
    name: activeCopy.name,
    documentJson,
    activeBoardName: focusedBoard?.name || activeCopy.activeBoardName || '',
    source: activeCopy.source,
  });
  activeCopy.id = saved.id;
  activeCopy.saved = true;
  activeCopy.activeBoardName = saved.activeBoardName;
  baselineRevision = revisionKey();
  updateHeaderState();

  const nextUrl = new URL(location.href);
  nextUrl.search = `?copy=${encodeURIComponent(saved.id)}`;
  history.replaceState(null, '', nextUrl.pathname + nextUrl.search);

  if (!silent) {
    showNotice(`已保存本地独立副本「${activeCopy.name}」`);
  }
  return saved;
}

function commitDocMutation(mutateFn, successMessage) {
  const currentJson = editor.snapshot();
  const doc = JSON.parse(currentJson);
  const result = mutateFn(doc);
  const nextJson = JSON.stringify(doc);
  if (new Blob([nextJson]).size > MAX_OP_BYTES) {
    throw new Error('修改后的文档超过 32 MB 上限');
  }
  editor.apply_shared(nextJson);
  editor.dismiss_missing_fonts?.();
  if (focusedBoard) {
    editor.select_node_and_fit(focusedBoard.pageIndex, focusedBoard.id);
  }
  updateHeaderState();
  renderQuickEditDrawer();
  if (successMessage) showNotice(successMessage);
  return result;
}

function commitTextEdit(nodeId, content, fontSize) {
  try {
    const res = commitDocMutation(
      (doc) => updateLayerTextInDoc(doc, nodeId, { content, fontSize }),
      '已更新文字并同步到画布',
    );
    return res;
  } catch (e) {
    showNotice(`更新文字失败 · ${e.message}`);
    return null;
  }
}

async function handleImageFilePicked(file) {
  if (!file || !pendingImageTarget) return;
  const target = pendingImageTarget;
  pendingImageTarget = null;
  try {
    const dataUrl = await new Promise((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve(String(reader.result || ''));
      reader.onerror = () => reject(new Error('无法读取所选图片'));
      reader.readAsDataURL(file);
    });
    const res = commitDocMutation(
      (doc) => replaceLayerImageInDoc(doc, target.nodeId, dataUrl, target.fillIndex),
      `已替换图片图层「${file.name}」`,
    );
    return res;
  } catch (e) {
    showNotice(`换图失败 · ${e.message}`);
    return null;
  }
}

async function renderCopiesDialog() {
  const listEl = el('copies-list');
  const copies = await listCopies();
  listEl.replaceChildren();
  if (copies.length === 0) {
    const empty = document.createElement('p');
    empty.className = 'ws-muted';
    empty.textContent = '还没有保存的本地副本。点击右上角「保存副本」即可保存当前设计。';
    listEl.append(empty);
    return;
  }

  for (const item of copies) {
    const row = document.createElement('div');
    row.className = 'ws-copy-item';
    row.dataset.copyId = item.id;
    row.dataset.active = String(activeCopy?.id === item.id);

    const info = document.createElement('div');
    info.className = 'ws-copy-info';
    const title = document.createElement('strong');
    title.textContent = item.name || '未命名副本';
    const meta = document.createElement('small');
    const updated = item.updatedAt ? new Date(item.updatedAt).toLocaleString('zh-CN') : '';
    meta.textContent = [item.activeBoardName ? `画板：${item.activeBoardName}` : '', updated]
      .filter(Boolean)
      .join(' · ');
    info.append(title, meta);

    const btns = document.createElement('div');
    btns.className = 'ws-copy-btns';

    const openBtn = document.createElement('button');
    openBtn.type = 'button';
    openBtn.textContent = '打开';
    openBtn.onclick = async () => {
      try {
        const full = await getCopy(item.id);
        if (!full) return showNotice('该副本已不存在');
        await openCopyDocument({
          id: full.id,
          name: full.name,
          documentJson: full.documentJson,
          requestedBoardName: full.activeBoardName,
          source: full.source,
          alreadySaved: true,
        });
        const nextUrl = new URL(location.href);
        nextUrl.search = `?copy=${encodeURIComponent(full.id)}`;
        history.replaceState(null, '', nextUrl.pathname + nextUrl.search);
        el('copies-dialog').close();
        showNotice(`已重新打开副本「${full.name}」`);
      } catch (e) {
        showNotice(`打开副本失败 · ${e.message}`);
      }
    };

    const delBtn = document.createElement('button');
    delBtn.type = 'button';
    delBtn.textContent = '删除';
    delBtn.onclick = async () => {
      await deleteCopy(item.id);
      await renderCopiesDialog();
      showNotice(`已删除本地副本「${item.name}」`);
    };

    btns.append(openBtn, delBtn);
    row.append(info, btns);
    listEl.append(row);
  }
}

function openExportDialog() {
  const boardLabel = focusedBoard?.name || activeCopy?.name || '当前页面';
  el('export-target-summary').textContent = `当前导出目标画板：${boardLabel}`;
  const attrNote = el('export-attribution-note');
  if (activeCopy?.source?.attributionText) {
    attrNote.textContent = `原稿署名提醒：${activeCopy.source.attributionText}。导出文件保存在本地，不会自动上传或发布。`;
    attrNote.hidden = false;
  } else {
    attrNote.hidden = true;
  }
  el('export-dialog').showModal();
}

function bindControls() {
  for (const btn of document.querySelectorAll('.ws-controls button')) {
    btn.disabled = false;
  }

  el('board-select').onchange = (e) => {
    const opt = e.target.selectedOptions[0];
    if (!opt) return;
    const pageIndex = Number(opt.dataset.pageIndex || 0);
    const id = opt.dataset.boardId;
    const name = opt.dataset.boardName;
    editor.select_node_and_fit(pageIndex, id);
    focusedBoard = { id, name, pageIndex };
    if (activeCopy) activeCopy.activeBoardName = name;
    document.body.dataset.focusedBoard = name;
    document.body.dataset.focusedBoardId = id;
    renderQuickEditDrawer();
  };

  el('btn-fit-board').onclick = () => {
    if (focusedBoard) {
      editor.select_node_and_fit(focusedBoard.pageIndex, focusedBoard.id);
    } else {
      editor.fit();
    }
  };

  el('btn-quick-edit').onclick = () => {
    const drawer = el('quick-drawer');
    const nextHidden = !drawer.hidden;
    drawer.hidden = nextHidden;
    el('btn-quick-edit').setAttribute('aria-expanded', String(!nextHidden));
    if (!nextHidden) renderQuickEditDrawer();
    requestAnimationFrame(() => {
      if (focusedBoard) editor.select_node_and_fit(focusedBoard.pageIndex, focusedBoard.id);
    });
  };

  el('btn-close-drawer').onclick = () => {
    el('quick-drawer').hidden = true;
    el('btn-quick-edit').setAttribute('aria-expanded', 'false');
    requestAnimationFrame(() => {
      if (focusedBoard) editor.select_node_and_fit(focusedBoard.pageIndex, focusedBoard.id);
    });
  };

  el('btn-save-copy').onclick = () => saveCurrentCopy();

  el('btn-copies').onclick = async () => {
    await renderCopiesDialog();
    el('copies-dialog').showModal();
  };

  el('btn-new-copy').onclick = async () => {
    const doc = createBlankCopyDocument('新建独立副本');
    await openCopyDocument({
      name: doc.name,
      documentJson: JSON.stringify(doc),
      requestedBoardName: '01 空白画板',
      source: { kind: 'blank' },
      autoSave: true,
    });
    el('copies-dialog').close();
    showNotice('已创建新的空白独立副本');
  };

  el('btn-open-local-op').onclick = () => {
    el('open-op-input').click();
  };

  el('open-op-input').onchange = async (e) => {
    const file = e.target.files?.[0];
    e.target.value = '';
    if (!file) return;
    try {
      const text = await file.text();
      await openCopyDocument({
        name: file.name.replace(/\.op$/i, ''),
        documentJson: text,
        source: { kind: 'local', summary: `打开自本地文件 ${file.name}` },
        autoSave: true,
      });
      el('copies-dialog').close();
      showNotice(`已打开本地副本「${file.name}」`);
    } catch (err) {
      showNotice(`无法打开文件 · ${err.message}`);
    }
  };

  el('replace-image-input').onchange = async (e) => {
    const file = e.target.files?.[0];
    e.target.value = '';
    await handleImageFilePicked(file);
  };

  el('btn-export').onclick = openExportDialog;

  el('btn-export-png').onclick = async () => {
    const btn = el('btn-export-png');
    btn.disabled = true;
    try {
      const snapshotJson = editor.snapshot();
      const svg = exportBoardSvg(editor, snapshotJson, focusedBoard?.id || null);
      const { blob, width, height } = await rasterizeSvgToPngBlob(svg, 1);
      const filename = sanitizeDownloadName(
        focusedBoard?.name || activeCopy?.name || 'op-studio',
        '.png',
      );
      triggerBlobDownload(blob, filename);
      el('export-dialog').close();
      showNotice(`已导出 PNG（${width} × ${height}）：${filename}`);
    } catch (e) {
      showNotice(`PNG 导出失败 · ${e.message}`);
    } finally {
      btn.disabled = false;
    }
  };

  el('btn-export-svg').onclick = () => {
    try {
      const snapshotJson = editor.snapshot();
      const svg = exportBoardSvg(editor, snapshotJson, focusedBoard?.id || null);
      const filename = sanitizeDownloadName(
        focusedBoard?.name || activeCopy?.name || 'op-studio',
        '.svg',
      );
      triggerBlobDownload(new Blob([svg], { type: 'image/svg+xml;charset=utf-8' }), filename);
      el('export-dialog').close();
      showNotice(`已导出 SVG：${filename}`);
    } catch (e) {
      showNotice(`SVG 导出失败 · ${e.message}`);
    }
  };

  el('btn-export-op').onclick = () => {
    try {
      const snapshotJson = editor.snapshot();
      const filename = sanitizeDownloadName(activeCopy?.name || 'op-studio-copy', '.op');
      triggerBlobDownload(new Blob([snapshotJson], { type: 'application/octet-stream' }), filename);
      el('export-dialog').close();
      showNotice(`已导出 .op 源文件：${filename}`);
    } catch (e) {
      showNotice(`.op 导出失败 · ${e.message}`);
    }
  };

  el('btn-copy-attribution').onclick = async () => {
    const text = activeCopy?.source?.attributionText;
    if (!text) return;
    try {
      await navigator.clipboard.writeText(text);
      showNotice('已复制原稿署名信息');
    } catch {
      showNotice(text);
    }
  };

  el('boot-new-btn').onclick = async () => {
    const doc = createBlankCopyDocument('新建独立副本');
    await openCopyDocument({
      name: doc.name,
      documentJson: JSON.stringify(doc),
      requestedBoardName: '01 空白画板',
      source: { kind: 'blank' },
      autoSave: true,
    });
    el('boot').hidden = true;
    document.body.dataset.editor = 'ready';
  };

  for (const closeBtn of document.querySelectorAll('[data-close-dialog]')) {
    closeBtn.onclick = () => closeBtn.closest('dialog')?.close();
  }

  window.addEventListener(
    'keydown',
    (e) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 's') {
        e.preventDefault();
        if (!e.repeat) saveCurrentCopy();
      }
    },
    true,
  );

  setInterval(() => {
    if (!document.hidden && editor) updateHeaderState();
  }, 1000);
}

async function boot() {
  try {
    el('logo').src = 'data:image/png;base64,' + icon;
    const params = new URLSearchParams(location.search);
    const prepared = prepareCommunityCopy(params);
    const loader = await loadRuntime({
      cdn,
      runtime,
      init,
      progress(done, total) {
        el('phase').textContent = `正在载入 OP Studio Web 引擎与字体 (${done}/${total})…`;
      },
    });
    const canvas = el('op');
    canvas.width = Math.max(1, canvas.clientWidth);
    canvas.height = Math.max(1, canvas.clientHeight);
    editor = await mount_portable('op', loader.assets);
    editor.set_theme(false);
    finishFont(loader, editor, showNotice);

    bindControls();

    const sourceParam = params.get('source');
    const workId = params.get('work');
    const boardParam = params.get('board') || '';
    const copyId = params.get('copy');
    const isHandoff = params.get('handoff') === '1';

    let ready = true;
    if (sourceParam === 'community' && workId) {
      ready = await loadCommunityCopy(workId, boardParam, params, openCopyDocument, prepared);
    } else if (isHandoff) {
      el('phase').textContent = '正在接收试排练习副本…';
      const { event, payload } = await waitForExternalHandoff();
      const opened = await openCopyDocument({
        name: payload.copyTitle || '试排独立副本',
        documentJson: payload.documentJson,
        requestedBoardName: payload.boardName || '',
        source: payload.source || { kind: 'design-exercise' },
        autoSave: true,
      });
      try {
        event.source?.postMessage(
          {
            type: 'op-studio/handoff-ack',
            ok: true,
            copyId: opened.copyId,
            focusedBoard: opened.focusedBoard,
          },
          event.origin,
        );
      } catch {
        // Ignore if opener navigated away.
      }
    } else if (copyId) {
      const saved = await getCopy(copyId);
      if (saved) {
        await openCopyDocument({
          id: saved.id,
          name: saved.name,
          documentJson: saved.documentJson,
          requestedBoardName: boardParam || saved.activeBoardName,
          source: saved.source,
          alreadySaved: true,
        });
      } else {
        const doc = createBlankCopyDocument('新建独立副本');
        await openCopyDocument({
          name: doc.name,
          documentJson: JSON.stringify(doc),
          requestedBoardName: '01 空白画板',
          source: { kind: 'blank' },
        });
        showNotice('未找到该本地副本，已为你新建空白画板。');
      }
    } else {
      const existing = await listCopies();
      if (existing.length > 0 && params.get('new') !== '1') {
        const latest = existing[0];
        await openCopyDocument({
          id: latest.id,
          name: latest.name,
          documentJson: latest.documentJson,
          requestedBoardName: boardParam || latest.activeBoardName,
          source: latest.source,
          alreadySaved: true,
        });
      } else {
        const doc = createBlankCopyDocument('新建独立副本');
        await openCopyDocument({
          name: doc.name,
          documentJson: JSON.stringify(doc),
          requestedBoardName: '01 空白画板',
          source: { kind: 'blank' },
          autoSave: true,
        });
      }
    }

    if (ready) {
      el('boot').hidden = true;
      document.body.dataset.editor = 'ready';
      // Fit once more after boot overlay hides so canvas geometry is exact.
      requestAnimationFrame(() => {
        if (focusedBoard) {
          editor.select_node_and_fit(focusedBoard.pageIndex, focusedBoard.id);
        }
      });
    }
  } catch (e) {
    document.body.dataset.editor = 'error';
    el('boot-progress').hidden = true;
    el('phase').textContent = `无法启动 OP Studio Web · ${e?.message || e}`;
    el('boot-actions').hidden = false;
    console.error(e);
  }
}

boot();
