// Bird Post: the mail window.
import { birdSVG } from './bird-art.js';

// ------------------------------------------------------------------------------------------
// Bridge to the Rust side (or a pretend one when opened in a plain browser for design work)
// ------------------------------------------------------------------------------------------

async function makeApi() {
  const T = window.__TAURI__;
  if (!T) return (await import('./mock.js')).mockApi();
  const call = async (cmd, args) => {
    const started = performance.now();
    try {
      return await T.core.invoke(cmd, args);
    } catch (e) {
      throw new Error(typeof e === 'string' ? e : e?.message || String(e));
    } finally {
      // Slow answers go to the diagnostics log (command name and time only).
      const ms = Math.round(performance.now() - started);
      if (ms > 2000 && cmd !== 'ui_log' && cmd !== 'pick_files') window.uiLog?.(`${cmd} took ${ms}ms`);
    }
  };
  const win = T.window.getCurrentWindow();
  return {
    state: () => call('app_state'),
    signIn: (a) => call('sign_in', a),
    startDemo: () => call('begin_demo'),
    signOut: () => call('sign_out'),
    folders: () => call('folders'),
    list: (folderId, page, query) => call('list', { folderId, page, query }),
    open: (folderId, uid) => call('open', { folderId, uid }),
    setFlag: (folderId, uid, flag, on) => call('set_flag', { folderId, uid, flag, on }),
    move: (folderId, uid, target) => call('move_letter', { folderId, uid, target }),
    send: (draft) => call('send_letter', { draft }),
    pickFiles: () => call('pick_files'),
    saveAttachment: (folderId, uid, index) => call('save_attachment', { folderId, uid, index }),
    openLink: (url) => call('open_link', { url }),
    getSettings: () => call('get_settings'),
    updateSettings: (patch) => call('update_settings', { patch }),
    changePassword: (password) => call('change_password', { password }),
    resetCopy: () => call('reset_local_copy'),
    showMailFolder: () => call('show_mail_folder'),
    testBird: () => call('test_bird'),
    on: (event, fn) => T.event.listen(event, (e) => fn(e.payload)),
    minimize: () => win.minimize(),
    toggleMaximize: () => win.toggleMaximize(),
    close: () => win.close(),
  };
}

const api = await makeApi();
const $ = (sel, root = document) => root.querySelector(sel);
const $$ = (sel, root = document) => [...root.querySelectorAll(sel)];

const state = {
  account: null,
  folders: [],
  folderId: 'inbox',
  messages: [],
  total: 0,
  page: 0,
  pageSize: 40,
  query: '',
  selectedUid: null,
  letter: null,
  showImages: false,
  draft: null,
  loadingList: false,
  listToken: 0,
  view: 'mail',
  copying: false,
  progress: null,
};

// ------------------------------------------------------------------------------------------
// Little helpers
// ------------------------------------------------------------------------------------------

const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
const DAYS = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];
const pad = (n) => String(n).padStart(2, '0');
const hm = (d) => `${pad(d.getHours())}:${pad(d.getMinutes())}`;

function listDate(iso) {
  const d = new Date(iso);
  const now = new Date();
  if (d.toDateString() === now.toDateString()) return hm(d);
  const days = (now - d) / 86400000;
  if (days < 6) return `${DAYS[d.getDay()]} ${hm(d)}`;
  if (d.getFullYear() === now.getFullYear()) return `${MONTHS[d.getMonth()]} ${d.getDate()}`;
  return `${MONTHS[d.getMonth()]} ${d.getDate()}, ${d.getFullYear()}`;
}

