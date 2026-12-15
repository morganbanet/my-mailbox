// Applies the saved look (theme, rounded corners) before anything paints, so a window never
// flashes the wrong theme. The app keeps this copy in step with its settings.
(function () {
  try {
    var look = JSON.parse(localStorage.getItem('look') || '{}');
    var root = document.documentElement;
    root.dataset.theme = ['cafe', 'rustic', 'fantasy'].indexOf(look.theme) >= 0 ? look.theme : 'cafe';
    root.dataset.rounded = look.rounded === false ? 'off' : 'on';
  } catch (e) {}
})();
