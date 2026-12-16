// My Mailbox: the mail window.
import { courierSVG } from './bird-art.js';
import { playSend, warmSend } from './send.js';
import { splitThread } from './thread.js';
import * as sfx from './sound.js';

// ------------------------------------------------------------------------------------------
// Bridge to the Rust side (or a pretend one when opened in a plain browser for design work)
// ------------------------------------------------------------------------------------------

// Running on Ubuntu (or another Linux desktop)? Then speak of its keyring and login, not
// Windows. "?linux" shows the wording in the browser preview.
const ON_LINUX = /Linux/.test(navigator.userAgent) && !/Android/.test(navigator.userAgent) || /[?&]linux\b/.test(location.search);
if (ON_LINUX) {
  document.documentElement.dataset.os = 'linux';
  const say = (el, text) => { if (el) el.textContent = text; };
  say([...document.querySelectorAll('.fineprint')].find((p) => p.textContent.includes('Credential Manager')),
    'Your app password is kept in your system keyring. Mail goes straight between this computer and Gmail.');
  say(document.querySelector('#lock-start-note'),
    'With "When My Mailbox is closed" off, the key is kept in your system keyring so the mailbox opens without asking. Anyone using your account on this computer can then read it.');
  say(document.querySelector('#set-autostart + span'), 'Start My Mailbox when I log in, so the bird can always find you');
  say(document.querySelector('#set-perch')?.nextElementSibling, 'of the screen');
}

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
    switchAccount: (email) => call('switch_account', { email }),
    folders: () => call('folders'),
    list: (folderId, page, query) => call('list', { folderId, page, query }),
    open: (folderId, uid) => call('open', { folderId, uid }),
    setFlag: (folderId, uid, flag, on) => call('set_flag', { folderId, uid, flag, on }),
    keepLetter: (folderId, uid, on) => call('keep_letter', { folderId, uid, on }),
    clipboardText: () => call('clipboard_text'),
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
    refresh: (folderId) => call('refresh', { folderId }),
    unlock: (password) => call('unlock', { password }),
    lockNow: () => call('lock_now'),
    setLock: (password) => call('set_lock', { password }),
    changeLock: (old, next) => call('change_lock', { old, new: next }),
    removeLock: (password) => call('remove_lock', { password }),
    forgetLockedCopy: () => call('forget_locked_copy'),
    activity: () => call('activity'),
    moveMailFolder: () => call('move_mail_folder'),
    moveMailHome: () => call('move_mail_home'),
    exportBackup: () => call('export_backup'),
    pickBackup: () => call('pick_backup'),
    importBackup: (path) => call('import_backup', { path }),
    lettersBeyond: (days) => call('letters_beyond', { days }),
    useMailFolder: () => call('use_mail_folder'),
    useDefaultMailFolder: () => call('use_default_mail_folder'),
    retryStorage: () => call('retry_storage'),
    attachmentBytes: (folderId, uid, index) => call('attachment_bytes', { folderId, uid, index }),
    attachmentHtml: (folderId, uid, index) => call('attachment_html', { folderId, uid, index }),
    openAttachment: (folderId, uid, index) => call('open_attachment', { folderId, uid, index }),
    isMaximized: () => win.isMaximized(),
    on: (event, fn) => T.event.listen(event, (e) => fn(e.payload)),
    minimize: () => win.minimize(),
    toggleMaximize: () => win.toggleMaximize(),
    startResize: (direction) => win.startResizeDragging(direction),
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
  look: { theme: 'cafe', rounded: true, courier: 'robin', stripEmoji: false, hideSpamCount: false, sounds: true },
};

// ------------------------------------------------------------------------------------------
// The look: theme, rounded corners, courier, emoji
// ------------------------------------------------------------------------------------------

function applyLook(look) {
  state.look = { ...state.look, ...(look || {}) };
  const root = document.documentElement;
  root.dataset.theme = ['cafe', 'rustic', 'fantasy'].includes(state.look.theme) ? state.look.theme : 'cafe';
  root.dataset.rounded = state.look.rounded === false ? 'off' : 'on';
  try { localStorage.setItem('look', JSON.stringify(state.look)); } catch {}
  sfx.sound.enabled = state.look.sounds !== false;
  sfx.sound.theme = root.dataset.theme;
  $$('iframe.letter-html').forEach(themeFrame);
  $('#brand-bird').innerHTML = courierSVG(state.look.courier, { withLetter: false, uid: 'brand' });
  $('#welcome-bird').innerHTML = courierSVG(state.look.courier, { withLetter: true, uid: 'welcome' });
}

// Emoji (and the joiners and variation marks that glue them together).
const EMOJI = /(?:\p{Extended_Pictographic}|\p{Regional_Indicator}|[\u{1F3FB}-\u{1F3FF}\u{FE0F}\u{200D}\u{20E3}\u{E0020}-\u{E007F}])+/gu;
const tidy = (text) => (state.look.stripEmoji ? String(text ?? '').replace(EMOJI, '').replace(/\s{2,}/g, ' ').trim() : String(text ?? ''));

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
  keep: '<rect x="3" y="4.5" width="18" height="11.5" rx="1.8"/><path d="M9 20 H15 M12 16 V20"/><path d="M12 7.5 V12.5 M9.6 10.2 L12 12.6 L14.4 10.2"/>',
  trash: ICONS.trash,
  unread: '<rect x="3.5" y="6" width="17" height="12" rx="1.5"/><path d="M3.5 7 L12 13 L20.5 7"/>',
  inbox: ICONS.inbox,
};
const stampIcon = (name) => `<svg viewBox="0 0 24 24">${STAMP_ICONS[name]}</svg>`;

// ------------------------------------------------------------------------------------------
// Signing in
// ------------------------------------------------------------------------------------------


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
  const others = (state.account?.accounts || []).filter((a) => !a.active);
  if (!state.account?.demo && !confirm(`Sign out of ${state.account?.email}?${others.length ? ` ${others[0].email} will open instead.` : ''}`)) return;
  await api.signOut();
  state.letter = null;
  state.selectedUid = null;
  const now = await api.state();
  if (now.signedIn) await enterOffice();
  else showWelcome();
});

// ------------------------------------------------------------------------------------------
// Several post boxes
// ------------------------------------------------------------------------------------------

const initialOf = (a) => esc((a.email.trim()[0] || '?').toUpperCase());

function renderAccounts() {
  const list = state.account?.accounts || [];
  const demo = !!state.account?.demo;
  $('#account-email').textContent = state.account?.email || '';
  $('#account').disabled = demo;
  $('#account-menu').innerHTML = `
    ${list.map((a, i) => `
      <button type="button" role="menuitemradio" aria-checked="${a.active}" class="acct ${a.active ? 'on' : ''}" data-email="${esc(a.email)}" title="${i < 9 ? `Ctrl+${i + 1}` : ''}">
        <span class="acct-seal">${initialOf(a)}</span><span class="acct-text"><b>${esc(a.name || a.email.split('@')[0])}</b><small>${esc(a.email)}</small></span>
      </button>`).join('')}
    <button type="button" role="menuitem" class="acct add" data-add="1"><span class="acct-seal">+</span><span class="acct-text"><b>Add another Gmail…</b></span></button>`;
  $('#account-list').innerHTML = list.map((a) => `
    <div class="acct-row ${a.active ? 'on' : ''}">
      <span class="acct-seal">${initialOf(a)}</span>
      <span class="acct-text"><b>${esc(a.name || a.email.split('@')[0])}</b><small>${esc(a.email)}</small></span>
      ${a.active ? '<span class="acct-open">open now</span>' : `<button type="button" class="ink-stamp" data-email="${esc(a.email)}">Open</button>`}
    </div>`).join('');
  for (const el of $$('.for-account')) el.textContent = list.length > 1 ? `· ${state.account.email}` : '';
}

function toggleAccountMenu(open = $('#account-menu').hidden) {
  $('#account-menu').hidden = !open;
  $('#account').setAttribute('aria-expanded', open);
}

async function switchAccount(email) {
  toggleAccountMenu(false);
  if (!email || email === state.account?.email) return;
  closeCompose({ keep: true });
  closeViewer();
  state.letter = null;
  state.selectedUid = null;
  state.folderId = 'inbox';
  $('#account-email').textContent = `Opening ${email}…`;
  try {
    await api.switchAccount(email);
    await enterOffice();
    toast(`Now reading ${email}`);
  } catch (err) {
    toast(err.message, 'error');
    $('#account-email').textContent = state.account?.email || '';
  }
}

function showAddAccount() {
  toggleAccountMenu(false);
  showWelcome({ adding: true });
}

$('#account').addEventListener('click', (e) => {
  e.stopPropagation();
  toggleAccountMenu();
});
$('#account-menu').addEventListener('click', (e) => {
  const b = e.target.closest('.acct');
  if (!b) return;
  if (b.dataset.add) showAddAccount();
  else switchAccount(b.dataset.email);
});
document.addEventListener('click', (e) => {
  if (!$('#account-menu').hidden && !e.target.closest('.account-wrap')) toggleAccountMenu(false);
});
$('#account-list').addEventListener('click', (e) => {
  const b = e.target.closest('[data-email]');
  if (b) switchAccount(b.dataset.email);
});
$('#add-account-btn').addEventListener('click', showAddAccount);
$('#welcome-back').addEventListener('click', () => enterOffice());
api.on('app:switched', () => {
  if (!$('#office').hidden || !$('#lockscreen').hidden || !$('#missing').hidden) enterOffice();
});

