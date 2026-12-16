// Only used when the UI is opened in a plain browser (no Tauri), for design work.
// The real app talks to Rust instead.

const ago = (m) => new Date(Date.now() - m * 60000).toISOString();
let activeEmail = 'you@example.com';
const mockAccounts = [{ email: 'you@example.com', name: 'You' }, { email: 'work.you@example.org', name: 'You at work' }];
const me = { name: 'You', address: 'you@example.com' };

const letters = [
  { uid: 112, folder: 'inbox', seen: false, flagged: false, at: 18, from: { name: 'Juniper Hale', address: 'juniper@example.com' }, subject: 'Saturday morning at the corner café?', text: "Hi friend,\n\nThe little café on Alder Street finally reopened. They have the cardamom buns again!\n\nWould you like to meet there Saturday around 9? I'll save the window seat.\n\nWarmly,\nJuniper" },
  { uid: 111, folder: 'inbox', seen: false, flagged: true, at: 120, from: { name: 'Hearth & Grind Roasters', address: 'hello@example.org' }, subject: 'Your winter beans are on their way', text: 'Your parcel has left the roastery.', html: '<div style="font-family:Georgia,serif;max-width:520px"><h2 style="color:#6b3f22;margin:0 0 8px">Your parcel has left the roastery</h2><p>Thanks for your order! This month\'s roast is a <b>Huila washed</b> with notes of dark cherry, panela and cocoa nib.</p><p><a href="https://example.org/track">Track your parcel</a></p><img src="https://example.org/banner.jpg" width="480" height="120" alt="Fresh beans"></div>', attachments: [{ index: 0, filename: 'brew-guide.pdf', size: 184320, contentType: 'application/pdf' }, { index: 1, filename: 'roast-notes.docx', size: 24576, contentType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document' }, { index: 2, filename: 'invoice.pdf.exe', size: 98304, contentType: 'application/octet-stream', risky: true }] },
  { uid: 110, folder: 'inbox', seen: true, flagged: false, at: 420, from: { name: 'Grandma Rosa', address: 'rosa@example.net' }, subject: 'The cinnamon roll recipe you asked for', text: 'My dear,\n\nHere it is, written down at last.\n\n- 4 cups flour\n- 1 cup warm milk\n- 1/3 cup butter, softened\n- 2 eggs\n- 1 packet yeast\n- Plenty of cinnamon, more than you think\n\nLet the dough rise somewhere warm, by the window is best.\n\nLove,\nGrandma' },
  { uid: 109, folder: 'inbox', seen: true, flagged: false, at: 1560, from: { name: 'Neighborhood Book Club', address: 'club@example.com' }, subject: 'January pick: a quiet novel for snowy evenings', text: 'Hello readers,\n\nOur January book is a slow, gentle one.\n\n— The Book Club',
    // newsletter-style wrapper sized to the window (min-height:100vh), the kind that used to make the letter grow forever
    html: '<div style="min-height:100vh;background:#f6efe2"><table width="100%" style="height:100%"><tr><td style="padding:16px"><h2 style="margin:0 0 8px">January pick</h2><p>Hello readers,</p><p>Our January book is a slow, gentle one, perfect for snowy evenings.</p><p>— The Book Club</p></td></tr></table></div>' },
  { uid: 108, folder: 'inbox', seen: true, flagged: true, at: 3000, from: { name: 'Theo Marsh', address: 'theo@example.com' }, subject: 'Photos from the lake trip', text: 'Finally sorted through them.\n\nTheo', attachments: [{ index: 0, filename: 'canoe-sunrise.jpg', size: 2457600, contentType: 'image/jpeg' }] },
  { uid: 107, folder: 'inbox', seen: true, flagged: false, at: 4800, from: { name: 'Alder Street Library', address: 'notices@example.org' }, subject: 'A book you reserved is ready', text: 'Good news! The book you reserved is waiting for you.' },
  { uid: 106, folder: 'inbox', seen: true, flagged: false, at: 8400, from: { name: 'Mina Okafor', address: 'mina@example.com' }, subject: 'Re: pottery class sign-up 🎨✨', text: 'Yes! I signed us both up.\n\nMina' },
  { uid: 105, folder: 'inbox', seen: false, flagged: false, at: 60, from: { name: 'Juniper Hale', address: 'juniper@example.com' }, subject: 'Re: Saturday plans 😱', warnings: ['Replies to this letter go to someone@elsewhere.example, not to the address it came from.'],
    html: '<table style="border:1px solid #333;background-color:#ffffcc;width:100%"><tr><td style="font-family:Arial,sans-serif;font-size:10pt;color:#000;padding:4px">External email: if the sender or content looks suspicious, please click the Report Message icon, or forward it to report-phishing</td></tr></table><div dir="ltr">Perfect, see you at 9 then! I will bring the book.<br><br>J</div><br><div class="gmail_quote"><div dir="ltr" class="gmail_attr">On Mon, Dec 7, 2026 at 12:13 PM You &lt;<a href="mailto:you@example.com">you@example.com</a>&gt; wrote:<br></div><blockquote class="gmail_quote" style="margin:0px 0px 0px 0.8ex;border-left:1px solid rgb(204,204,204);padding-left:1ex"><div>Saturday works. The window seat sounds lovely.<br><br>Can you bring the book you mentioned?</div><br><div id="appendonsend"></div><hr style="display:inline-block;width:98%"><div id="divRplyFwdMsg" dir="ltr"><font face="Calibri, sans-serif" style="font-size:11pt" color="#000000"><b>From:</b> Juniper Hale &lt;juniper@example.com&gt;<br><b>Sent:</b> 06 December 2026 11:49<br><b>To:</b> You &lt;you@example.com&gt;<br><b>Subject:</b> Saturday plans</font><div>&nbsp;</div></div><div>Hi! Are you free on Saturday morning? The café on Alder Street reopened.<br><br>Juniper</div></blockquote></div>' },
];

const summary = (l) => ({ uid: l.uid, from: l.from, to: [me], subject: l.subject, date: ago(l.at), seen: l.seen, flagged: l.flagged, hasAttachments: !!l.attachments?.length, kept: !!l.pinned || l.at < 4000, pinned: !!l.pinned });
const delay = (ms) => new Promise((r) => setTimeout(r, ms));

const mockHandlers = {};

export function mockApi() {
  let signedIn = new URLSearchParams(location.search).has('office');
  const inFolder = (f) => letters.filter((l) => (f === 'starred' ? l.flagged : f === 'all' ? l.folder !== 'trash' : l.folder === f));
  return {
    state: async () => ({ signedIn, locked: new URLSearchParams(location.search).has('locked'), demo: false, online: true, email: activeEmail, name: 'You',
      accounts: mockAccounts.map((m) => ({ ...m, active: m.email === activeEmail })), look: { ...JSON.parse(localStorage.getItem('look') || '{}'), ...(new URLSearchParams(location.search).get('theme') ? { theme: new URLSearchParams(location.search).get('theme') } : {}) } }),
    signIn: async () => { await delay(600); throw new Error('This is only a design preview.'); },
    switchAccount: async (email) => { await delay(300); activeEmail = email; },
    startDemo: async () => { signedIn = true; },
    signOut: async () => { signedIn = false; },
    folders: async () => [['inbox', 'Inbox'], ['starred', 'Starred'], ['sent', 'Sent'], ['drafts', 'Drafts'], ['all', 'All Mail'], ['spam', 'Spam'], ['trash', 'Trash']]
      .map(([id, name]) => ({ id, name, unread: id === 'inbox' ? letters.filter((l) => l.folder === 'inbox' && !l.seen).length : id === 'spam' ? 12 : 0 })),
    list: async (f, page, q) => {
      await delay(120);
      const items = inFolder(f).filter((l) => !q || `${l.subject} ${l.from.name}`.toLowerCase().includes(q.toLowerCase()));
      const size = Number(new URLSearchParams(location.search).get('pagesize')) || 40;
      return { messages: items.slice(page * size, page * size + size).map(summary), total: items.length, page, pageSize: size };
    },
    open: async (f, uid) => {
      const l = letters.find((x) => x.uid === uid);
      l.seen = true;
      return { uid, folderId: f, from: l.from, to: [me], cc: [], replyTo: [], subject: l.subject, date: ago(l.at), html: l.html || null, text: l.text || '', messageId: `<m${uid}@example.com>`, references: [], flagged: l.flagged, attachments: (l.attachments || []).map((a) => ({ risky: false, ...a })), warnings: l.warnings || [] };
    },
    keepLetter: async (f, uid, on) => { const l = letters.find((x) => x.uid === uid); l.pinned = on; if (on) l.kept = true; },
    clipboardText: async () => navigator.clipboard.readText().catch(() => ''),
    setFlag: async (f, uid, flag, on) => { const l = letters.find((x) => x.uid === uid); if (flag === 'seen') l.seen = on; else l.flagged = on; },
    move: async (f, uid, target) => { letters.find((x) => x.uid === uid).folder = target === 'archive' ? 'all' : target; },
    send: async () => { await delay(700); },
    pickFiles: async () => [{ path: 'C:/pretend/recipe-card.jpg', name: 'recipe-card.jpg', size: 81234 }],
    saveAttachment: async () => true,
    openLink: async (url) => console.log('open', url),
    getSettings: async () => ({ demo: false, email: activeEmail, name: 'You', accounts: mockAccounts.map((m) => ({ ...m, active: m.email === activeEmail })), keepDays: 365, chirp: true, autostart: true,
      look: JSON.parse(localStorage.getItem('look') || '{}'), courier: JSON.parse(localStorage.getItem('look') || '{}').courier || 'robin', flyFrom: 'left', perch: 'right',
      lockSet: false, lockAfter: 15, customFolder: false, sealed: false, folder: 'C:\\Users\\you\\AppData\\Local\\com.mymailbox.app\\mail\\you@example.com',
      storage: { stage: 'copying', done: 3120, total: 9804, letters: 11045, kept: 3120, bytes: 412 * 1024 * 1024 } }),
    updateSettings: async () => {},
    changePassword: async () => { await delay(600); throw new Error('Gmail did not accept that app password.'); },
    resetCopy: async () => {},
    showMailFolder: async () => {},
    testBird: async () => {},
    refresh: async () => { setTimeout(() => (mockHandlers['mail:changed'] || []).forEach((f) => f()), 900); },
    unlock: async (p) => { await delay(400); if (p !== 'letters') throw new Error('That isn’t the password.'); },
    lockNow: async () => {}, setLock: async () => { await delay(800); }, changeLock: async () => {}, removeLock: async () => {}, forgetLockedCopy: async () => {},
    activity: async () => {}, moveMailFolder: async () => null, moveMailHome: async () => 'Your letters now live on this PC',
    exportBackup: async () => 'C:\\Users\\you\\Documents\\My Mailbox backup - you@example.com - 2026-12-15.zip',
    pickBackup: async () => ({ path: 'C:\\backup.zip', address: activeEmail, made: '2026-12-01T10:00:00Z', active: true, known: true, exists: true }),
    importBackup: async () => activeEmail,
    lettersBeyond: async (days) => ({ count: days >= 365 ? 0 : 2431, bytes: 318e6 }), useMailFolder: async () => null, useDefaultMailFolder: async () => {}, retryStorage: async () => {},
    attachmentBytes: async () => { const c = document.createElement('canvas'); c.width = 640; c.height = 400; const g = c.getContext('2d'); const gr = g.createLinearGradient(0, 0, 0, 400); gr.addColorStop(0, '#f6c27a'); gr.addColorStop(1, '#5b7fa6'); g.fillStyle = gr; g.fillRect(0, 0, 640, 400); return await new Promise((r) => c.toBlob((b) => b.arrayBuffer().then(r))); },
    attachmentHtml: async () => '<article class="doc"><h1>Brew guide</h1><p>Grind <strong>medium-fine</strong>, 15 g to 250 ml.</p><ul><li>Bloom 30 s</li><li>Pour slowly</li></ul><table><tr><td>Water</td><td>94 °C</td></tr></table></article>',
    openAttachment: async () => {},
    isMaximized: async () => false,
    on: (event, fn) => { (mockHandlers[event] ||= []).push(fn); },
    minimize: () => {},
    toggleMaximize: () => {},
    startResize: () => {},
    close: () => {},
  };
}
