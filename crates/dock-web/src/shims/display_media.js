// Screen sharing. CEF always offers getDisplayMedia() the whole screen, so the
// portal only lists monitors. Instead, ask Dock whether to share a screen or a
// window, then request that kind of desktop source; COSMIC's picker then shows
// the matching list.
//
// MediaDevices is a secure-context interface, which Chrome adds just after this
// shim runs, so the patch is retried on the next task (long before any click).
(() => {
  const ask = window.__dockShare;
  if (typeof ask !== 'function') return;

  const pending = new Map();
  let next = 1;
  Object.defineProperty(window, '__dockShareChosen', {
    value: (id, kind) => {
      const done = pending.get(id);
      if (done) {
        pending.delete(id);
        done(kind);
      }
    },
  });

  const number = (c) => (typeof c === 'number' ? c : c && (c.max ?? c.ideal ?? c.exact));

  const getDisplayMedia = function getDisplayMedia(options) {
    const devices = this;
    return new Promise((resolve) => {
      const id = next++;
      pending.set(id, resolve);
      ask(String(id));
    }).then((kind) => {
      if (kind !== 'screen' && kind !== 'window') {
        throw new DOMException('Permission denied by user', 'NotAllowedError');
      }
      const video = options && typeof options.video === 'object' ? options.video : {};
      const mandatory = { chromeMediaSource: 'desktop', chromeMediaSourceId: kind + ':-1:0' };
      const rate = number(video.frameRate);
      const width = number(video.width);
      const height = number(video.height);
      if (rate) mandatory.maxFrameRate = rate;
      if (width) mandatory.maxWidth = width;
      if (height) mandatory.maxHeight = height;
      // System audio is left out: it would loop the call's own audio back in.
      return devices.getUserMedia({ audio: false, video: { mandatory } });
    });
  };
  Object.defineProperty(getDisplayMedia, '__dock', { value: true });

  const patch = () => {
    const proto = window.MediaDevices && MediaDevices.prototype;
    if (!proto || typeof proto.getDisplayMedia !== 'function') return false;
    Object.defineProperty(proto, 'getDisplayMedia', {
      configurable: true,
      writable: true,
      value: getDisplayMedia,
    });
    return true;
  };
  if (!patch()) setTimeout(patch, 0);
})();