function showOnly(id) {
  for (const el of ['#welcome', '#office', '#lockscreen', '#missing']) $(el).hidden = el !== id;
  $('#search-wrap').hidden = id !== '#office';
}

function showLocked() {
  closeCompose({ keep: true });
  closeViewer();
  state.letter = null;
  state.selectedUid = null;
  showOnly('#lockscreen');
  $('#brand-tag').textContent = 'sealed';
  $('#unlock-error').textContent = '';
  const input = $('#unlock-form').password;
  input.value = '';
  setTimeout(() => input.focus(), 50);
}

function showMissing(text) {
  showOnly('#missing');
  $('#brand-tag').textContent = '';
  $('#missing-text').textContent = text;
}

function showWelcome({ adding = false } = {}) {
  showOnly('#welcome');
  $('#office').hidden = true;
  $('#search-wrap').hidden = true;
  $('#welcome').hidden = false;
  $('#brand-tag').textContent = '';
  $('#welcome-back').hidden = !adding;
  $('#welcome-title').textContent = adding ? 'Add another post box' : 'Open your post box';
  $('#demo-btn').hidden = adding;
  $('#welcome-use-folder').parentElement.hidden = adding;
  const form = $('#sign-in-form');
  if (adding) {
    form.email.value = '';
    form.password.value = '';
    $('#sign-in-error').textContent = '';
    form.name.value = state.account?.name || '';
    setTimeout(() => form.email.focus(), 50);
  }
}

