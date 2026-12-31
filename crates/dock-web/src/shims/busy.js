// Tells Dock whether the page is playing sound and whether it's in a call, so that it isn't
// put to sleep. Unlike the other scripts this runs in every frame, as players and calls are
// often embedded. The native function is only there while this runs.
// Sound made by an AudioWorklet, and calls that don't use WebRTC, aren't covered.
(() => {
  const tell = window.__dockBusy;
  if (typeof tell !== 'function') return;
  delete window.__dockBusy;
  // A new page starts with neither.
  tell('', '');

  // Weak, so that players the page has forgotten can still be collected.
  const players = new Set();
  const sounds = new Set();
  const calls = new Set();
  const all = [players, sounds, calls];

  // Muted loops, as for animated pictures, don't count.
  const playing = (p) =>
    !p.paused && !p.ended && !p.muted && p.volume > 0 && !(p.srcObject && p.srcObject.active === false);
  // Pages often leave a context running in silence, so it's what's started in it that counts.
  const sounding = (s) => s.context.state === 'running';
  const calling = (c) =>
    ['connecting', 'connected', 'disconnected'].includes(c.connectionState) &&
    c.getTransceivers().some((t) => ['sendrecv', 'sendonly', 'recvonly'].includes(t.currentDirection));

  const any = (refs, test) => {
    let found = false;
    for (const ref of refs) {
      const it = ref.deref();
      if (!it) refs.delete(ref);
      else if (test(it)) found = true;
    }
    return found;
  };

  let told = '';
  let timer = 0;
  const check = () => {
    const sound = any(players, playing) || any(sounds, sounding) ? '1' : '';
    const call = any(calls, calling) ? '1' : '';
    if (sound + '|' + call !== (told || '|')) {
      told = sound + '|' + call;
      tell(sound, call);
    }
    // Not every end has an event.
    const left = all.some((refs) => refs.size);
    if (left && !timer) timer = setInterval(check, 5000);
    if (!left && timer) timer = clearInterval(timer) || 0;
  };
  const known = new WeakSet();
  const watch = (it, refs, events) => {
    if (!known.has(it)) {
      known.add(it);
      refs.add(new WeakRef(it));
      for (const event of events) it.addEventListener(event, check);
    }
    check();
  };
  const player = (p) => watch(p, players, ['playing', 'pause', 'ended', 'emptied', 'volumechange']);

  const before = (proto, name, note) => {
    const original = proto && proto[name];
    if (typeof original !== 'function') return;
    const value = function () {
      const result = original.apply(this, arguments);
      try {
        note(this);
      } catch {}
      return result;
    };
    Object.defineProperty(value, 'name', { value: name });
    Object.defineProperty(proto, name, { configurable: true, enumerable: true, writable: true, value });
  };

  // `play` finds players that aren't in the page, and the event those that start by themselves.
  before(window.HTMLMediaElement && HTMLMediaElement.prototype, 'play', player);
  addEventListener('playing', (e) => e.target instanceof HTMLMediaElement && player(e.target), true);

  const ended = (s) => {
    for (const ref of sounds) if (ref.deref() === s) sounds.delete(ref);
    check();
  };
  const start = (s) => {
    s.addEventListener('ended', () => ended(s));
    s.context.addEventListener('statechange', check);
    watch(s, sounds, []);
  };
  // Buffers have a `start` of their own.
  for (const type of ['AudioScheduledSourceNode', 'AudioBufferSourceNode']) {
    const proto = window[type] && window[type].prototype;
    if (proto && Object.hasOwn(proto, 'start')) before(proto, 'start', start);
  }

  // Every call goes through one of these.
  for (const name of ['setLocalDescription', 'setRemoteDescription']) {
    before(window.RTCPeerConnection && RTCPeerConnection.prototype, name, (c) =>
      watch(c, calls, ['connectionstatechange', 'signalingstatechange']));
  }
  // Closing one has no event.
  before(window.RTCPeerConnection && RTCPeerConnection.prototype, 'close', check);
})();
