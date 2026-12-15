// Only used when the UI is opened in a plain browser (no Tauri), for design work.
// The real app talks to Rust instead.

const ago = (m) => new Date(Date.now() - m * 60000).toISOString();
const me = { name: 'You', address: 'you@example.com' };

const letters = [
  { uid: 112, folder: 'inbox', seen: false, flagged: false, at: 18, from: { name: 'Juniper Hale', address: 'juniper@example.com' }, subject: 'Saturday morning at the corner café?', text: "Hi friend,\n\nThe little café on Alder Street finally reopened. They have the cardamom buns again!\n\nWould you like to meet there Saturday around 9? I'll save the window seat.\n\nWarmly,\nJuniper" },
  { uid: 111, folder: 'inbox', seen: false, flagged: true, at: 120, from: { name: 'Hearth & Grind Roasters', address: 'hello@example.org' }, subject: 'Your winter beans are on their way', text: 'Your parcel has left the roastery.', html: '<div style="font-family:Georgia,serif;max-width:520px"><h2 style="color:#6b3f22;margin:0 0 8px">Your parcel has left the roastery</h2><p>Thanks for your order! This month\'s roast is a <b>Huila washed</b> with notes of dark cherry, panela and cocoa nib.</p><p><a href="https://example.org/track">Track your parcel</a></p><img src="https://example.org/banner.jpg" width="480" height="120" alt="Fresh beans"></div>', attachments: [{ index: 0, filename: 'brew-guide.pdf', size: 184320, contentType: 'application/pdf' }] },
  { uid: 110, folder: 'inbox', seen: true, flagged: false, at: 420, from: { name: 'Grandma Rosa', address: 'rosa@example.net' }, subject: 'The cinnamon roll recipe you asked for', text: 'My dear,\n\nHere it is, written down at last.\n\n- 4 cups flour\n- 1 cup warm milk\n- 1/3 cup butter, softened\n- 2 eggs\n- 1 packet yeast\n- Plenty of cinnamon, more than you think\n\nLet the dough rise somewhere warm, by the window is best.\n\nLove,\nGrandma' },
  { uid: 109, folder: 'inbox', seen: true, flagged: false, at: 1560, from: { name: 'Neighborhood Book Club', address: 'club@example.com' }, subject: 'January pick: a quiet novel for snowy evenings', text: 'Hello readers,\n\nOur January book is a slow, gentle one.\n\n— The Book Club' },
  { uid: 108, folder: 'inbox', seen: true, flagged: true, at: 3000, from: { name: 'Theo Marsh', address: 'theo@example.com' }, subject: 'Photos from the lake trip', text: 'Finally sorted through them.\n\nTheo', attachments: [{ index: 0, filename: 'canoe-sunrise.jpg', size: 2457600, contentType: 'image/jpeg' }] },
  { uid: 107, folder: 'inbox', seen: true, flagged: false, at: 4800, from: { name: 'Alder Street Library', address: 'notices@example.org' }, subject: 'A book you reserved is ready', text: 'Good news! The book you reserved is waiting for you.' },
  { uid: 106, folder: 'inbox', seen: true, flagged: false, at: 8400, from: { name: 'Mina Okafor', address: 'mina@example.com' }, subject: 'Re: pottery class sign-up', text: 'Yes! I signed us both up.\n\nMina' },
];

const summary = (l) => ({ uid: l.uid, from: l.from, to: [me], subject: l.subject, date: ago(l.at), seen: l.seen, flagged: l.flagged, hasAttachments: !!l.attachments?.length });
const delay = (ms) => new Promise((r) => setTimeout(r, ms));

export function mockApi() {
  let signedIn = new URLSearchParams(location.search).has('office');
  const inFolder = (f) => letters.filter((l) => (f === 'starred' ? l.flagged : f === 'all' ? l.folder !== 'trash' : l.folder === f));
  return {
    state: async () => ({ signedIn, demo: true, online: true, email: 'you@example.com', name: 'You' }),
    signIn: async () => { await delay(600); throw new Error('This is only a design preview.'); },
    startDemo: async () => { signedIn = true; },
    signOut: async () => { signedIn = false; },
    folders: async () => [['inbox', 'Inbox'], ['starred', 'Starred'], ['sent', 'Sent'], ['drafts', 'Drafts'], ['all', 'All Mail'], ['spam', 'Spam'], ['trash', 'Trash']]
      .map(([id, name]) => ({ id, name, unread: id === 'inbox' ? letters.filter((l) => l.folder === 'inbox' && !l.seen).length : 0 })),
    list: async (f, page, q) => {
      await delay(120);
      const items = inFolder(f).filter((l) => !q || `${l.subject} ${l.from.name}`.toLowerCase().includes(q.toLowerCase()));
      return { messages: items.map(summary), total: items.length, page: 0, pageSize: 40 };
    },
    open: async (f, uid) => {
      const l = letters.find((x) => x.uid === uid);
      l.seen = true;
      return { uid, folderId: f, from: l.from, to: [me], cc: [], replyTo: [], subject: l.subject, date: ago(l.at), html: l.html || null, text: l.text, messageId: `<m${uid}@example.com>`, references: [], flagged: l.flagged, attachments: l.attachments || [] };
    },
    setFlag: async (f, uid, flag, on) => { const l = letters.find((x) => x.uid === uid); if (flag === 'seen') l.seen = on; else l.flagged = on; },
    move: async (f, uid, target) => { letters.find((x) => x.uid === uid).folder = target === 'archive' ? 'all' : target; },
    send: async () => { await delay(700); },
    pickFiles: async () => [{ path: 'C:/pretend/recipe-card.jpg', name: 'recipe-card.jpg', size: 81234 }],
    saveAttachment: async () => true,
    openLink: async (url) => console.log('open', url),
    getSettings: async () => ({ demo: false, email: 'you@example.com', name: 'You', keepDays: 365, chirp: true, autostart: false,
      storage: { stage: 'copying', done: 3120, total: 9804, letters: 11045, kept: 3120, bytes: 412 * 1024 * 1024 } }),
    updateSettings: async () => {},
    changePassword: async () => { await delay(600); throw new Error('Gmail did not accept that app password.'); },
    resetCopy: async () => {},
    showMailFolder: async () => {},
    testBird: async () => {},
    on: () => {},
    minimize: () => {},
    toggleMaximize: () => {},
    close: () => {},
  };
}
