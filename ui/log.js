// Sends page errors to the app's terminal output, so problems are visible during development.
(() => {
  const T = window.__TAURI__;
  if (!T) return;
  const send = (level, msg) => T.core.invoke('ui_log', { level, msg: `[${location.pathname}] ${msg}` }).catch(() => {});
  addEventListener('error', (e) => send('error', `${e.message} at ${e.filename}:${e.lineno}`));
  addEventListener('unhandledrejection', (e) => send('error', `unhandled: ${e.reason?.message || e.reason}`));
  window.uiLog = (msg) => send('info', msg);
})();
