// Tells Dock whether the page has a camera on and whether it's sharing the screen.
// Chromium reports both to the app as "video", and only the page's own tracks tell
// them apart. Dock takes any doubt to mean the camera.
(() => {
  const tell = window.__dockMedia;
  if (typeof tell !== 'function') return;

  // Weak, so forgotten tracks can still be collected, which turns them off.
  const cameras = new Set();
  const screens = new Set();
  // Shares that are starting. Known early, so the camera doesn't show for a moment.
  let starting = 0;

  const live = (tracks) => {
    let any = false;
    for (const ref of tracks) {
      const track = ref.deref();
      if (track && track.readyState === 'live') any = true;
      else tracks.delete(ref);
    }
    return any;
  };
  const check = () => {
    const camera = live(cameras) ? '1' : '';
    const screen = live(screens) || starting ? '1' : '';
    tell(camera, screen);
  };
  // The app hears that the video stopped a little later than the page does.
  const checkSoon = () => setTimeout(check, 500);

  const watch = (track, tracks) => {
    tracks.add(new WeakRef(track));
    track.addEventListener('ended', checkSoon);
  };
  const kind = (track) => {
    for (const tracks of [cameras, screens]) {
      for (const ref of tracks) if (ref.deref() === track) return tracks;
    }
    return null;
  };

  const replace = (proto, name, make) => {
    const original = proto && proto[name];
    if (typeof original !== 'function') return false;
    const value = make(original);
    Object.defineProperty(value, 'name', { value: name });
    Object.defineProperty(proto, name, { configurable: true, writable: true, value });
    return true;
  };

  const isScreen = (constraints) => {
    const video = constraints && constraints.video;
    return !!(video && video.mandatory && video.mandatory.chromeMediaSource);
  };

  const patch = () => {
    if (!window.MediaDevices) return false;
    replace(MediaDevices.prototype, 'getUserMedia', (original) => function (constraints) {
      const screen = isScreen(constraints);
      if (screen) {
        starting++;
        check();
      }
      const stream = original.apply(this, arguments);
      const done = () => {
        if (screen) starting--;
        check();
      };
      // Runs before the page's own handlers, as it's attached first.
      stream.then((s) => {
        for (const track of s.getVideoTracks()) watch(track, screen ? screens : cameras);
        done();
      }, done);
      return stream;
    });
    replace(MediaStreamTrack.prototype, 'stop', (original) => function () {
      original.apply(this, arguments);
      if (kind(this)) checkSoon();
    });
    replace(MediaStreamTrack.prototype, 'clone', (original) => function () {
      const copy = original.apply(this, arguments);
      const tracks = kind(this);
      if (tracks) watch(copy, tracks);
      return copy;
    });
    replace(MediaStream.prototype, 'clone', (original) => function () {
      const copy = original.apply(this, arguments);
      // Its tracks are new ones, in the same order.
      const from = this.getVideoTracks();
      copy.getVideoTracks().forEach((track, i) => {
        const tracks = from[i] && kind(from[i]);
        if (tracks) watch(track, tracks);
      });
      return copy;
    });
    return true;
  };
  // Secure-context interfaces arrive just after this runs; see display_media.js.
  if (!patch()) setTimeout(patch, 0);
})();