async function enterOffice() {
  state.account = await api.state();
  if (state.account.look) applyLook(state.account.look);
  if (state.account.locked) return showLocked();
  if (state.account.storageError && !state.account.demo) return showMissing(state.account.storageError);
  showOnly('#office');
  $('#brand-tag').textContent = state.account.demo ? 'demo' : '';
  renderAccounts();
  $('#sign-out-btn').textContent = state.account.demo ? 'Leave the demo' : 'Sign out';
  setStatus(state.account.online !== false || state.account.demo);
  showMail();
  renderSync(null);
  if (!state.account.demo) api.getSettings().then((s) => { state.settings = s; renderSync(s.storage); }).catch(() => {});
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

/** The unread count by a folder's name (Spam's can be switched off in Settings). */
function countBadge(f) {
  const n = f.id === 'spam' && state.look.hideSpamCount ? 0 : f.unread;
  return `<span class="count ${n ? '' : 'zero'}">${n || '·'}</span>`;
}

function renderFolders() {
  $('#folders').innerHTML = state.folders
    .map((f) => `
      <button class="folder ${state.view === 'mail' && f.id === state.folderId ? 'active' : ''}" data-folder="${f.id}">
        ${icon(f.id)}<span>${esc(f.name)}</span><span class="dots"></span>
        ${countBadge(f)}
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
const PC_ICON = '<svg viewBox="0 0 24 24" aria-hidden="true"><rect x="3" y="4.5" width="18" height="11.5" rx="1.8"/><path d="M9 20 H15 M12 16 V20"/></svg>';
// "always kept": the same screen, with a pin through it
const PC_KEPT_ICON = '<svg viewBox="0 0 24 24" aria-hidden="true"><rect x="3" y="4.5" width="18" height="11.5" rx="1.8"/><path d="M9 20 H15 M12 16 V20"/><circle cx="12" cy="8.6" r="2.3" fill="currentColor"/><path d="M12 10.9 V13.6"/></svg>';
const NO_COURIER_PIC = '<svg viewBox="0 0 64 50" width="64" height="50" aria-hidden="true"><g fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round" stroke-linecap="round" opacity=".75"><rect x="12" y="13" width="40" height="27" rx="2.5"/><path d="M13 15 L32 29 L51 15"/></g><circle cx="32" cy="29" r="4.2" fill="#a8352a"/></svg>';
const CLOUD_ICON = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M7 18.5 H17.5 a4 4 0 0 0 .4 -8 a6 6 0 0 0 -11.6 1.4 A3.4 3.4 0 0 0 7 18.5 Z"/></svg>';

async function loadList({ reset = false, page = 0, quiet = false } = {}) {
  const token = ++state.listToken;
  if (reset) {
    state.page = 0;
    state.messages = [];
    if (!quiet) $('#envelopes').innerHTML = '<p class="loading-note">Sorting the post…</p>';
  }
  const turning = page !== state.page;
  state.loadingList = true;
  try {
    const res = await api.list(state.folderId, page, state.query);
    if (token !== state.listToken) return;
    state.page = page;
    state.total = res.total;
    state.pageSize = res.pageSize;
    state.copying = !!res.copying;
    state.messages = res.messages;
    // A quiet refresh (the copy filling in) shouldn't replay the dealing animation.
    $('#envelopes').classList.toggle('quiet', quiet && !reset);
    renderList();
    if (turning) $('#envelopes').scrollTop = 0;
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
  // the whole folder's count, not just this page's
  const unread = state.folders.find((f) => f.id === state.folderId)?.unread ?? state.messages.filter((m) => !m.seen).length;
  $('#folder-sub').textContent = state.query
    ? `${state.total} ${state.total === 1 ? 'letter' : 'letters'} found in ${folderName(state.folderId)}`
    : state.total === 0
      ? (state.copying ? 'On its way from Gmail…' : 'Nothing here yet')
      : unread
        ? `${unread.toLocaleString()} still sealed, ${state.total.toLocaleString()} in all`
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
  renderPager();
}

// "Letters 41–80 of 8,371" with page buttons, under the stack
function renderPager() {
  const foot = $('#stack-foot');
  const pages = Math.max(1, Math.ceil(state.total / state.pageSize));
  if (pages <= 1) {
    foot.innerHTML = '';
    return;
  }
  const p = state.page;
  const first = p * state.pageSize + 1;
  const last = Math.min(state.total, (p + 1) * state.pageSize);
  const btn = (to, label, title, off) =>
    `<button class="pager-btn" type="button" data-page="${to}" title="${title}" aria-label="${title}" ${off ? 'disabled' : ''}>${label}</button>`;
  foot.innerHTML = `
    <nav class="pager" aria-label="Pages of letters">
      ${btn(0, '«', 'Newest letters', p === 0)}
      ${btn(p - 1, '‹', 'Newer letters', p === 0)}
      <span class="pager-where">
        <span class="pager-range">${first.toLocaleString()}–${last.toLocaleString()} of ${state.total.toLocaleString()}</span>
        <span class="pager-page">page <input class="pager-input" type="text" inputmode="numeric" value="${p + 1}" aria-label="Page number"> of ${pages.toLocaleString()}</span>
      </span>
      ${btn(p + 1, '›', 'Older letters', p >= pages - 1)}
      ${btn(pages - 1, '»', 'Oldest letters', p >= pages - 1)}
    </nav>`;
}

function goToPage(n) {
  const pages = Math.max(1, Math.ceil(state.total / state.pageSize));
  const page = Math.max(0, Math.min(pages - 1, n));
  if (page !== state.page) loadList({ page });
  else renderPager();
}

// "your 1 year setting", for tooltips
function keepPeriodText() {
  const d = Number(state.settings?.keepDays ?? 365);
  if (!d) return 'your keep setting';
  const label = d % 365 === 0 ? `${d / 365} year${d === 365 ? '' : 's'}` : d % 30 === 0 ? `${d / 30} month${d === 30 ? '' : 's'}` : `${d} days`;
  return `your ${label} setting`;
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
      <div class="env-from">${esc(tidy(name))}</div>
      <div class="env-subject">${esc(tidy(m.subject))}</div>
      <div class="env-meta">
        <span>${esc(listDate(m.date))}</span>
        ${state.account?.demo ? '' : m.kept
          ? (m.pinned
            ? `<span class="kept here pinned" title="Always kept on this PC: you chose to keep it, so it stays whatever its age">${PC_KEPT_ICON}</span>`
            : `<span class="kept here" title="Saved on this PC (it's within ${keepPeriodText()})">${PC_ICON}</span>`)
          : `<span class="kept away" title="Not saved on this computer: only its envelope is listed here, and opening it fetches it from Gmail">${CLOUD_ICON}Gmail only</span>`}
        ${m.flagged ? '<svg class="env-star" viewBox="0 0 24 24" aria-label="Starred"><path d="M12 3.2 L14.6 8.8 L20.7 9.4 L16.1 13.5 L17.5 19.6 L12 16.5 L6.5 19.6 L7.9 13.5 L3.3 9.4 L9.4 8.8 Z"/></svg>' : ''}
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
  const b = e.target.closest('.pager-btn');
  if (b && !b.disabled) goToPage(Number(b.dataset.page));
});
$('#stack-foot').addEventListener('keydown', (e) => {
  if (!e.target.classList.contains('pager-input')) return;
  if (e.key === 'Enter') { e.preventDefault(); goToPage(Number(e.target.value.replace(/[^0-9]/g, '')) - 1); }
  else if (e.key === 'Escape') { e.target.value = String(state.page + 1); e.target.blur(); }
});
$('#stack-foot').addEventListener('focusout', (e) => {
  if (e.target.classList.contains('pager-input')) e.target.value = String(state.page + 1);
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
  if (uid !== state.selectedUid) sfx.paper();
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

  const parts = splitThread(l);
  const main = parts[0] || { text: l.text };
  const earlier = parts.slice(1);
  const summary = state.messages.find((m) => m.uid === l.uid);
  const kept = state.account?.demo ? null : (summary?.kept ?? null);
  const pinned = !!summary?.pinned;

  view.innerHTML = `
    <div class="stamps-row">
      <button class="ink-stamp" data-act="reply" title="Reply (R)">${stampIcon('reply')}Reply</button>
      <button class="ink-stamp" data-act="replyAll" title="Reply to everyone (A)">${stampIcon('replyAll')}Reply all</button>
      <button class="ink-stamp" data-act="forward" title="Forward (F)">${stampIcon('forward')}Forward</button>
      <button class="ink-stamp ${l.flagged ? 'on' : ''}" data-act="star" title="${l.flagged ? 'Starred. Click to unstar (S)' : 'Star this letter (S)'}">${stampIcon('star')}${l.flagged ? 'Starred' : 'Star'}</button>
      ${state.folderId === 'inbox' ? `<button class="ink-stamp" data-act="archive" title="File it away (E)">${stampIcon('archive')}File away</button>` : ''}
      ${inTrash || state.folderId === 'spam'
        ? `<button class="ink-stamp" data-act="restore" title="Back to the inbox">${stampIcon('inbox')}Back to inbox</button>`
        : `<button class="ink-stamp red" data-act="trash" title="Into the bin (Delete)">${stampIcon('trash')}Bin</button>`}
      <button class="ink-stamp" data-act="unread" title="Reseal (U)">${stampIcon('unread')}Reseal</button>
      ${kept === null ? '' : `<button class="ink-stamp ${pinned ? 'on' : ''}" data-act="keep" title="${pinned ? 'Always kept on this PC whatever its age. Click to hand it back to your keep setting' : 'Always keep this letter on this PC, even once it’s older than your keep setting'}">${stampIcon('keep')}${pinned ? 'Always kept' : 'Always keep'}</button>`}
    </div>
    <div class="sheet">
      <div class="folds" aria-hidden="true"></div>
      <div class="sheet-postmark" aria-hidden="true">MY MAILBOX<br>${d.getDate()} ${MONTHS[d.getMonth()].toUpperCase()} ${d.getFullYear()}<br>${hm(d)}</div>
      <h1 class="sheet-subject">${esc(tidy(l.subject))}</h1>
      <dl class="sheet-head">
        <dt>From</dt><dd>${people([l.from])}</dd>
        ${l.to.length ? `<dt>To</dt><dd>${people(l.to)}</dd>` : ''}
        ${l.cc.length ? `<dt>Cc</dt><dd>${people(l.cc)}</dd>` : ''}
        ${l.replyTo?.length && l.replyTo[0].address !== l.from.address ? `<dt>Reply to</dt><dd>${people(l.replyTo)}</dd>` : ''}
        <dt>Sent</dt><dd>${esc(longDate(l.date))}</dd>
      </dl>
      ${kept === null ? '' : kept
        ? (pinned ? `<div class="kept-note here">${PC_KEPT_ICON}Always kept on this PC: your keep setting won’t clear it</div>` : '')
        : `<div class="kept-note">${CLOUD_ICON}Not saved on this PC: read from Gmail just now (it’s older than your keep setting, or still being copied). <button class="link-btn small" data-act="keep">Always keep it here</button></div>`}
      ${l.warnings?.length ? `<div class="warnings" role="note">${l.warnings.map((w) => `<p>${esc(w)}</p>`).join('')}</div>` : ''}
      ${hasRemote && !state.showImages ? `<div class="images-note">Pictures from the sender are tucked away, so they can’t tell you opened this. <button class="link-btn small" data-act="images">Show them</button></div>` : ''}
      <div class="letter-body" data-part="0"></div>
      ${l.attachments.length ? `<div class="tags">${l.attachments.map((a) => `
        <button class="tag ${a.risky ? 'risky' : ''}" data-attachment="${a.index}" title="${a.risky ? 'Careful: this kind of file can run programs' : `Look at ${esc(a.filename)}`}">
          <b>${esc(a.filename)}</b><span>${esc(formatSize(a.size))} · ${a.risky ? 'careful!' : 'look'}</span>
        </button>`).join('')}</div>` : ''}
    </div>
    ${earlier.length ? `
      <section class="thread-earlier">
        <div class="thread-label">earlier in this conversation · ${earlier.length} ${earlier.length === 1 ? 'letter' : 'letters'}</div>
        ${earlier.map((p, i) => `
          <article class="sheet earlier">
            <header class="earlier-head">
              <b>${esc(tidy(p.from?.name || p.from?.address || 'Earlier letter'))}</b>
              ${p.from?.name && p.from?.address ? `<span>&lt;${esc(p.from.address)}&gt;</span>` : ''}
              <span class="when">${esc(p.date || '')}</span>
            </header>
            <div class="letter-body" data-part="${i + 1}"></div>
          </article>`).join('')}
      </section>` : ''}`;

  $$('.letter-body', view).forEach((body) => {
    const part = parts[Number(body.dataset.part)] || main;
    if (part.html !== undefined) body.append(htmlFrame(part.html, state.showImages));
    else body.innerHTML = `<div class="letter-text">${textToHtml(part.text)}</div>`;
  });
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
    <meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'none'; img-src ${imgSrc}; style-src 'unsafe-inline'; font-src 'self' data:; media-src 'none'; form-action 'none'; base-uri 'none'; frame-src 'none'; object-src 'none'">
    <meta name="referrer" content="no-referrer">
    <style>
      @font-face { font-family: "Lora"; src: url("fonts/lora-latin-400-normal.woff2") format("woff2"); }
      html, body { margin: 0; padding: 0; background: transparent; color: var(--mm-ink, #33251b); font: 16px/1.65 "Lora", Georgia, serif; overflow: hidden; word-wrap: break-word; }
      img { max-width: 100%; height: auto; }
      table { max-width: 100% !important; }
      a { color: var(--mm-wax, #a8352a); }
      html, body { height: auto !important; min-height: 0 !important; }
      ${showImages ? '' : 'img:not([src^="data:"]) { visibility: hidden; }'}
      blockquote { margin: 0 0 0 4px; padding-left: 12px; border-left: 2px solid rgba(111,68,40,.25); color: #7a6250; }
      /* "External email" warning banners added by mail servers, redrawn as a note in the margin */
      .mm-notice { background: var(--mm-note-bg, rgba(111,68,40,.06)) !important; border: 0 !important; border-radius: 3px !important;
        box-shadow: inset 3px 0 0 var(--mm-wax, #a8352a) !important; padding: 6px 12px 6px 15px !important; margin: 0 0 14px !important; width: 100% !important; box-sizing: border-box; }
      .mm-notice, .mm-notice * { color: var(--mm-ink-soft, #6a5442) !important; font-family: "Lora", Georgia, serif !important;
        font-size: 13.5px !important; font-style: italic; line-height: 1.5 !important; }
      .mm-notice * { background: transparent !important; border-color: transparent !important; padding: 0 !important; }
      .mm-notice a { color: var(--mm-wax, #a8352a) !important; }
      table.mm-notice, table.mm-notice > tbody, table.mm-notice tr, table.mm-notice td { display: block !important; }
    </style></head><body>${html}</body></html>`;
  frame.addEventListener('load', () => {
    const doc = frame.contentDocument;
    if (!doc) return;
    // Size the frame to the letter. Many newsletters size a wrapper to the window
    // (min-height:100vh, height:100%), and in a frame that grows to fit, "the window" is the
    // frame itself: each fit made the wrapper taller and the letter grew forever. So measure
    // with the frame collapsed to nothing, where those wrappers have no height to borrow,
    // then set the real height before anything is drawn. The reading pane's scroll is kept.
    let queued = false;
    const fit = () => {
      if (queued) return;
      queued = true;
      requestAnimationFrame(() => {
        queued = false;
        const pane = frame.closest('.desk');
        const top = pane?.scrollTop;
        const was = frame.style.height;
        frame.style.height = '0px';
        const want = Math.ceil(doc.body?.scrollHeight || doc.documentElement.scrollHeight) + 4;
        frame.style.height = Math.abs(want - (parseFloat(was) || 0)) > 2 ? `${want}px` : was;
        if (pane && pane.scrollTop !== top) pane.scrollTop = top;
      });
    };
    themeFrame(frame);
    markNotices(doc);
    frameContextMenu(frame, doc);
    fit();
    if (doc.body) new ResizeObserver(fit).observe(doc.body);
    doc.querySelectorAll('img').forEach((img) => img.addEventListener('load', fit));
    doc.addEventListener('click', (e) => {
      const a = e.target.closest && e.target.closest('a[href]');
      if (!a) return;
      e.preventDefault();
      followLink(a.getAttribute('href'), a.textContent);
    });
  });
  return frame;
}

// Copy the app's theme colours into a letter frame (and again whenever the theme changes).
function themeFrame(frame) {
  const root = frame.contentDocument?.documentElement;
  if (!root) return;
  const cs = getComputedStyle(document.documentElement);
  const v = (name) => cs.getPropertyValue(name).trim();
  root.style.setProperty('--mm-ink', v('--ink'));
  root.style.setProperty('--mm-ink-soft', v('--ink-soft'));
  root.style.setProperty('--mm-wax', v('--wax'));
  root.style.setProperty('--mm-note-bg', document.documentElement.dataset.theme === 'fantasy' ? 'rgba(70,32,8,.1)' : 'rgba(111,68,40,.06)');
}

// Mail servers often stick a bright yellow "External email / be careful" banner on top.
// Find those (by their wording, or a pale warning-coloured box near the top) and mark them,
// so the frame's own style can redraw them to match the theme. The text stays as it is.
const NOTICE_WORDS = /\b(external (email|sender|message)|outside (of )?(your|the) organi[sz]ation|caution|report[- ]?phishing|report message|suspicious|do not click links)\b/i;
function markNotices(doc) {
  const body = doc.body;
  if (!body) return;
  const isWarmPale = (el) => {
    const m = doc.defaultView.getComputedStyle(el).backgroundColor.match(/\d+(\.\d+)?/g);
    if (!m || (m[3] !== undefined && Number(m[3]) < 0.3)) return false;
    const [r, g, b] = m.map(Number);
    // light yellows, creams and oranges: red and green high, blue clearly lower
    return r > 200 && g > 170 && b < g - 25;
  };
  const candidates = [...body.querySelectorAll('div, table, td, p')].slice(0, 60);
  for (const el of candidates) {
    if (el.closest('.mm-notice')) continue;
    const text = (el.textContent || '').trim();
    if (!text || text.length > 400) continue;
    if (NOTICE_WORDS.test(text) && (isWarmPale(el) || el.matches('table, div') && el.getAttribute('style'))) {
      // mark the outermost box that is still just the banner
      let box = el;
      while (box.parentElement && box.parentElement !== body && (box.parentElement.textContent || '').trim().length <= text.length + 20) box = box.parentElement;
      box.classList.add('mm-notice');
    }
  }
}

function hostOf(url) {
  try { return new URL(url).hostname.toLowerCase().replace(/^www\./, ''); } catch { return ''; }
}

/** A link is suspicious if its text names a different site than it goes to, or the site hides behind an address or look-alike letters. */
function linkWorry(href, text) {
  const host = hostOf(href);
  if (!host) return null;
  if (/^\d{1,3}(\.\d{1,3}){3}$/.test(host) || host.startsWith('[')) return `This link goes to a bare internet address (${host}), not a named website.`;
  if (host.split('.').some((p) => p.startsWith('xn--'))) return `This link goes to ${host}, a site name written with unusual letters that can imitate a familiar one.`;
  const shown = (text || '').trim().match(/^(?:https?:\/\/)?((?:[a-z0-9-]+\.)+[a-z]{2,})(?:[\/:?#]\S*)?$/i);
  if (shown) {
    const said = shown[1].toLowerCase().replace(/^www\./, '');
    const base = (h) => h.split('.').slice(-2).join('.');
    if (base(said) !== base(host)) return `This link says “${said}” but really goes to ${host}.`;
  }
  return null;
}

function followLink(href, text = '') {
  if (!href) return;
  if (href.startsWith('mailto:')) return openCompose(fromMailto(href));
  if (!/^https?:\/\//i.test(href)) return;
  const worry = linkWorry(href, text);
  if (worry && !confirm(`${worry}\n\nOpen it in your browser anyway?`)) return;
  api.openLink(href).catch((err) => toast(err.message, 'error'));
}

$('#letter-view').addEventListener('click', async (e) => {
  const a = e.target.closest('.letter-text a');
  if (a) {
    e.preventDefault();
    return followLink(a.getAttribute('href'));
  }
  const tag = e.target.closest('[data-attachment]');
  if (tag) return openViewer(Number(tag.dataset.attachment));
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
        sfx.tick();
        await api.setFlag(state.folderId, uid, 'starred', on);
        l.flagged = on;
        const m = state.messages.find((m) => m.uid === uid);
        if (m) m.flagged = on;
        renderList();
        renderLetter();
        return toast(on ? 'Starred' : 'Unstarred');
      }
      case 'keep': {
        const m = state.messages.find((m) => m.uid === uid);
        const on = !m?.pinned;
        sfx.seal();
        await api.keepLetter(state.folderId, uid, on);
        if (m) {
          m.pinned = on;
          if (on) m.kept = true;
          else {
            const days = state.settings?.keepDays ?? 365;
            m.kept = days === 0 || Date.now() - new Date(m.date).getTime() < days * 86400e3;
          }
        }
        renderList();
        renderLetter();
        return toast(on ? 'Always kept on this PC: it stays even once it’s older than your keep setting' : 'Back to your keep setting');
      }
      case 'unread': {
        sfx.seal();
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
        if (act === 'trash') sfx.crumple(); else sfx.whoosh();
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
  sfx.paper();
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
  setTimeout(() => warmSend({ form, scene: $('#send-scene'), courier: state.look.courier }), 400);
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
  const firstTo = form.to.value.split(/[,;]/)[0].trim().replace(/<.*>/, '').replace(/"/g, '').trim();
  try {
    const sending = api.send({
      to: form.to.value,
      cc: form.cc.value,
      bcc: form.bcc.value,
      subject: form.subject.value,
      text: form.text.value,
      inReplyTo: state.draft?.inReplyTo || null,
      references: state.draft?.references || [],
      attachments: (state.draft?.attachments || []).map((f) => f.path),
    });
    await playSend({
      form, backdrop: $('#compose'), scene: $('#send-scene'),
      courier: state.look.courier, flyFrom: state.look.flyFrom,
      to: firstTo, subject: form.subject.value, sending,
    });
    closeCompose({ keep: false });
    form.getAnimations().forEach((a) => a.cancel());
    toast('Sealed and sent. Off it flies!');
    if (OUTGOING.has(state.folderId)) loadList({ reset: true, quiet: true });
  } catch (err) {
    form.getAnimations().forEach((a) => a.cancel());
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
  if (!$('#viewer').hidden) {
    if (e.key === 'Escape') closeViewer();
    else if (e.key === 'ArrowLeft') stepViewer(-1);
    else if (e.key === 'ArrowRight') stepViewer(1);
    return;
  }
  const composing = !$('#compose').hidden;
  if (e.key === 'Escape' && composing) return closeCompose();
  if ((e.ctrlKey || e.metaKey) && e.key === 'Enter' && composing) return $('#compose-form').requestSubmit();
  if ((e.ctrlKey || e.metaKey) && !e.altKey && /^[1-9]$/.test(e.key) && !composing && !$('#office').hidden) {
    const a = (state.account?.accounts || [])[Number(e.key) - 1];
    if (a) {
      e.preventDefault();
      switchAccount(a.email);
    }
    return;
  }
  if (composing || $('#office').hidden || state.view !== 'mail' && e.key !== ',') return;
  if (e.target.closest?.('input, textarea')) return;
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
  refreshTimer = setTimeout(async () => {
    loadFolders();
    await loadList({ page: state.page, quiet: true });
    checkDone();
  }, 300);
});

// The refresh button: asks Gmail now, and spins until the list has been brought up to date.
let checking = null;
function checkDone(offline = false) {
  if (!checking) return;
  const { started, timer } = checking;
  checking = null;
  clearTimeout(timer);
  // Spin a moment at least, so a quick answer still reads as "checked".
  setTimeout(() => {
    $('#refresh-btn').classList.remove('busy');
    $('#refresh-btn').disabled = false;
    if (offline) toast('Gmail can’t be reached right now; showing what’s on this computer.', 'error');
  }, Math.max(0, 700 - (performance.now() - started)));
}
$('#refresh-btn').addEventListener('click', async () => {
  if (checking) return;
  const btn = $('#refresh-btn');
  btn.classList.add('busy');
  btn.disabled = true;
  checking = { started: performance.now(), timer: setTimeout(() => checkDone(), 20000) };
  try {
    await api.refresh(state.folderId);
  } catch (err) {
    checkDone();
    toast(err.message, 'error');
  }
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
  // a period chosen before the list changed (say 5 years) stays as it was, shown as its own choice
  const keep = $('#set-keep');
  if (![...keep.options].some((o) => o.value === String(s.keepDays))) {
    const d = s.keepDays;
    const label = d % 365 === 0 ? `${d / 365} years` : d % 30 === 0 ? `${d / 30} months` : `${d} days`;
    keep.add(new Option(label, String(d)), [...keep.options].find((o) => o.value === '0' || Number(o.value) > d) || null);
  }
  keep.value = String(s.keepDays);
  $('#set-chirp').checked = !!s.chirp;
  if (s.look) applyLook({ ...s.look, flyFrom: s.flyFrom });
  markChoice('#set-theme', state.look.theme);
  markChoice('#set-courier', s.courier || 'robin');
  markChoice('#set-fly-from', s.flyFrom || 'left');
  markChoice('#set-perch', s.perch || 'right');
  $('#set-rounded').checked = state.look.rounded !== false;
  $('#set-emoji').checked = !!state.look.stripEmoji;
  $('#set-spam-count').checked = !state.look.hideSpamCount;
  $('#set-sounds').checked = state.look.sounds !== false;
  $$('.courier-pic').forEach((el) => {
    if (!el.firstChild) el.innerHTML = el.dataset.courier === 'none' ? NO_COURIER_PIC : courierSVG(el.dataset.courier, { withLetter: true, uid: `pick-${el.dataset.courier}` });
  });
  courierOptions(state.look.courier);
  $('#set-folder').textContent = s.folder || '';
  $('#set-default-folder').hidden = !s.customFolder;
  for (const id of ['#set-move-folder', '#set-export', '#set-import']) $(id).disabled = s.demo;
  $('#lock-card').hidden = s.demo;
  $('#lock-off').hidden = !!s.lockSet;
  $('#lock-on').hidden = !s.lockSet;
  // an idle time picked before this list (say an hour) stays, shown as its own choice
  const after = $('#lock-after');
  const mins = Number(s.lockAfter ?? 15);
  if (![...after.options].some((o) => Number(o.value) === mins)) {
    const label = mins % 60 === 0 ? `${mins / 60} hour${mins === 60 ? '' : 's'}` : `${mins} minutes`;
    after.add(new Option(label, String(mins)), [...after.options].find((o) => Number(o.value) > mins) || null);
  }
  after.value = String(mins);
  $('#lock-on-start').checked = s.lockOnStart !== false;
  $('#lock-on-min').checked = !!s.lockOnMinimize;
  $('#lock-on-hide').checked = !!s.lockOnHide;
  $('#lock-start-note').hidden = s.lockOnStart !== false;
  $('#lock-status').textContent = s.sealed ? 'Everything here is sealed.' : '';
  $('#lock-error').textContent = '';
  for (const id of ['#lock-new', '#lock-new2', '#lock-old', '#lock-change']) $(id).value = '';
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

// A question on a card in the app's own style. Resolves to the chosen button's value (null on Esc).
function askCard({ title, text, choices }) {
  return new Promise((resolve) => {
    const back = document.createElement('div');
    back.className = 'ask-backdrop';
    back.innerHTML = `<div class="ask-card" role="alertdialog" aria-modal="true" aria-labelledby="ask-title" aria-describedby="ask-text">
      <h3 id="ask-title">${esc(title)}</h3>
      <p id="ask-text">${text}</p>
      <div class="ask-choices">${choices.map((c, i) =>
        `<button type="button" class="${c.kind === 'link' ? 'link-btn small' : 'paper-btn'}${c.kind === 'danger' ? ' danger' : ''}" data-i="${i}">${esc(c.label)}</button>`).join('')}</div>
    </div>`;
    const done = (v) => {
      removeEventListener('keydown', onKey, true);
      back.classList.add('out');
      setTimeout(() => back.remove(), 180);
      resolve(v);
    };
    const onKey = (e) => {
      if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); done(null); }
    };
    addEventListener('keydown', onKey, true);
    back.addEventListener('click', (e) => {
      const b = e.target.closest('button[data-i]');
      if (b) done(choices[Number(b.dataset.i)].value);
      else if (e.target === back) done(null);
    });
    document.body.append(back);
    back.querySelector('button')?.focus();
  });
}

const sizeText = (bytes) => (bytes >= 1e9 ? `${(bytes / 1e9).toFixed(1)} GB` : `${Math.max(1, Math.round(bytes / 1e6))} MB`);

$('#set-keep').addEventListener('change', async (e) => {
  const sel = e.target;
  const days = Number(sel.value);
  const label = sel.selectedOptions[0].textContent.toLowerCase();
  const prev = Number(state.settings?.keepDays ?? 365);
  const shorter = days !== 0 && (prev === 0 || days < prev);
  const revert = () => (sel.value = String(prev));
  if (shorter) {
    let beyond = { count: 0, bytes: 0 };
    try { beyond = await api.lettersBeyond(days); } catch {}
    if (beyond.count > 0) {
      const n = beyond.count.toLocaleString();
      const choice = await askCard({
        title: 'Remove older letters from this PC?',
        text: `Saving only the last ${esc(label)} removes <b>${n} saved letter${beyond.count === 1 ? '' : 's'}</b> (${sizeText(beyond.bytes)}) from this PC.
          They stay in Gmail and still open from there; letters you kept by hand stay here.<br><br>
          You can make a backup of everything first.`,
        choices: [
          { label: 'Make a backup first…', value: 'backup' },
          { label: 'Remove them', value: 'go', kind: 'danger' },
          { label: 'Cancel', value: null, kind: 'link' },
        ],
      });
      if (!choice) return revert();
      if (choice === 'backup') {
        try {
          const file = await api.exportBackup();
          if (!file) return revert(); // backup cancelled: change nothing
          toast(`Backup saved: ${file.split(/[\\/]/).pop()}`);
        } catch (err) {
          toast(err.message, 'error');
          return revert();
        }
      }
    }
  }
  if (state.settings) state.settings.keepDays = days;
  saveSetting({ keepDays: days }, days ? `Saving the last ${label} of letters on this PC` : 'Saving every letter on this PC');
});

$('#set-chirp').addEventListener('change', (e) => saveSetting({ chirp: e.target.checked }, e.target.checked ? 'The bird will chirp' : 'The bird will arrive quietly'));
$('#set-autostart').addEventListener('change', (e) => saveSetting({ autostart: e.target.checked }, ON_LINUX ? (e.target.checked ? 'My Mailbox will start when you log in' : 'My Mailbox won’t start when you log in')
  : e.target.checked ? 'My Mailbox will start with Windows' : 'My Mailbox won’t start with Windows'));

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

function markChoice(group, value) {
  $$(`${group} [data-value]`).forEach((b) => {
    const on = b.dataset.value === value;
    b.classList.toggle('on', on);
    b.setAttribute('aria-checked', on);
  });
}

// ------------------------------------------------------------------------------------------
// Right-click menu: our own, in the theme, instead of the browser's (Back, Refresh, Print...).
// What's in it depends on what you clicked: a letter in the stack, a link, selected text, or
// a text box.
// ------------------------------------------------------------------------------------------

const ctx = document.createElement('div');
ctx.className = 'ctx-menu';
ctx.setAttribute('role', 'menu');
ctx.hidden = true;
document.body.append(ctx);
let ctxItems = [];
let ctxActive = -1;

function closeCtx() {
  if (ctx.hidden) return;
  ctx.hidden = true;
  ctxItems = [];
}

function showCtx(items, x, y) {
  items = items.filter(Boolean);
  // drop leading, trailing and doubled separators
  items = items.filter((it, i, a) => it !== '-' || (i > 0 && i < a.length - 1 && a[i - 1] !== '-'));
  if (!items.length) return closeCtx();
  ctxItems = items;
  ctxActive = -1;
  ctx.innerHTML = items.map((it, i) => it === '-'
    ? '<div class="ctx-sep" role="separator"></div>'
    : `<button type="button" class="ctx-item${it.danger ? ' danger' : ''}" role="menuitem" data-i="${i}" ${it.disabled ? 'disabled' : ''}>
         <span>${esc(it.label)}</span>${it.keys ? `<kbd>${esc(it.keys)}</kbd>` : ''}</button>`).join('');
  ctx.hidden = false;
  const w = ctx.offsetWidth, h = ctx.offsetHeight;
  ctx.style.left = `${Math.max(6, Math.min(x, innerWidth - w - 8))}px`;
  ctx.style.top = `${Math.max(6, Math.min(y + h > innerHeight - 8 ? y - h : y, innerHeight - h - 8))}px`;
  sfx.tick();
}

ctx.addEventListener('mousedown', (e) => e.preventDefault()); // keep the selection / caret
ctx.addEventListener('click', (e) => {
  const b = e.target.closest('.ctx-item');
  if (!b || b.disabled) return;
  const it = ctxItems[Number(b.dataset.i)];
  closeCtx();
  Promise.resolve().then(it.run).catch((err) => toast(err.message, 'error'));
});
ctx.addEventListener('mousemove', (e) => {
  const b = e.target.closest('.ctx-item');
  if (b) b.focus({ preventScroll: true });
});
document.addEventListener('mousedown', (e) => { if (!ctx.hidden && !ctx.contains(e.target)) closeCtx(); }, true);
addEventListener('blur', closeCtx);
addEventListener('resize', closeCtx);
document.addEventListener('scroll', closeCtx, true);
document.addEventListener('keydown', (e) => {
  if (ctx.hidden) return;
  const buttons = [...ctx.querySelectorAll('.ctx-item:not(:disabled)')];
  if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); closeCtx(); }
  else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
    e.preventDefault();
    const i = buttons.indexOf(document.activeElement);
    const next = e.key === 'ArrowDown' ? (i + 1) % buttons.length : (i <= 0 ? buttons.length - 1 : i - 1);
    buttons[next]?.focus();
  }
}, true);

async function copyText(text) {
  await navigator.clipboard.writeText(text);
}

// Menus for the different things you can right-click on.
function editMenu(field) {
  const isPw = field.type === 'password';
  const hasSel = field.selectionStart !== field.selectionEnd;
  const readOnly = field.readOnly || field.disabled;
  return [
    { label: 'Undo', keys: 'Ctrl+Z', run: () => { field.focus(); document.execCommand('undo'); }, disabled: readOnly },
    '-',
    !isPw && { label: 'Cut', keys: 'Ctrl+X', run: () => { field.focus(); document.execCommand('cut'); }, disabled: !hasSel || readOnly },
    !isPw && { label: 'Copy', keys: 'Ctrl+C', run: () => { field.focus(); document.execCommand('copy'); }, disabled: !hasSel },
    { label: 'Paste', keys: 'Ctrl+V', disabled: readOnly, run: async () => {
      const text = await api.clipboardText();
      field.focus();
      if (text) document.execCommand('insertText', false, text);
    } },
    '-',
    { label: 'Select all', keys: 'Ctrl+A', run: () => { field.focus(); field.select(); } },
  ];
}

function linkMenu(a) {
  const href = a.getAttribute('href') || '';
  const mail = href.startsWith('mailto:') ? decodeURIComponent(href.slice(7).split('?')[0]) : '';
  return [
    mail
      ? { label: `Write to ${mail}`, run: () => openCompose({ to: mail }) }
      : { label: 'Open link', run: () => followLink(href, a.textContent) },
    { label: mail ? 'Copy address' : 'Copy link address', run: () => copyText(mail || href) },
  ];
}

function letterMenu(uid) {
  const m = state.messages.find((x) => x.uid === uid);
  if (!m) return [];
  const act = (name) => async () => {
    if (state.letter?.uid !== uid) await openLetter(uid);
    return doAction(name);
  };
  const inTrash = state.folderId === 'trash';
  return [
    { label: 'Open', keys: 'Enter', run: () => openLetter(uid) },
    '-',
    { label: 'Reply', keys: 'R', run: act('reply') },
    { label: 'Reply to everyone', keys: 'A', run: act('replyAll') },
    { label: 'Forward', keys: 'F', run: act('forward') },
    '-',
    { label: m.flagged ? 'Unstar' : 'Star', keys: 'S', run: act('star') },
    m.seen && { label: 'Reseal (mark unread)', keys: 'U', run: act('unread') },
    !state.account?.demo && { label: m.pinned ? 'Stop always keeping on this PC' : 'Always keep on this PC', run: act('keep') },
    '-',
    state.folderId === 'inbox' && { label: 'File away', keys: 'E', run: act('archive') },
    inTrash || state.folderId === 'spam'
      ? { label: 'Back to the inbox', run: act('restore') }
      : { label: 'Into the bin', keys: 'Del', danger: true, run: act('trash') },
  ];
}

function selectionMenu(sel) {
  return [{ label: 'Copy', keys: 'Ctrl+C', run: () => copyText(sel) }];
}

document.addEventListener('contextmenu', (e) => {
  e.preventDefault();
  const t = e.target instanceof Element ? e.target : e.target.parentElement;
  const field = t?.closest('input:not([type=checkbox]):not([type=radio]):not([type=button]), textarea');
  const sel = String(getSelection() || '').trim();
  let items = [];
  if (field) items = editMenu(field);
  else if (t?.closest('a[href]')) items = linkMenu(t.closest('a[href]'));
  else if (sel) items = selectionMenu(sel);
  else if (t?.closest('.envelope')) items = letterMenu(Number(t.closest('.envelope').dataset.uid));
  showCtx(items, e.clientX, e.clientY);
});

// The letter itself sits in its own frame: its right-clicks come through here.
function frameContextMenu(frame, doc) {
  doc.addEventListener('contextmenu', (e) => {
    e.preventDefault();
    const r = frame.getBoundingClientRect();
    const t = e.target instanceof doc.defaultView.Element ? e.target : e.target.parentElement;
    const a = t?.closest('a[href]');
    const sel = String(doc.getSelection() || '').trim();
    const items = a ? linkMenu(a) : sel ? selectionMenu(sel) : [{ label: 'Select all', keys: 'Ctrl+A', run: () => doc.execCommand('selectAll') }];
    showCtx(items, r.left + e.clientX, r.top + e.clientY);
  });
  doc.addEventListener('mousedown', closeCtx);
}

// ------------------------------------------------------------------------------------------
// Themed drop-downs. Windows draws a <select>'s open list itself (plain grey and white), so
// each settings <select> gets a paper menu of our own on top. The real <select> stays
// underneath, hidden, and keeps the value: code still reads and sets select.value and listens
// for 'change' exactly as before.
// ------------------------------------------------------------------------------------------

let openPicker = null;

function fancySelect(select) {
  const wrap = document.createElement('span');
  wrap.className = 'pick';
  const btn = document.createElement('button');
  btn.type = 'button';
  btn.className = 'pick-btn';
  btn.setAttribute('aria-haspopup', 'listbox');
  btn.setAttribute('aria-expanded', 'false');
  btn.innerHTML = '<span class="pick-label"></span><svg class="pick-caret" viewBox="0 0 12 8" aria-hidden="true"><path d="M1 1.5 6 6.5 11 1.5"/></svg>';
  const menu = document.createElement('ul');
  menu.className = 'pick-menu';
  menu.setAttribute('role', 'listbox');
  menu.hidden = true;
  select.after(wrap);
  wrap.append(select, btn, menu);
  select.tabIndex = -1;
  select.setAttribute('aria-hidden', 'true');
  select.addEventListener('focus', () => btn.focus());
  const labelText = select.closest('label')?.querySelector('span')?.textContent;
  if (labelText) btn.setAttribute('aria-label', labelText);
  // A click anywhere in the surrounding <label> (an option, the caption) would otherwise also
  // "click" the hidden select and pop up Windows' own plain list.
  select.closest('label')?.addEventListener('click', (e) => {
    if (btn.contains(e.target)) return;
    e.preventDefault();
    if (!menu.contains(e.target)) btn.focus();
  });

  let active = 0;
  const items = () => [...menu.children];
  const build = () => {
    menu.innerHTML = [...select.options].map((o, i) =>
      `<li class="pick-opt" role="option" data-i="${i}" aria-selected="${o.selected}">${esc(o.textContent)}</li>`).join('');
  };
  const sync = () => {
    const o = select.options[select.selectedIndex];
    btn.querySelector('.pick-label').textContent = o ? o.textContent : '';
    items().forEach((li, i) => li.setAttribute('aria-selected', String(i === select.selectedIndex)));
    btn.disabled = select.disabled;
  };
  const highlight = (i) => {
    const list = items();
    active = Math.max(0, Math.min(list.length - 1, i));
    list.forEach((li, j) => li.classList.toggle('active', j === active));
    list[active]?.scrollIntoView({ block: 'nearest' });
  };
  const close = (focus = false) => {
    if (menu.hidden) return;
    menu.hidden = true;
    wrap.classList.remove('open');
    btn.setAttribute('aria-expanded', 'false');
    if (openPicker === close) openPicker = null;
    if (focus) btn.focus();
  };
  const open = () => {
    if (btn.disabled) return;
    openPicker?.();
    build();
    menu.hidden = false;
    wrap.classList.add('open');
    btn.setAttribute('aria-expanded', 'true');
    // open upwards if there isn't room below
    const r = btn.getBoundingClientRect();
    wrap.classList.toggle('up', innerHeight - r.bottom < menu.offsetHeight + 16 && r.top > menu.offsetHeight + 16);
    highlight(select.selectedIndex);
    openPicker = close;
  };
  const choose = (i) => {
    const changed = i !== select.selectedIndex;
    select.selectedIndex = i;
    sync();
    close(true);
    if (changed) select.dispatchEvent(new Event('change', { bubbles: true }));
  };

  btn.addEventListener('click', () => (menu.hidden ? open() : close()));
  btn.addEventListener('keydown', (e) => {
    const isOpen = !menu.hidden;
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      if (!isOpen) return open();
      highlight(active + (e.key === 'ArrowDown' ? 1 : -1));
    } else if (e.key === 'Home' || e.key === 'End') {
      if (!isOpen) return;
      e.preventDefault();
      highlight(e.key === 'Home' ? 0 : items().length - 1);
    } else if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      if (isOpen) choose(active); else open();
    } else if (e.key === 'Escape' && isOpen) {
      e.preventDefault();
      e.stopPropagation();
      close(true);
    } else if (e.key === 'Tab') {
      close();
    }
  });
  menu.addEventListener('mousemove', (e) => {
    const li = e.target.closest('.pick-opt');
    if (li && Number(li.dataset.i) !== active) highlight(Number(li.dataset.i));
  });
  menu.addEventListener('mousedown', (e) => e.preventDefault()); // keep focus on the button
  menu.addEventListener('click', (e) => {
    const li = e.target.closest('.pick-opt');
    if (li) choose(Number(li.dataset.i));
  });

  // Code elsewhere sets select.value and select.disabled directly: follow along.
  const proto = Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value');
  Object.defineProperty(select, 'value', {
    get() { return proto.get.call(this); },
    set(v) { proto.set.call(this, v); sync(); },
  });
  new MutationObserver(sync).observe(select, { attributes: true, attributeFilter: ['disabled'], childList: true, subtree: true });
  build();
  sync();
}

document.addEventListener('mousedown', (e) => {
  if (openPicker && !e.target.closest('.pick')) openPicker();
});
addEventListener('blur', () => openPicker?.());
$$('.settings-card select').forEach(fancySelect);

function onChoice(group, fn) {
  $(group).addEventListener('click', (e) => {
    const b = e.target.closest('[data-value]');
    if (!b) return;
    markChoice(group, b.dataset.value);
    sfx.tick();
    fn(b.dataset.value);
  });
}

onChoice('#set-theme', (theme) => {
  applyLook({ theme });
  saveSetting({ theme }, {
    rustic: 'Rustic: walnut, parchment and wax',
    fantasy: 'Fantasy: iron, war banners and blood-red wax',
  }[theme] || 'Café: cream and latte');
});
// Without a courier the courier's own options mean nothing, so they step aside.
function courierOptions(courier) {
  const none = courier === 'none';
  $('#set-fly-from').closest('.seg-field').hidden = none;
  $('#set-perch').closest('.seg-field').hidden = none;
  $$('.courier-only').forEach((el) => (el.hidden = none));
  $('.no-courier-note').hidden = !none;
}
onChoice('#set-courier', (courier) => {
  applyLook({ courier });
  courierOptions(courier);
  saveSetting({ courier }, {
    eagle: 'An eagle will bring your letters',
    dragon: 'A dragon will bring your letters',
    none: 'No notifications: new mail arrives quietly',
  }[courier] || 'A robin will bring your letters');
});
onChoice('#set-fly-from', (flyFrom) => {
  applyLook({ flyFrom });
  saveSetting({ flyFrom }, `The bird will fly in from the ${flyFrom}`);
});
onChoice('#set-perch', (perch) => saveSetting({ perch }, `The bird will wait on the ${perch}`));
$('#set-rounded').addEventListener('change', (e) => {
  applyLook({ rounded: e.target.checked });
  saveSetting({ rounded: e.target.checked });
});
$('#set-spam-count').addEventListener('change', (e) => {
  applyLook({ hideSpamCount: !e.target.checked });
  renderFolders();
  saveSetting({ hideSpamCount: !e.target.checked });
});

$('#set-emoji').addEventListener('change', (e) => {
  applyLook({ stripEmoji: e.target.checked });
  saveSetting({ stripEmoji: e.target.checked });
});
$('#set-sounds').addEventListener('change', (e) => {
  applyLook({ sounds: e.target.checked });
  if (e.target.checked) sfx.tick();
  saveSetting({ sounds: e.target.checked });
  renderList();
});

// --- the lock
async function lockAction(btn, label, fn) {
  $('#lock-error').textContent = '';
  btn.disabled = true;
  const was = btn.textContent;
  btn.textContent = label;
  try {
    await fn();
    fillSettings(await api.getSettings());
  } catch (err) {
    $('#lock-error').textContent = err.message;
  } finally {
    btn.disabled = false;
    btn.textContent = was;
  }
}
$('#lock-set').addEventListener('click', (e) => {
  const a = $('#lock-new').value;
  const b = $('#lock-new2').value;
  if (a.length < 6) return void ($('#lock-error').textContent = 'Pick a password of at least 6 characters.');
  if (a !== b) return void ($('#lock-error').textContent = 'The two passwords don’t match.');
  lockAction(e.currentTarget, 'Sealing every letter…', async () => {
    await api.setLock(a);
    toast('Sealed. Your letters here are encrypted now.');
  });
});
$('#lock-now').addEventListener('click', () => { sfx.seal(); api.lockNow().catch((err) => toast(err.message, 'error')); });
$('#lock-after').addEventListener('change', (e) => {
  const mins = Number(e.target.value);
  saveSetting({ lockAfter: mins }, mins ? `Locks after ${e.target.selectedOptions[0].textContent} idle` : 'Won’t lock when idle');
});
$('#lock-on-start').addEventListener('change', (e) => {
  $('#lock-start-note').hidden = e.target.checked;
  if (state.settings) state.settings.lockOnStart = e.target.checked;
  saveSetting({ lockOnStart: e.target.checked }, e.target.checked ? 'It’ll ask for the password when it starts' : 'It’ll open without asking when it starts');
});
$('#lock-on-min').addEventListener('change', (e) => saveSetting({ lockOnMinimize: e.target.checked }, e.target.checked ? 'Locks when minimized' : 'Won’t lock when minimized'));
$('#lock-on-hide').addEventListener('change', (e) => saveSetting({ lockOnHide: e.target.checked }, e.target.checked ? 'Locks when closed to the tray' : 'Won’t lock when closed to the tray'));
$('#lock-change-btn').addEventListener('click', (e) => {
  const old = $('#lock-old').value;
  const next = $('#lock-change').value;
  if (!old || !next) return void ($('#lock-error').textContent = 'Fill in your current password and the new one.');
  lockAction(e.currentTarget, 'Changing…', async () => {
    await api.changeLock(old, next);
    toast('Password changed');
  });
});
$('#lock-remove').addEventListener('click', (e) => {
  const old = $('#lock-old').value;
  if (!old) return void ($('#lock-error').textContent = 'Fill in your current password first.');
  if (!confirm('Take the lock off? Your letters on this computer will be stored unencrypted again.')) return;
  lockAction(e.currentTarget, 'Unsealing…', async () => {
    await api.removeLock(old);
    toast('The lock is off');
  });
});

$('#unlock-form').addEventListener('submit', async (e) => {
  e.preventDefault();
  const form = e.currentTarget;
  const btn = $('#unlock-btn');
  btn.disabled = true;
  btn.classList.add('busy');
  $('#unlock-error').textContent = '';
  try {
    await api.unlock(form.password.value);
    sfx.crack();
    form.password.value = '';
    await enterOffice();
  } catch (err) {
    $('#unlock-error').textContent = err.message;
    $('.lock-card', $('#lockscreen')).classList.remove('shake');
    void $('#lockscreen').offsetWidth;
    $('.lock-card', $('#lockscreen')).classList.add('shake');
    form.password.select();
  } finally {
    btn.disabled = false;
    btn.classList.remove('busy');
  }
});
$('#forgot-btn').addEventListener('click', async () => {
  if (!confirm('Without the password, the sealed copy on this computer can’t be opened.\n\nThrow it away and copy your mail from Gmail again? (Your mail in Gmail is not touched.)')) return;
  try {
    await api.forgetLockedCopy();
    await enterOffice();
  } catch (err) {
    $('#unlock-error').textContent = err.message;
  }
});
api.on('app:locked', () => showLocked());

// The window says you're here, so the lock's timer starts over (at most twice a minute).
let lastPing = 0;
for (const ev of ['pointerdown', 'keydown', 'wheel']) {
  addEventListener(ev, () => {
    const now = Date.now();
    if (now - lastPing > 30000 && !$('#office').hidden) {
      lastPing = now;
      api.activity?.().catch(() => {});
    }
  }, { passive: true });
}

// --- where the letters are kept
async function folderAction(fn, done) {
  try {
    const r = await fn();
    if (r === null) return; // cancelled
    if (done) toast(done(r));
    await enterOffice();
    if (state.view === 'settings') showSettings();
  } catch (err) {
    toast(err.message, 'error');
  }
}
// a button that says what it's doing while it works
async function busy(btn, text, work) {
  const was = btn.textContent;
  btn.textContent = text;
  btn.disabled = true;
  try {
    return await work();
  } finally {
    btn.textContent = was;
    btn.disabled = false;
  }
}
$('#set-move-folder').addEventListener('click', (e) => busy(e.currentTarget, 'Moving…', () => folderAction(api.moveMailFolder, (msg) => msg)));
$('#set-default-folder').addEventListener('click', (e) => busy(e.currentTarget, 'Moving…', () => folderAction(api.moveMailHome, (msg) => msg)));
$('#set-export').addEventListener('click', (e) => busy(e.currentTarget, 'Packing…', async () => {
  try {
    const file = await api.exportBackup();
    if (file) toast(`Backup saved: ${file.split(/[\\/]/).pop()}`);
  } catch (err) {
    toast(err.message, 'error');
  }
}));
$('#set-import').addEventListener('click', (e) => {
  const btn = e.currentTarget;
  api.pickBackup().then(async (b) => {
    if (!b) return;
    const when = b.made ? new Date(b.made).toLocaleDateString(undefined, { day: 'numeric', month: 'long', year: 'numeric' }) : '';
    const what = `the backup of ${b.address}${when ? ` from ${when}` : ''}`;
    if (!b.known) {
      toast(`That's ${what}. Add that address as a post box first, then import it.`, 'error');
      return;
    }
    if (b.exists && !confirm(`Restore ${what}?\n\nThe letters saved on this PC for ${b.address} are replaced by the ones in the backup. Your mail in Gmail is not touched.`)) return;
    await busy(btn, 'Restoring…', () => folderAction(() => api.importBackup(b.path), () =>
      b.active ? `Restored ${what}` : `Restored ${what}. Switch to that post box to see it.`));
  }).catch((err) => toast(err.message, 'error'));
});
$('#welcome-use-folder').addEventListener('click', async () => {
  try {
    const r = await api.useMailFolder();
    if (r) toast(`Found the copy for ${r.address}. Sign in with that address to open it.`);
    if (r) $('#sign-in-form').email.value = r.address;
  } catch (err) {
    toast(err.message, 'error');
  }
});
$('#missing-retry').addEventListener('click', () => folderAction(api.retryStorage));
$('#missing-choose').addEventListener('click', () => folderAction(api.useMailFolder));
$('#missing-default').addEventListener('click', () => folderAction(api.useDefaultMailFolder));

// ------------------------------------------------------------------------------------------
// Looking at attachments
// ------------------------------------------------------------------------------------------

const viewer = { index: 0, url: null };
const EXT = (name) => (name.match(/\.([a-z0-9]+)$/i)?.[1] || '').toLowerCase();
const KINDS = {
  image: ['jpg', 'jpeg', 'png', 'gif', 'webp', 'bmp', 'avif', 'ico', 'svg'],
  pdf: ['pdf'],
  office: ['docx', 'docm', 'dotx', 'xlsx', 'xlsm', 'pptx', 'pptm'],
  text: ['txt', 'csv', 'tsv', 'md', 'json', 'xml', 'log', 'ics', 'vcf', 'ini', 'yaml', 'yml', 'css', 'rs', 'py', 'c', 'h', 'cpp', 'java', 'ts', 'sql', 'diff', 'patch', 'eml'],
  html: ['html', 'htm'],
  audio: ['mp3', 'wav', 'ogg', 'm4a', 'aac', 'flac', 'opus'],
  video: ['mp4', 'webm', 'mov', 'm4v'],
};
const MIME = { jpg: 'image/jpeg', jpeg: 'image/jpeg', png: 'image/png', gif: 'image/gif', webp: 'image/webp', bmp: 'image/bmp', avif: 'image/avif', ico: 'image/x-icon', svg: 'image/svg+xml', pdf: 'application/pdf', mp3: 'audio/mpeg', wav: 'audio/wav', ogg: 'audio/ogg', m4a: 'audio/mp4', aac: 'audio/aac', flac: 'audio/flac', opus: 'audio/ogg', mp4: 'video/mp4', webm: 'video/webm', mov: 'video/quicktime', m4v: 'video/mp4' };

function kindOf(a) {
  const ext = EXT(a.filename);
  for (const [kind, list] of Object.entries(KINDS)) if (list.includes(ext)) return kind;
  const ct = (a.contentType || '').toLowerCase();
  if (ct.startsWith('image/')) return 'image';
  if (ct === 'application/pdf') return 'pdf';
  if (ct.startsWith('text/')) return 'text';
  if (ct.startsWith('audio/')) return 'audio';
  if (ct.startsWith('video/')) return 'video';
  return 'other';
}

function closeViewer() {
  $('#viewer').hidden = true;
  $('#viewer-body').innerHTML = '';
  if (viewer.url) URL.revokeObjectURL(viewer.url);
  viewer.url = null;
}

function stepViewer(d) {
  const list = state.letter?.attachments || [];
  if (list.length < 2) return;
  const i = list.findIndex((a) => a.index === viewer.index);
  openViewer(list[(i + d + list.length) % list.length].index);
}

async function openViewer(index) {
  const l = state.letter;
  const a = l?.attachments.find((x) => x.index === index);
  if (!a) return;
  closeViewer();
  viewer.index = index;
  const k0 = kindOf(a);
  const kind = a.risky && k0 !== 'html' ? 'risky' : k0;
  $('#viewer').hidden = false;
  $('#viewer-name').textContent = a.filename;
  $('#viewer-meta').textContent = `${formatSize(a.size)}${a.contentType ? ` · ${a.contentType}` : ''}`;
  $('#viewer-open').hidden = a.risky;
  $('#viewer-prev').hidden = $('#viewer-next').hidden = l.attachments.length < 2;
  const body = $('#viewer-body');
  body.innerHTML = '<p class="loading-note">Unfolding…</p>';
  const uid = l.uid;
  const still = () => !$('#viewer').hidden && viewer.index === index && state.letter?.uid === uid;
  try {
    if (kind === 'risky') {
      body.innerHTML = `<div class="viewer-note risky"><b>Careful with this one</b>${esc(a.filename)} is a kind of file that can run programs or macros on your computer. It isn’t shown here. Only save it if you were expecting it and trust the sender completely.</div>`;
      return;
    }
    if (kind === 'office') {
      const html = await api.attachmentHtml(state.folderId, uid, index);
      if (!still()) return;
      body.innerHTML = '';
      body.append(docFrame(html));
      return;
    }
    if (kind === 'other') {
      body.innerHTML = `<div class="viewer-note"><b>No preview for this kind of file</b>Save it, or open it in ${ON_LINUX ? 'your usual app for it' : 'the app Windows uses for it'}.</div>`;
      return;
    }
    const buf = await api.attachmentBytes(state.folderId, uid, index);
    if (!still()) return;
    const bytes = buf instanceof ArrayBuffer ? buf : new Uint8Array(buf).buffer;
    if (kind === 'text' || kind === 'html') {
      const text = new TextDecoder().decode(bytes);
      body.innerHTML = '';
      if (kind === 'html') body.append(docFrame(sanitizeHtmlForView(text)));
      else { const pre = document.createElement('pre'); pre.textContent = text; body.append(pre); }
      return;
    }
    const type = MIME[EXT(a.filename)] || a.contentType || 'application/octet-stream';
    viewer.url = URL.createObjectURL(new Blob([bytes], { type }));
    body.innerHTML = '';
    if (kind === 'image') {
      const img = document.createElement('img');
      img.className = 'pic';
      img.src = viewer.url;
      img.alt = a.filename;
      img.addEventListener('click', () => img.classList.toggle('zoomed'));
      body.append(img);
    } else if (kind === 'pdf') {
      const frame = document.createElement('iframe');
      frame.src = viewer.url;
      frame.title = a.filename;
      body.append(frame);
    } else {
      const media = document.createElement(kind === 'audio' ? 'audio' : 'video');
      media.controls = true;
      media.src = viewer.url;
      body.append(media);
    }
  } catch (err) {
    if (still()) body.innerHTML = `<div class="viewer-note"><b>This one won’t unfold</b>${esc(err.message)}</div>`;
  }
}

function sanitizeHtmlForView(html) {
  const doc = new DOMParser().parseFromString(html, 'text/html');
  doc.querySelectorAll('script, iframe, object, embed, form, meta, base, link').forEach((el) => el.remove());
  return doc.body.innerHTML;
}

/** A converted document (or an HTML attachment), shown with no scripts and nothing remote. */
function docFrame(html) {
  const frame = document.createElement('iframe');
  frame.setAttribute('sandbox', '');
  frame.srcdoc = `<!doctype html><html><head><meta charset="utf-8">
    <meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; style-src 'unsafe-inline'">
    <style>
      body { margin: 0; padding: 36px 48px; font: 15px/1.6 Georgia, serif; color: #2b2118; background: #fffdf8; }
      .doc { max-width: 780px; margin: 0 auto; }
      img { max-width: 100%; height: auto; }
      table { border-collapse: collapse; margin: 10px 0; }
      td, th { border: 1px solid #d8ccb8; padding: 4px 8px; vertical-align: top; }
      .grid-wrap { overflow: auto; }
      table.grid { font: 13px/1.4 Consolas, monospace; }
      table.grid th { background: #f1e9da; color: #7a6650; font-weight: normal; }
      table.grid td.n { text-align: right; }
      .slide { position: relative; max-width: 820px; margin: 0 auto 28px; padding: 30px 40px; aspect-ratio: 16 / 9; overflow: auto; background: #fff; box-shadow: 0 4px 18px -6px rgba(0,0,0,.35); }
      .slide-no { position: absolute; right: 12px; top: 8px; font: 12px Consolas, monospace; color: #b0a08a; }
      .gap { margin: 0; }
      h2 { color: #4a3326; }
      .empty { color: #9a8470; font-style: italic; }
    </style></head><body>${html}</body></html>`;
  return frame;
}

$('#viewer-close').addEventListener('click', closeViewer);
$('#viewer').addEventListener('mousedown', (e) => e.target.id === 'viewer' && closeViewer());
$('#viewer-prev').addEventListener('click', () => stepViewer(-1));
$('#viewer-next').addEventListener('click', () => stepViewer(1));
$('#viewer-save').addEventListener('click', async () => {
  try {
    if (await api.saveAttachment(state.folderId, state.letter.uid, viewer.index)) toast('Saved to your computer');
  } catch (err) {
    toast(err.message, 'error');
  }
});
$('#viewer-open').addEventListener('click', () => api.openAttachment(state.folderId, state.letter.uid, viewer.index).catch((err) => toast(err.message, 'error')));

// ------------------------------------------------------------------------------------------
// Generous grab zones along the edges and corners (the window has no frame of its own)
{
  const zones = { n: 'North', s: 'South', e: 'East', w: 'West', ne: 'NorthEast', nw: 'NorthWest', se: 'SouthEast', sw: 'SouthWest' };
  const box = document.createElement('div');
  box.className = 'resize-zones';
  box.setAttribute('aria-hidden', 'true');
  box.innerHTML = Object.keys(zones).map((z) => `<div class="rz rz-${z}" data-dir="${z}"></div>`).join('');
  box.addEventListener('mousedown', (e) => {
    const dir = zones[e.target.dataset.dir];
    if (e.button !== 0 || !dir) return;
    e.preventDefault();
    api.startResize?.(dir)?.catch?.(() => {});
  });
  document.body.append(box);
}

// The envelope window: plain sheet when maximized
// ------------------------------------------------------------------------------------------

async function checkMaximized() {
  try {
    document.documentElement.classList.toggle('maximized', !!(await api.isMaximized?.()));
  } catch {}
}
let maxTimer;
addEventListener('resize', () => { clearTimeout(maxTimer); maxTimer = setTimeout(checkMaximized, 60); });
checkMaximized();

// Every password box gets a "show" switch. It shows all the password boxes beside it at once
// (current and new, or new and once more), so you can check them against each other.
const EYE = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M2 12 C5 6 9 4.5 12 4.5 C15 4.5 19 6 22 12 C19 18 15 19.5 12 19.5 C9 19.5 5 18 2 12 Z"/><circle cx="12" cy="12" r="3.2"/></svg>';
function pwGroup(input) {
  return input.closest('details, form, .settings-card, .lock-card, .welcome-card') || input.parentElement;
}
function setShown(group, show) {
  for (const input of $$('input[data-pw]', group)) input.type = show ? 'text' : 'password';
  for (const b of $$('.pw-toggle', group)) {
    b.innerHTML = `${EYE}${show ? 'Hide' : 'Show'}`;
    b.setAttribute('aria-pressed', show);
  }
}
for (const input of $$('input[type="password"]')) {
  input.dataset.pw = '1';
  const wrap = document.createElement('span');
  wrap.className = 'pw-wrap';
  input.replaceWith(wrap);
  wrap.append(input);
  const b = document.createElement('button');
  b.type = 'button';
  b.className = 'pw-toggle';
  b.title = 'Show or hide the passwords here';
  b.tabIndex = -1;
  wrap.append(b);
  b.addEventListener('mousedown', (e) => e.preventDefault()); // keep the caret where it was
  b.addEventListener('click', () => setShown(pwGroup(input), input.type === 'password'));
}
for (const group of new Set($$('input[data-pw]').map(pwGroup))) setShown(group, false);
// Hidden again once they've been used.
for (const id of ['#lock-set', '#lock-change-btn', '#lock-remove', '#set-password-btn']) {
  $(id)?.addEventListener('click', () => setTimeout(() => $$('input[data-pw]').forEach((i) => setShown(pwGroup(i), false)), 0));
}

api.on('sync:progress', (p) => {
  renderSync(p);
  if (p.stage === 'offline') checkDone(true);
});

// ------------------------------------------------------------------------------------------
// Start
// ------------------------------------------------------------------------------------------

const initial = await api.state();
if (initial.look) applyLook(initial.look);
else applyLook({});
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
