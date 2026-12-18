// Replaces window.Notification, which CEF doesn't implement for off-screen browsers.
// Notifications go to the app through __dockNotify (a native function installed just
// before this runs); clicks come back through __dockNotificationClick(id).
// Notifications shown from a service worker (registration.showNotification) aren't
// covered.
(() => {
  const send = window.__dockNotify;
  if (typeof send !== 'function' || window.__dockNotificationClick) return;
  delete window.__dockNotify;

  const live = new Map();
  let nextId = 1;

  class Notification extends EventTarget {
    static get permission() {
      return 'granted';
    }
    static requestPermission(callback) {
      if (typeof callback === 'function') callback('granted');
      return Promise.resolve('granted');
    }
    static get maxActions() {
      return 0;
    }

    constructor(title, options = {}) {
      super();
      this.title = String(title);
      this.body = options.body ? String(options.body) : '';
      this.icon = options.icon ? String(options.icon) : '';
      this.tag = options.tag ? String(options.tag) : '';
      this.data = options.data ?? null;
      this.silent = !!options.silent;
      this.onclick = this.onshow = this.onclose = this.onerror = null;
      this._id = nextId++;
      live.set(this._id, this);
      send(String(this._id), this.title, this.body, this.icon, this.tag);
      setTimeout(() => this._fire('show'), 0);
    }

    close() {
      if (live.delete(this._id)) this._fire('close');
    }

    _fire(type) {
      const event = new Event(type, { cancelable: true });
      this.dispatchEvent(event);
      const handler = this['on' + type];
      if (typeof handler === 'function') handler.call(this, event);
    }
  }

  Object.defineProperty(window, '__dockNotificationClick', {
    value: (id) => {
      const n = live.get(Number(id));
      if (n) n._fire('click');
    },
  });
  // Non-configurable: Chrome installs secure-context interfaces such as Notification
  // after the context is created, which would otherwise replace this one.
  Object.defineProperty(window, 'Notification', { get: () => Notification, set() {}, configurable: false });

  // Sites check this before showing notifications.
  const permissions = navigator.permissions;
  if (permissions && permissions.query) {
    const query = permissions.query.bind(permissions);
    permissions.query = (desc) =>
      desc && desc.name === 'notifications'
        ? Promise.resolve({ state: 'granted', status: 'granted', onchange: null, addEventListener() {}, removeEventListener() {} })
        : query(desc);
  }
})();
