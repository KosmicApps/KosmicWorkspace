// navigator.setAppBadge and clearAppBadge, which do nothing in an embedded browser. Sites
// call them to show how much is unread on an installed app's icon.
// The native function is only there while this runs. Badges set by a service worker aren't
// covered.
(() => {
  const send = window.__dockBadge;
  if (typeof send !== 'function') return;
  delete window.__dockBadge;
  // A new page starts without one.
  send('');
  if (!window.isSecureContext) return;

  const define = (name, value) =>
    Object.defineProperty(Navigator.prototype, name, { value, writable: true, enumerable: true, configurable: true });
  define('setAppBadge', function setAppBadge(count) {
    if (count === undefined) {
      send('dot');
      return Promise.resolve();
    }
    const n = Number(count);
    if (!Number.isFinite(n) || n < 0) return Promise.reject(new TypeError("Failed to execute 'setAppBadge' on 'Navigator'"));
    send(String(Math.min(Math.trunc(n), 1e9)));
    return Promise.resolve();
  });
  define('clearAppBadge', function clearAppBadge() {
    send('');
    return Promise.resolve();
  });
})();