function longDate(iso) {
  const d = new Date(iso);
  return d.toLocaleString(undefined, { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric', hour: '2-digit', minute: '2-digit' });
}

function personName(a) {
  if (!a) return 'Someone';
  return a.name || a.address || 'Someone';
}

function hash(s) {
  let h = 0;
  for (const c of String(s)) h = (h * 31 + c.charCodeAt(0)) | 0;
  return Math.abs(h);
}
const STAMP_COLORS = ['#7d8b6a', '#b4643c', '#4f7a7a', '#7a5068', '#b8913a', '#4f6a8f', '#8c3b3b', '#6b5a3e'];
const stampColor = (key) => STAMP_COLORS[hash(key) % STAMP_COLORS.length];

function formatSize(n) {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${Math.round(n / 1024)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

function toast(text, kind = '') {
  const el = document.createElement('div');
  el.className = `toast ${kind}`;
  el.textContent = text;
  $('#toasts').append(el);
  setTimeout(() => {
    el.classList.add('out');
    setTimeout(() => el.remove(), 320);
  }, kind === 'error' ? 5200 : 2800);
}

const ICONS = {
  inbox: '<path d="M3 13 L6 5 H18 L21 13 V19 H3 Z"/><path d="M3 13 H8 L9.5 15.5 H14.5 L16 13 H21"/>',
  starred: '<path d="M12 3.5 L14.6 9 L20.5 9.6 L16 13.5 L17.3 19.5 L12 16.4 L6.7 19.5 L8 13.5 L3.5 9.6 L9.4 9 Z"/>',
  sent: '<path d="M3 11.5 L21 4 L15 20 L11.5 13 Z"/><path d="M11.5 13 L21 4"/>',
  drafts: '<path d="M5 19 L6.5 14.5 L16 5 L19 8 L9.5 17.5 Z"/><path d="M14 7 L17 10"/>',
  all: '<rect x="4" y="8" width="16" height="11" rx="1"/><path d="M6 8 V5.5 H18 V8"/><path d="M4 8 L12 14 L20 8"/>',
  spam: '<path d="M12 3.5 L21 19.5 H3 Z"/><path d="M12 10 V14"/><path d="M12 17 V17.2"/>',
  trash: '<path d="M4.5 7 H19.5"/><path d="M9.5 7 V4.5 H14.5 V7"/><path d="M6.5 7 L7.5 20 H16.5 L17.5 7"/>',
};
const icon = (name) => `<svg viewBox="0 0 24 24">${ICONS[name] || ICONS.all}</svg>`;

const STAMP_ICONS = {
  reply: '<path d="M10 7 L4 12 L10 17"/><path d="M4 12 H14 C18 12 20 14.5 20 18.5"/>',
  replyAll: '<path d="M8 7 L2.5 12 L8 17"/><path d="M13 7 L7.5 12 L13 17"/><path d="M7.5 12 H16 C19 12 21 14.5 21 18.5"/>',
  forward: '<path d="M14 7 L20 12 L14 17"/><path d="M20 12 H10 C6 12 4 14.5 4 18.5"/>',
  star: ICONS.starred,
  archive: '<rect x="3.5" y="4.5" width="17" height="4.5" rx="1"/><path d="M5 9 V19.5 H19 V9"/><path d="M10 13 H14"/>',
  trash: ICONS.trash,
  unread: '<rect x="3.5" y="6" width="17" height="12" rx="1.5"/><path d="M3.5 7 L12 13 L20.5 7"/>',
  inbox: ICONS.inbox,
};
const stampIcon = (name) => `<svg viewBox="0 0 24 24">${STAMP_ICONS[name]}</svg>`;

// ------------------------------------------------------------------------------------------
// Signing in
// ------------------------------------------------------------------------------------------

$('#brand-bird').innerHTML = birdSVG({ withLetter: false, uid: 'brand' });
$('#welcome-bird').innerHTML = birdSVG({ withLetter: true, uid: 'welcome' });

$('#app-password-link').addEventListener('click', (e) => {
  e.preventDefault();
  api.openLink('https://myaccount.google.com/apppasswords').catch((err) => toast(err.message, 'error'));
});

$('#sign-in-form').addEventListener('submit', async (e) => {
  e.preventDefault();
  const form = e.currentTarget;
  const btn = $('#sign-in-btn');
  $('#sign-in-error').textContent = '';
  btn.disabled = true;
  btn.classList.add('busy');
  btn.lastElementChild.textContent = 'Knocking on Gmail’s door…';
  try {
    await api.signIn({ email: form.email.value, name: form.name.value, password: form.password.value });
    form.password.value = '';
    await enterOffice();
  } catch (err) {
    $('#sign-in-error').textContent = err.message;
  } finally {
    btn.disabled = false;
    btn.classList.remove('busy');
    btn.lastElementChild.textContent = 'Open my post box';
  }
});

$('#demo-btn').addEventListener('click', async () => {
  await api.startDemo();
  await enterOffice();
});

$('#sign-out-btn').addEventListener('click', async () => {
  await api.signOut();
  state.letter = null;
  state.selectedUid = null;
  showWelcome();
});

function showWelcome() {
  $('#office').hidden = true;
  $('#search-wrap').hidden = true;
  $('#welcome').hidden = false;
  $('#brand-tag').textContent = '';
}

async function enterOffice() {
  state.account = await api.state();
  $('#welcome').hidden = true;
  $('#office').hidden = false;
  $('#search-wrap').hidden = false;
  $('#brand-tag').textContent = state.account.demo ? 'demo' : '';
  $('#account').textContent = state.account.email || '';
  $('#sign-out-btn').textContent = state.account.demo ? 'Leave the demo' : 'Sign out';
  setStatus(state.account.online !== false || state.account.demo);
  showMail();
  renderSync(null);
  if (!state.account.demo) api.getSettings().then((s) => renderSync(s.storage)).catch(() => {});
  await Promise.all([loadFolders(), loadList({ reset: true })]);
}

function setStatus(online) {
  $('#status').classList.toggle('offline', !online);
  $('.status-text').textContent = online ? 'Listening for birds…' : 'The birds can’t find Gmail right now';
}

// ------------------------------------------------------------------------------------------
// Folders (the café menu)
// ------------------------------------------------------------------------------------------

async function loadFolders() {
  try {
    state.folders = await api.folders();
  } catch (err) {
    toast(err.message, 'error');
  }
  renderFolders();
}

function renderFolders() {
  $('#folders').innerHTML = state.folders
    .map((f) => `
      <button class="folder ${state.view === 'mail' && f.id === state.folderId ? 'active' : ''}" data-folder="${f.id}">
        ${icon(f.id)}<span>${esc(f.name)}</span><span class="dots"></span>
        <span class="count ${f.unread ? '' : 'zero'}">${f.unread || '·'}</span>
      </button>`)
    .join('');
}

$('#folders').addEventListener('click', (e) => {
  const btn = e.target.closest('[data-folder]');
  if (!btn) return;
  switchFolder(btn.dataset.folder);
});

function switchFolder(id) {
  showMail();
  state.folderId = id;
  state.selectedUid = null;
  state.letter = null;
  renderFolders();
  renderLetter();
  loadList({ reset: true });
}

// ------------------------------------------------------------------------------------------
// The envelope stack
// ------------------------------------------------------------------------------------------

const OUTGOING = new Set(['sent', 'drafts']);

async function loadList({ reset = false, more = false, quiet = false } = {}) {
  const token = ++state.listToken;
  if (reset) {
    state.page = 0;
    state.messages = [];
    if (!quiet) $('#envelopes').innerHTML = '<p class="loading-note">Sorting the post…</p>';
  }
  const page = more ? state.page + 1 : 0;
  state.loadingList = true;
  try {
    const res = await api.list(state.folderId, page, state.query);
    if (token !== state.listToken) return;
    state.page = page;
    state.total = res.total;
    state.pageSize = res.pageSize;
    state.copying = !!res.copying;
    state.messages = more ? [...state.messages, ...res.messages] : res.messages;
    // A quiet refresh (the copy filling in) shouldn't replay the dealing animation.
    $('#envelopes').classList.toggle('quiet', quiet && !reset);
    renderList();
  } catch (err) {
    if (token !== state.listToken) return;
    $('#envelopes').innerHTML = `<p class="stack-empty">${esc(err.message)}</p>`;
  } finally {
    state.loadingList = false;
  }
}

function folderName(id) {
  return state.folders.find((f) => f.id === id)?.name || 'Inbox';
}

function renderList() {
  const title = state.query ? `“${state.query}”` : folderName(state.folderId);
  $('#folder-title').textContent = title;
  const unread = state.messages.filter((m) => !m.seen).length;
  $('#folder-sub').textContent = state.query
    ? `${state.total} ${state.total === 1 ? 'letter' : 'letters'} found in ${folderName(state.folderId)}`
    : state.total === 0
      ? (state.copying ? 'On its way from Gmail…' : 'Nothing here yet')
      : unread
        ? `${unread} still sealed, ${state.total} in all`
        : `${state.total} ${state.total === 1 ? 'letter' : 'letters'}, all opened`;

  const box = $('#envelopes');
  if (!state.messages.length) {
    box.innerHTML = `<p class="stack-empty">${state.query ? 'No letters match that.'
      : state.copying ? 'Fetching your letters from Gmail.<br>They’ll appear in a moment.'
      : 'No letters here.<br>The bird is resting.'}</p>`;
  } else {
    const outgoing = OUTGOING.has(state.folderId);
    box.innerHTML = state.messages.map((m, i) => envelopeHTML(m, outgoing, i)).join('');
  }
  const more = (state.page + 1) * state.pageSize < state.total;
  $('#stack-foot').innerHTML = more ? '<button class="link-btn" id="older-btn">Older letters…</button>' : '';
}

function envelopeHTML(m, outgoing, i) {
  const who = outgoing ? m.to?.[0] : m.from;
  const name = outgoing ? `To ${personName(who)}` : personName(who);
  const d = new Date(m.date);
  const key = who?.address || name;
  return `
    <div class="envelope ${m.seen ? '' : 'unread'} ${m.flagged ? 'airmail' : ''} ${m.uid === state.selectedUid ? 'selected' : ''}"
         data-uid="${m.uid}" role="option" aria-selected="${m.uid === state.selectedUid}" style="animation-delay:${Math.min(i, 12) * 22}ms">
      ${m.seen ? '' : '<span class="wax-dot" title="Unopened"></span>'}
      <div class="env-from">${esc(name)}</div>
      <div class="env-subject">${esc(m.subject)}</div>
      <div class="env-meta">
        <span>${esc(listDate(m.date))}</span>
        ${m.hasAttachments ? '<svg viewBox="0 0 24 24" aria-label="Has attachments"><path d="M8 12.5 L14 6.5 a3 3 0 0 1 4.2 4.2 L10.5 18.4 a5 5 0 0 1 -7 -7 L11 3.9"/></svg>' : ''}
      </div>
      <div class="env-post" aria-hidden="true">
        <div class="stamp"><div class="stamp-inner" style="--stamp:${stampColor(key)}">${esc((name.replace(/^To /, '')[0] || '?').toUpperCase())}</div></div>
        <div class="postmark">${MONTHS[d.getMonth()].toUpperCase()}<br>${d.getDate()}<br>${hm(d)}</div>
      </div>
    </div>`;
}

$('#envelopes').addEventListener('click', (e) => {
  const env = e.target.closest('.envelope');
  if (env) openLetter(Number(env.dataset.uid));
});
$('#stack-foot').addEventListener('click', (e) => {
  if (e.target.id === 'older-btn') {
    e.target.textContent = 'Fetching older letters…';
    loadList({ more: true });
  }
});

// search
let searchTimer;
$('#search').addEventListener('input', (e) => {
  clearTimeout(searchTimer);
  searchTimer = setTimeout(() => runSearch(e.target.value), 450);
});
$('#search').addEventListener('keydown', (e) => {
  if (e.key === 'Enter') {
    clearTimeout(searchTimer);
    runSearch(e.target.value);
  }
  if (e.key === 'Escape') {
    e.target.value = '';
    runSearch('');
    e.target.blur();
  }
});
function runSearch(q) {
  q = q.trim();
  if (q === state.query) return;
  state.query = q;
  state.selectedUid = null;
  state.letter = null;
  renderLetter();
  loadList({ reset: true });
}

// ------------------------------------------------------------------------------------------
// Reading a letter
// ------------------------------------------------------------------------------------------

async function openLetter(uid) {
  state.selectedUid = uid;
  state.showImages = false;
  $$('.envelope').forEach((el) => {
    const on = Number(el.dataset.uid) === uid;
    el.classList.toggle('selected', on);
    el.setAttribute('aria-selected', on);
  });
  const summary = state.messages.find((m) => m.uid === uid);
  try {
    const letter = await api.open(state.folderId, uid);
    if (state.selectedUid !== uid) return;
    state.letter = letter;
    if (summary && !summary.seen) {
      summary.seen = true;
      const el = $(`.envelope[data-uid="${uid}"]`);
      el?.classList.remove('unread');
      el?.querySelector('.wax-dot')?.remove();
      const f = state.folders.find((f) => f.id === state.folderId);
      if (f && f.unread > 0) {
        f.unread -= 1;
        renderFolders();
      }
    }
    renderLetter();
  } catch (err) {
    toast(err.message, 'error');
  }
}

const REMOTE_IMG = /<img[^>]+src\s*=\s*["']?\s*(https?:)?\/\/|url\(\s*["']?\s*(https?:)?\/\//i;

function renderLetter() {
  const view = $('#letter-view');
  const l = state.letter;
  $('#desk-empty').hidden = !!l;
  view.hidden = !l;
  if (!l) {
    view.innerHTML = '';
    return;
  }
  const d = new Date(l.date);
  const inTrash = state.folderId === 'trash';
  const hasRemote = l.html && REMOTE_IMG.test(l.html);
  const people = (list) => list.map((a) => (a.name ? `<b>${esc(a.name)}</b> &lt;${esc(a.address)}&gt;` : esc(a.address))).join(', ');

  view.innerHTML = `
    <div class="stamps-row">
      <button class="ink-stamp" data-act="reply" title="Reply (R)">${stampIcon('reply')}Reply</button>
      <button class="ink-stamp" data-act="replyAll" title="Reply to everyone (A)">${stampIcon('replyAll')}Reply all</button>
      <button class="ink-stamp" data-act="forward" title="Forward (F)">${stampIcon('forward')}Forward</button>
      <button class="ink-stamp ${l.flagged ? 'on' : ''}" data-act="star" title="Send by airmail / star (S)">${stampIcon('star')}${l.flagged ? 'Airmail' : 'Star'}</button>
      ${state.folderId === 'inbox' ? `<button class="ink-stamp" data-act="archive" title="File it away (E)">${stampIcon('archive')}File away</button>` : ''}
      ${inTrash || state.folderId === 'spam'
        ? `<button class="ink-stamp" data-act="restore" title="Back to the inbox">${stampIcon('inbox')}Back to inbox</button>`
        : `<button class="ink-stamp red" data-act="trash" title="Into the bin (Delete)">${stampIcon('trash')}Bin</button>`}
      <button class="ink-stamp" data-act="unread" title="Reseal (U)">${stampIcon('unread')}Reseal</button>
    </div>
    <div class="sheet">
      <div class="sheet-postmark" aria-hidden="true">BIRD POST<br>${d.getDate()} ${MONTHS[d.getMonth()].toUpperCase()} ${d.getFullYear()}<br>${hm(d)}</div>
      <h1 class="sheet-subject">${esc(l.subject)}</h1>
      <dl class="sheet-head">
        <dt>From</dt><dd>${people([l.from])}</dd>
        ${l.to.length ? `<dt>To</dt><dd>${people(l.to)}</dd>` : ''}
        ${l.cc.length ? `<dt>Cc</dt><dd>${people(l.cc)}</dd>` : ''}
        <dt>Sent</dt><dd>${esc(longDate(l.date))}</dd>
      </dl>
      ${hasRemote && !state.showImages ? `<div class="images-note">Pictures from the sender are tucked away, so they can’t tell you opened this. <button class="link-btn small" data-act="images">Show them</button></div>` : ''}
      <div class="letter-body"></div>
      ${l.attachments.length ? `<div class="tags">${l.attachments.map((a) => `
        <button class="tag" data-attachment="${a.index}" title="Save ${esc(a.filename)}">
          <b>${esc(a.filename)}</b><span>${esc(formatSize(a.size))} · save</span>
        </button>`).join('')}</div>` : ''}
    </div>`;

  const body = $('.letter-body', view);
  if (l.html) body.append(htmlFrame(l.html, state.showImages));
  else body.innerHTML = `<div class="letter-text">${textToHtml(l.text)}</div>`;
  $('#desk').scrollTop = 0;
}

function textToHtml(text) {
  return esc(text || '')
    .split('\n')
    .map((line) => {
      const linked = line
        .replace(/\bhttps?:\/\/[^\s<>"')]+/g, (u) => `<a href="${u}">${u}</a>`)
        .replace(/(^|[\s(])([\w.+-]+@[\w-]+\.[\w.-]+)/g, (m, pre, addr) => `${pre}<a href="mailto:${addr}">${addr}</a>`);
      return /^\s*&gt;/.test(line) ? `<span class="quote">${linked}</span>` : linked;
    })
    .join('\n');
}

// Email HTML is shown in a sandboxed frame: no scripts at all, and remote pictures blocked
// unless you ask for them. The frame is same-origin (without scripts) so we can catch link clicks.
function htmlFrame(html, showImages) {
  const frame = document.createElement('iframe');
  frame.className = 'letter-html';
  frame.setAttribute('sandbox', 'allow-same-origin');
  frame.setAttribute('referrerpolicy', 'no-referrer');
  const imgSrc = showImages ? "data: https: http:" : 'data:';
  frame.srcdoc = `<!doctype html><html><head><meta charset="utf-8">
    <meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'none'; img-src ${imgSrc}; style-src 'unsafe-inline'; font-src 'self' data:; media-src 'none'">
    <meta name="referrer" content="no-referrer">
    <style>
      @font-face { font-family: "Lora"; src: url("fonts/lora-latin-400-normal.woff2") format("woff2"); }
      html, body { margin: 0; padding: 0; background: transparent; color: #33251b; font: 16px/1.65 "Lora", Georgia, serif; overflow: hidden; word-wrap: break-word; }
      img { max-width: 100%; height: auto; }
      table { max-width: 100% !important; }
      a { color: #a8352a; }
      html, body { height: auto !important; min-height: 0 !important; }
      ${showImages ? '' : 'img:not([src^="data:"]) { visibility: hidden; }'}
      blockquote { margin: 0 0 0 4px; padding-left: 12px; border-left: 2px solid rgba(111,68,40,.25); color: #7a6250; }
    </style></head><body>${html}</body></html>`;
  frame.addEventListener('load', () => {
    const doc = frame.contentDocument;
    if (!doc) return;
    // Size the frame to the letter. Measured from the body (html/body are forced to
    // height:auto above), and only on a real change, once per frame: emails styled at
    // height:100% would otherwise grow the frame forever.
    let queued = false;
    const fit = () => {
      if (queued) return;
      queued = true;
      requestAnimationFrame(() => {
        queued = false;
        const want = Math.ceil(doc.body?.scrollHeight || doc.documentElement.scrollHeight) + 4;
        if (Math.abs(want - frame.offsetHeight) > 2) frame.style.height = `${want}px`;
      });
    };
    fit();
    if (doc.body) new ResizeObserver(fit).observe(doc.body);
    doc.querySelectorAll('img').forEach((img) => img.addEventListener('load', fit));
    doc.addEventListener('click', (e) => {
      const a = e.target.closest && e.target.closest('a[href]');
      if (!a) return;
      e.preventDefault();
      followLink(a.getAttribute('href'));
    });
  });
  return frame;
}

function followLink(href) {
  if (!href) return;
  if (href.startsWith('mailto:')) return openCompose(fromMailto(href));
  if (/^https?:\/\//i.test(href)) api.openLink(href).catch((err) => toast(err.message, 'error'));
}

$('#letter-view').addEventListener('click', async (e) => {
  const a = e.target.closest('.letter-text a');
  if (a) {
    e.preventDefault();
    return followLink(a.getAttribute('href'));
  }
  const tag = e.target.closest('[data-attachment]');
  if (tag) {
    try {
      const saved = await api.saveAttachment(state.folderId, state.letter.uid, Number(tag.dataset.attachment));
      if (saved) toast('Saved to your computer');
    } catch (err) {
      toast(err.message, 'error');
    }
    return;
  }
  const act = e.target.closest('[data-act]')?.dataset.act;
  if (act) doAction(act);
});

async function doAction(act) {
  const l = state.letter;
  if (!l) return;
  const uid = l.uid;
  try {
    switch (act) {
      case 'reply': return openCompose(replyDraft(l, false));
      case 'replyAll': return openCompose(replyDraft(l, true));
      case 'forward': return openCompose(forwardDraft(l));
      case 'images':
        state.showImages = true;
        return renderLetter();
      case 'star': {
        const on = !l.flagged;
        await api.setFlag(state.folderId, uid, 'starred', on);
        l.flagged = on;
        const m = state.messages.find((m) => m.uid === uid);
        if (m) m.flagged = on;
        renderList();
        renderLetter();
        return toast(on ? 'Sent by airmail (starred)' : 'Back to regular post');
      }
      case 'unread': {
        await api.setFlag(state.folderId, uid, 'seen', false);
        const m = state.messages.find((m) => m.uid === uid);
        if (m) m.seen = false;
        state.letter = null;
        state.selectedUid = null;
        renderList();
        renderLetter();
        loadFolders();
        return toast('Resealed');
      }
      case 'archive':
      case 'trash':
      case 'restore': {
        const target = act === 'restore' ? 'inbox' : act;
        await api.move(state.folderId, uid, target);
        removeFromStack(uid);
        loadFolders();
        return toast(act === 'archive' ? 'Filed away in All Mail' : act === 'trash' ? 'Into the bin it goes' : 'Back in the inbox');
      }
    }
  } catch (err) {
    toast(err.message, 'error');
  }
}

function removeFromStack(uid) {
  const i = state.messages.findIndex((m) => m.uid === uid);
  state.messages = state.messages.filter((m) => m.uid !== uid);
  state.total = Math.max(0, state.total - 1);
  const next = state.messages[i] || state.messages[i - 1];
  state.letter = null;
  state.selectedUid = null;
  renderList();
  renderLetter();
  if (next) openLetter(next.uid);
}

// ------------------------------------------------------------------------------------------
// Writing letters
// ------------------------------------------------------------------------------------------

function addressList(list) {
  return list.map((a) => (a.name ? `${a.name.replace(/[",]/g, '')} <${a.address}>` : a.address)).join(', ');
}

function quoteText(l) {
  const body = (l.text || '').split('\n').map((line) => `> ${line}`).join('\n');
  return `\n\n\nOn ${longDate(l.date)}, ${personName(l.from)} wrote:\n${body}`;
}

function replyDraft(l, all) {
  const me = (state.account?.email || '').toLowerCase();
  const primary = l.replyTo.length ? l.replyTo : [l.from];
  let to = [...primary];
  let cc = [];
  if (all) {
    to = [...to, ...l.to];
    cc = [...l.cc];
  }
  const notMe = (a) => a.address && a.address.toLowerCase() !== me;
  const seen = new Set();
  const uniq = (a) => !seen.has(a.address.toLowerCase()) && seen.add(a.address.toLowerCase());
  to = to.filter(notMe).filter(uniq);
  cc = cc.filter(notMe).filter(uniq);
  if (!to.length && primary[0]) to = [primary[0]];
  return {
    title: `A reply to ${personName(l.from)}`,
    to: addressList(to),
    cc: addressList(cc),
    subject: /^re:/i.test(l.subject) ? l.subject : `Re: ${l.subject}`,
    text: quoteText(l),
    inReplyTo: l.messageId,
    references: [...l.references, ...(l.messageId ? [l.messageId] : [])],
  };
}

function forwardDraft(l) {
  return {
    title: 'Passing it along',
    to: '',
    subject: /^fwd?:/i.test(l.subject) ? l.subject : `Fwd: ${l.subject}`,
    text: `\n\n\n---------- Forwarded letter ----------\nFrom: ${personName(l.from)} <${l.from.address}>\nDate: ${longDate(l.date)}\nSubject: ${l.subject}\nTo: ${addressList(l.to)}\n\n${l.text || ''}`,
  };
}

function fromMailto(href) {
  const url = new URL(href);
  return {
    to: decodeURIComponent(url.pathname || ''),
    cc: url.searchParams.get('cc') || '',
    subject: url.searchParams.get('subject') || '',
    text: url.searchParams.get('body') || '',
  };
}

function openCompose(draft) {
  // Reopening without a specific letter brings back the unsent one on the desk.
  const d = draft || state.draft || {};
  state.draft = { attachments: [], references: [], ...d };
  const form = $('#compose-form');
  form.to.value = d.to || '';
  form.cc.value = d.cc || '';
  form.bcc.value = d.bcc || '';
  form.subject.value = d.subject || '';
  form.text.value = d.text || '';
  $$('[data-cc]').forEach((el) => (el.hidden = !(d.cc || d.bcc)));
  $('#compose-title').textContent = d.title || 'A new letter';
  $('#compose-error').textContent = '';
  form.classList.remove('sealing');
  renderEnclosures();
  $('#compose').hidden = false;
  const focus = !form.to.value ? form.to : !form.subject.value ? form.subject : form.text;
  focus.focus();
  if (focus === form.text) form.text.setSelectionRange(0, 0);
  form.text.scrollTop = 0;
}

function closeCompose({ keep = true } = {}) {
  const form = $('#compose-form');
  if (keep && state.draft) {
    Object.assign(state.draft, {
      to: form.to.value, cc: form.cc.value, bcc: form.bcc.value,
      subject: form.subject.value, text: form.text.value,
    });
    const empty = !form.to.value && !form.subject.value && !form.text.value.trim();
    if (empty) state.draft = null;
  } else {
    state.draft = null;
  }
  $('#compose').hidden = true;
}

function renderEnclosures() {
  const list = state.draft?.attachments || [];
  $('#enclosures').innerHTML = list
    .map((f, i) => `<span class="enclosure"><svg viewBox="0 0 24 24" class="clip"><path d="M8 12.5 L14 6.5 a3 3 0 0 1 4.2 4.2 L10.5 18.4 a5 5 0 0 1 -7 -7 L11 3.9"/></svg>${esc(f.name)} · ${formatSize(f.size)}<button type="button" data-remove="${i}" title="Take it out">×</button></span>`)
    .join('');
}

$('#compose-btn').addEventListener('click', () => openCompose(null));
$('#compose-close').addEventListener('click', () => closeCompose());
$('#compose').addEventListener('mousedown', (e) => {
  if (e.target.id === 'compose') closeCompose();
});
$('#cc-toggle').addEventListener('click', () => $$('[data-cc]').forEach((el) => (el.hidden = !el.hidden)));
$('#attach-btn').addEventListener('click', async () => {
  try {
    const files = await api.pickFiles();
    state.draft.attachments.push(...files);
    renderEnclosures();
  } catch (err) {
    toast(err.message, 'error');
  }
});
$('#enclosures').addEventListener('click', (e) => {
  const i = e.target.dataset.remove;
  if (i === undefined) return;
  state.draft.attachments.splice(Number(i), 1);
  renderEnclosures();
});

$('#compose-form').addEventListener('submit', async (e) => {
  e.preventDefault();
  const form = e.currentTarget;
  const btn = $('#send-btn');
  $('#compose-error').textContent = '';
  if (!form.to.value.trim()) {
    $('#compose-error').textContent = 'Who is this letter for?';
    form.to.focus();
    return;
  }
  btn.disabled = true;
  btn.classList.add('busy');
  try {
    await api.send({
      to: form.to.value,
      cc: form.cc.value,
      bcc: form.bcc.value,
      subject: form.subject.value,
      text: form.text.value,
      inReplyTo: state.draft?.inReplyTo || null,
      references: state.draft?.references || [],
      attachments: (state.draft?.attachments || []).map((f) => f.path),
    });
    form.classList.add('sealing');
    setTimeout(() => {
      closeCompose({ keep: false });
      toast('Sealed and sent. Off it flies!');
      if (OUTGOING.has(state.folderId)) loadList({ reset: true, quiet: true });
    }, 850);
  } catch (err) {
    $('#compose-error').textContent = err.message;
  } finally {
    btn.disabled = false;
    btn.classList.remove('busy');
  }
});

// ------------------------------------------------------------------------------------------
// Keyboard
// ------------------------------------------------------------------------------------------

document.addEventListener('keydown', (e) => {
  const composing = !$('#compose').hidden;
  if (e.key === 'Escape' && composing) return closeCompose();
  if ((e.ctrlKey || e.metaKey) && e.key === 'Enter' && composing) return $('#compose-form').requestSubmit();
  if (composing || $('#office').hidden) return;
  if (e.target.closest('input, textarea')) return;
  if (e.ctrlKey || e.metaKey || e.altKey) return;
  const keys = {
    c: () => openCompose(null),
    r: () => doAction('reply'),
    a: () => doAction('replyAll'),
    f: () => doAction('forward'),
    s: () => doAction('star'),
    e: () => state.folderId === 'inbox' && doAction('archive'),
    u: () => doAction('unread'),
    Delete: () => doAction(state.folderId === 'trash' ? 'restore' : 'trash'),
    '#': () => doAction('trash'),
    '/': () => $('#search').focus(),
    ',': () => showSettings(),
    j: () => step(1),
    k: () => step(-1),
    ArrowDown: () => step(1),
    ArrowUp: () => step(-1),
  };
  const fn = keys[e.key];
  if (fn) {
    e.preventDefault();
    fn();
  }
});

function step(dir) {
  if (!state.messages.length) return;
  let i = state.messages.findIndex((m) => m.uid === state.selectedUid);
  i = i < 0 ? 0 : Math.min(state.messages.length - 1, Math.max(0, i + dir));
  const uid = state.messages[i].uid;
  openLetter(uid);
  $(`.envelope[data-uid="${uid}"]`)?.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
}

// ------------------------------------------------------------------------------------------
// Window chrome and events from the bird
// ------------------------------------------------------------------------------------------

$('#win-min').addEventListener('click', () => api.minimize());
$('#win-max').addEventListener('click', () => api.toggleMaximize());
$('#win-close').addEventListener('click', () => api.close());
$('.titlebar').addEventListener('dblclick', (e) => {
  if (e.target.closest('[data-tauri-drag-region]') && !e.target.closest('button, input')) api.toggleMaximize();
});

let refreshTimer;
api.on('mail:changed', () => {
  if ($('#office').hidden) return;
  clearTimeout(refreshTimer);
  refreshTimer = setTimeout(() => {
    loadFolders();
    if (state.page === 0) loadList({ quiet: true });
  }, 300);
});

api.on('mail:status', (s) => setStatus(s === 'online'));

api.on('mail:openFromBird', async ({ uid }) => {
  if ($('#office').hidden) return;
  $('#search').value = '';
  state.query = '';
  showMail();
  if (state.folderId !== 'inbox') {
    state.folderId = 'inbox';
    renderFolders();
  }
  await Promise.all([loadFolders(), loadList({ reset: true, quiet: true })]);
  if (uid) openLetter(uid);
  else if (state.messages[0]) openLetter(state.messages[0].uid);
});


// ------------------------------------------------------------------------------------------
// Settings
// ------------------------------------------------------------------------------------------

function showMail() {
  if (state.view === 'mail') return;
  state.view = 'mail';
  $('#settings-view').hidden = true;
  $('#stack').hidden = false;
  $('#desk').hidden = false;
  $('#settings-btn').classList.remove('active');
  renderFolders();
}

async function showSettings() {
  state.view = 'settings';
  $('#stack').hidden = true;
  $('#desk').hidden = true;
  $('#settings-view').hidden = false;
  $('#settings-btn').classList.add('active');
  $('#set-account-error').textContent = '';
  $('#set-password').value = '';
  renderFolders();
  try {
    fillSettings(await api.getSettings());
  } catch (err) {
    toast(err.message, 'error');
  }
}

function fillSettings(s) {
  state.settings = s;
  $('#set-email').textContent = s.demo ? 'demo (you@example.com)' : s.email || '';
  $('#set-name').value = s.name || '';
  $('#set-keep').value = String(s.keepDays);
  $('#set-chirp').checked = !!s.chirp;
  $('#set-autostart').checked = !!s.autostart;
  $('#set-password-row').hidden = s.demo;
  for (const id of ['#set-name', '#set-keep', '#set-show-folder', '#set-reset']) $(id).disabled = s.demo;
  renderStorage(s.storage);
}

const plural = (n, one, many = `${one}s`) => `${n.toLocaleString()} ${n === 1 ? one : many}`;
const bytesText = (n) => (n >= 1024 ** 3 ? `${(n / 1024 ** 3).toFixed(2)} GB` : formatSize(n));

function renderStorage(p) {
  const text = $('#set-storage-text');
  const bar = $('#set-bar');
  if (!p) {
    text.textContent = state.settings?.demo ? 'The demo’s letters live in memory; nothing is stored.' : '';
    bar.style.width = '0';
    return;
  }
  const lines = [`${plural(p.letters, 'letter')} listed · ${plural(p.kept, 'kept whole', 'kept whole')} · ${bytesText(p.bytes)} on this computer`];
  if (p.stage === 'listing') lines.push(`Sorting the post from Gmail… ${p.done.toLocaleString()} of ${p.total.toLocaleString()}`);
  else if (p.stage === 'copying') lines.push(`Copying letters… ${p.done.toLocaleString()} of ${p.total.toLocaleString()}`);
  else if (p.stage === 'offline') lines.push('Gmail can’t be reached; reading from this computer.');
  else if (p.stage === 'done') lines.push('Up to date.');
  text.innerHTML = lines.map(esc).join('<br>');
  const frac = p.stage === 'done' ? 1 : p.total ? p.done / p.total : 0;
  bar.style.width = `${Math.round(Math.min(1, frac) * 100)}%`;
}

/** The menu card's quiet progress line. */
function renderSync(p) {
  state.progress = p;
  const line = $('#sync-line');
  if (!p || state.account?.demo) return void (line.textContent = '');
  if (p.stage === 'listing') line.textContent = `Sorting the post… ${p.done.toLocaleString()} of ${p.total.toLocaleString()}`;
  else if (p.stage === 'copying') line.textContent = `Copying letters… ${p.done.toLocaleString()} of ${p.total.toLocaleString()}`;
  else if (p.stage === 'offline') line.textContent = 'Reading from this computer';
  else line.textContent = p.kept ? `${p.kept.toLocaleString()} letters kept here` : '';
  if (state.view === 'settings') renderStorage(p);
}

async function saveSetting(patch, message) {
  try {
    await api.updateSettings(patch);
    if (message) toast(message);
  } catch (err) {
    toast(err.message, 'error');
  }
}

$('#settings-btn').addEventListener('click', () => (state.view === 'settings' ? showMail() : showSettings()));

$('#set-name').addEventListener('change', (e) => {
  const name = e.target.value.trim();
  state.account.name = name;
  saveSetting({ name }, name ? `Your letters will be signed “${name}”` : 'Letters will carry just your address');
});
$('#set-name').addEventListener('keydown', (e) => e.key === 'Enter' && e.target.blur());

$('#set-keep').addEventListener('change', (e) => {
  const days = Number(e.target.value);
  const label = e.target.selectedOptions[0].textContent;
  saveSetting({ keepDays: days }, days ? `Keeping whole letters from the last ${label}` : 'Keeping every letter on this computer');
});

$('#set-chirp').addEventListener('change', (e) => saveSetting({ chirp: e.target.checked }, e.target.checked ? 'The bird will chirp' : 'The bird will arrive quietly'));
$('#set-autostart').addEventListener('change', (e) => saveSetting({ autostart: e.target.checked }, e.target.checked ? 'Bird Post will start with Windows' : 'Bird Post won’t start with Windows'));

$('#set-password-btn').addEventListener('click', async () => {
  const btn = $('#set-password-btn');
  const input = $('#set-password');
  $('#set-account-error').textContent = '';
  if (!input.value.trim()) return input.focus();
  btn.disabled = true;
  btn.textContent = 'Checking…';
  try {
    await api.changePassword(input.value);
    input.value = '';
    toast('New app password accepted');
  } catch (err) {
    $('#set-account-error').textContent = err.message;
  } finally {
    btn.disabled = false;
    btn.textContent = 'Use it';
  }
});
$('#set-password').addEventListener('keydown', (e) => e.key === 'Enter' && $('#set-password-btn').click());

$('#set-show-folder').addEventListener('click', () => api.showMailFolder().catch((err) => toast(err.message, 'error')));
$('#set-reset').addEventListener('click', async () => {
  if (!confirm('Delete the copy on this computer and fetch everything from Gmail again?\n\nYour mail in Gmail is not touched.')) return;
  try {
    await api.resetCopy();
    toast('Starting the copy afresh');
    fillSettings(await api.getSettings());
    loadList({ reset: true });
  } catch (err) {
    toast(err.message, 'error');
  }
});
$('#set-test-bird').addEventListener('click', () => api.testBird().then(() => toast('A bird is on its way. Look at your desktop!')).catch((err) => toast(err.message, 'error')));

api.on('sync:progress', (p) => renderSync(p));

// ------------------------------------------------------------------------------------------
// Start
// ------------------------------------------------------------------------------------------

const initial = await api.state();
if (initial.signedIn) {
  await enterOffice();
  // Opened by clicking the bird: go straight to the letter it brought.
  if (initial.fromBird) {
    if (initial.birdUid) openLetter(initial.birdUid);
    else if (state.messages[0]) openLetter(state.messages[0].uid);
  }
} else {
  showWelcome();
}
