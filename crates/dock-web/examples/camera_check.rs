//! Checks that camera video plays in a web view. Uses Chromium's fake camera, never a
//! real one, and no window. Run with `just camera-check`. Set `KOSMIC_WORKSPACE_CEF_VERBOSE` to see
//! the GPU process's own log.

use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use dock_web::{Options, WebEvent, WebView, engine};

/// Reports how many frames have played, and whether the picture has colour and moves.
const PAGE: &str = "<!doctype html><title>camera</title><video autoplay muted width=640></video>
<script>
  const v = document.querySelector('video'), c = document.createElement('canvas');
  const x = c.getContext('2d', {willReadFrequently: true});
  // Copies between GPU textures, as video calls do for their effects.
  const g2 = new OffscreenCanvas(640, 360).getContext('2d');
  const gl = document.createElement('canvas').getContext('webgl2');
  const effects = () => {
    g2.drawImage(v, 0, 0, 640, 360);
    if (!gl) return;
    gl.bindTexture(gl.TEXTURE_2D, effects.t ??= gl.createTexture());
    for (const source of [v, g2.canvas]) {
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, source);
    }
  };
  const info = gl?.getExtension('WEBGL_debug_renderer_info');
  console.log('[gpu]' + (info ? gl.getParameter(info.UNMASKED_RENDERER_WEBGL) : 'none'));
  // The rest of a call: processed frames, sent over a connection and shown again.
  const call = async (stream) => {
    const track = stream.getVideoTracks()[0].clone();
    const out = new MediaStreamTrackGenerator({kind: 'video'});
    const work = new OffscreenCanvas(1280, 720), w = work.getContext('webgl2', {antialias: false});
    const tex = w.createTexture(), fb = w.createFramebuffer();
    const gpu = await navigator.gpu?.requestAdapter().then((a) => a?.requestDevice()).catch(() => null);
    console.log('[gpu]webgpu ' + !!gpu);
    new MediaStreamTrackProcessor({track}).readable.pipeThrough(new TransformStream({
      async transform(frame, sink) {
        w.bindTexture(w.TEXTURE_2D, tex);
        w.texImage2D(w.TEXTURE_2D, 0, w.RGBA, w.RGBA, w.UNSIGNED_BYTE, frame);
        w.bindFramebuffer(w.READ_FRAMEBUFFER, fb);
        w.framebufferTexture2D(w.READ_FRAMEBUFFER, w.COLOR_ATTACHMENT0, w.TEXTURE_2D, tex, 0);
        w.blitFramebuffer(0, 0, 1280, 720, 0, 720, 1280, 0, w.COLOR_BUFFER_BIT, w.NEAREST);
        const bitmap = await createImageBitmap(frame);
        g2.drawImage(bitmap, 0, 0, 640, 360);
        if (gpu) {
          const texture = gpu.createTexture({size: [1280, 720], format: 'rgba8unorm', usage: 22});
          gpu.queue.copyExternalImageToTexture({source: frame}, {texture}, [1280, 720]);
          gpu.queue.copyExternalImageToTexture({source: bitmap}, {texture}, [1280, 720]);
          texture.destroy();
        }
        bitmap.close();
        sink.enqueue(new VideoFrame(work, {timestamp: frame.timestamp}));
        frame.close();
      },
    })).pipeTo(out.writable).catch((e) => console.log('[gpu]' + e));
    const a = new RTCPeerConnection(), b = new RTCPeerConnection();
    a.onicecandidate = (e) => b.addIceCandidate(e.candidate);
    b.onicecandidate = (e) => a.addIceCandidate(e.candidate);
    const far = document.body.appendChild(document.createElement('video'));
    far.muted = far.autoplay = true; far.width = 320;
    b.ontrack = (e) => { far.srcObject = new MediaStream([e.track]); };
    a.addTrack(out);
    await a.setLocalDescription(); await b.setRemoteDescription(a.localDescription);
    await b.setLocalDescription(); await a.setRemoteDescription(b.localDescription);
    setInterval(() => console.log('[far]' + far.getVideoPlaybackQuality().totalVideoFrames), 2500);
  };
  let frames = 0, last = '', moved = 0;
  c.width = 64; c.height = 36;
  const each = () => {
    frames++;
    effects();
    x.drawImage(v, 0, 0, 64, 36);
    const d = x.getImageData(0, 0, 64, 36).data, now = d.join();
    if (last && now !== last && d.some((p, i) => i % 4 < 3 && p > 60)) moved++;
    last = now;
    v.requestVideoFrameCallback(each);
  };
  v.requestVideoFrameCallback(each);
  navigator.mediaDevices.getUserMedia({video: {width: 1280, height: 720}})
    .then((s) => { v.srcObject = s; return call(s); }).catch((e) => console.log('[gpu]error ' + e));
  setInterval(() => console.log('[check]' + frames + ' ' + moved + (gl ? ' webgl' : ' no-webgl')), 500);
</script>";

fn main() {
    let root = std::env::temp_dir().join(format!("dock-camera-check-{}", std::process::id()));
    let config = engine::Config {
        dark: false,
        root_cache: root.clone(),
        extra_switches: engine::default_switches(&["use-fake-device-for-media-stream".into()], false),
        verbose: std::env::var_os("KOSMIC_WORKSPACE_CEF_VERBOSE").is_some(),
    };
    match engine::start(&config) {
        Ok(engine::Startup::Helper(code)) => std::process::exit(code),
        Ok(engine::Startup::Browser) => {}
        Err(e) => {
            eprintln!("camera-check: {e}");
            std::process::exit(1);
        }
    }
    let ok = run(&root);
    engine::shutdown();
    let _ = std::fs::remove_dir_all(&root);
    println!("{} camera video plays", if ok { "ok  " } else { "FAIL" });
    std::process::exit(!ok as i32);
}

fn run(root: &Path) -> bool {
    let page = root.join("page.html");
    std::fs::write(&page, PAGE).expect("the page is written");
    let pump = || {
        engine::pump();
        std::thread::sleep(Duration::from_millis(4));
    };
    while !engine::is_ready() {
        pump();
    }
    let view = WebView::new(Options {
        url: &format!("file://{}", page.display()),
        profile: Some(&root.join("profile-check")),
        size: (800, 600),
        scale: 1.0,
        hidden: false,
        allow_media: Rc::new(|_| true),
        ..Options::new(&format!("file://{}", page.display()))
    })
    .expect("a browser");
    let end = Instant::now() + Duration::from_secs(8);
    let mut last = String::new();
    while Instant::now() < end {
        pump();
        for event in view.take_events() {
            if let WebEvent::Console(line) = &event
                && (line.contains("[gpu]") || line.contains("[far]"))
            {
                println!("     {line}");
            }
            if let WebEvent::Console(line) = event
                && let Some((_, m)) = line.split_once("[check]")
            {
                last = m.to_string();
            }
        }
    }
    println!("     frames played, frames that moved, WebGL: {last}");
    last.split(' ').nth(1).and_then(|moved| moved.parse::<u32>().ok()).is_some_and(|n| n > 20)
}
