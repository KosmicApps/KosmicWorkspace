//! Checks what the app is told about cameras, microphones and screen sharing, with
//! Chromium's fake devices and fake screen: no window, no portal, nothing real.
//! Run with `just media-check`.

use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use dock_web::{MediaUse, Options, WebEvent, WebView, engine};

/// `screen:-3:0` is Chromium's own fake screen, for its tests.
const PAGE: &str = "<!doctype html><title>media</title><script>
  const m = navigator.mediaDevices;
  const tried = (p) => p.then(() => console.log('[check]ok'), (e) => console.log('[check]' + e));
  const screen_ = () => m.getUserMedia({audio: false, video: {mandatory: {chromeMediaSource: 'desktop', chromeMediaSourceId: 'screen:-3:0'}}});
  const stop = (s) => s.getTracks().forEach((t) => t.stop());
  let mic, cam, scr, copy;
  console.log('[check]ready');
</script>";

struct Check {
    view: WebView,
    used: MediaUse,
    /// The page's last word on what it tried.
    said: Option<String>,
    /// The camera was reported on at some point in this step.
    camera_seen: bool,
    failures: u32,
}

impl Check {
    /// Runs until `done`, for at most `ms`.
    fn until(&mut self, ms: u64, done: impl Fn(&Self) -> bool) -> bool {
        let end = Instant::now() + Duration::from_millis(ms);
        while !done(self) {
            if Instant::now() > end {
                return false;
            }
            engine::pump();
            std::thread::sleep(Duration::from_millis(4));
            for event in self.view.take_events() {
                match event {
                    WebEvent::MediaAccess(used) => {
                        self.used = used;
                        self.camera_seen |= used.camera;
                    }
                    WebEvent::Console(line) => {
                        if let Some((_, m)) = line.split_once("[check]") {
                            self.said = Some(m.to_string());
                        }
                    }
                    _ => {}
                }
            }
        }
        true
    }

    /// Runs `js`, expects what's in use to become `want`, letters from "cms" (camera,
    /// mic, screen), and to stay so. The camera mustn't show in between either, unless
    /// it was or ends up on.
    fn step(&mut self, name: &str, js: &str, want: &str) {
        let has = |c| want.contains(c);
        let want = MediaUse { camera: has('c'), mic: has('m'), screen: has('s') };
        let may_flash = self.used.camera || want.camera;
        (self.said, self.camera_seen) = (None, false);
        self.view.execute_js(js);
        let tried = js.contains("tried(");
        self.until(4000, |c| c.used == want && (!tried || c.said.is_some()));
        // Longer than the shim's own delay.
        self.until(700, |_| false);
        let said = self.said.as_deref().unwrap_or("ok");
        let ok = self.used == want && ["ok", "ready"].contains(&said) && (may_flash || !self.camera_seen);
        println!("{} {name}", if ok { "ok  " } else { "FAIL" });
        if !ok {
            println!("     {:?}, camera seen: {}, page: {said}", self.used, self.camera_seen);
        }
        self.failures += !ok as u32;
    }
}

fn main() {
    let root = std::env::temp_dir().join(format!("dock-media-check-{}", std::process::id()));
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
            eprintln!("media-check: {e}");
            std::process::exit(1);
        }
    }
    let failures = run(&root);
    engine::shutdown();
    let _ = std::fs::remove_dir_all(&root);
    println!("{}", if failures == 0 { "all passed".to_string() } else { format!("{failures} failed") });
    std::process::exit((failures > 0) as i32);
}

fn run(root: &Path) -> u32 {
    let page = root.join("page.html");
    std::fs::write(&page, PAGE).expect("the page is written");
    while !engine::is_ready() {
        engine::pump();
        std::thread::sleep(Duration::from_millis(5));
    }
    let view = WebView::new(Options {
        url: &format!("file://{}", page.display()),
        profile: Some(&root.join("profile-check")),
        size: (400, 300),
        scale: 1.0,
        hidden: false,
        allow_media: Rc::new(|_| true),
        ..Options::new(&format!("file://{}", page.display()))
    })
    .expect("a browser");
    let mut c = Check { view, used: MediaUse::default(), said: None, camera_seen: false, failures: 0 };
    c.until(10_000, |c| c.said.is_some());
    c.step("microphone on", "tried(m.getUserMedia({audio: true}).then((s) => { mic = s; }))", "m");
    c.step("camera joins it", "tried(m.getUserMedia({video: true}).then((s) => { cam = s; }))", "cm");
    c.step("microphone off", "stop(mic)", "c");
    c.step("camera off", "stop(cam)", "");
    c.step("sharing a screen isn't the camera", "tried(screen_().then((s) => { scr = s; }))", "s");
    c.step("camera during a share", "tried(m.getUserMedia({video: true}).then((s) => { cam = s; }))", "cs");
    c.step("a copy keeps the camera on", "copy = cam.clone(); stop(cam)", "cs");
    c.step("until it stops too", "stop(copy)", "s");
    c.step("mic during a share", "tried(m.getUserMedia({audio: true}).then((s) => { mic = s; }))", "ms");
    c.step("the share ends, the mic stays", "stop(scr)", "m");
    c.step("everything on", "tried(screen_().then(() => m.getUserMedia({video: true})))", "cms");
    c.step("leaving the page ends everything", "location.reload()", "");
    c.failures
}
