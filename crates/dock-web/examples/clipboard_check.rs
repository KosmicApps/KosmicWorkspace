//! End-to-end check of the clipboard bridge (`just clipboard-check`). Opens no window
//! and never touches the system clipboard: `Paste` events carry made-up contents and
//! `Copied` events are only inspected. Exits with 1 if anything fails.

use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use dock_web::clipboard::Image;
use dock_web::input::{KeyInput, MouseButton, flags};
use dock_web::{ClipboardData, InputEvent, Options, WebEvent, WebView, engine};

const PAGE: &str = r#"<!DOCTYPE html><meta charset=utf-8>
<textarea id=t style="position:fixed;inset:0;width:100%;height:100%"></textarea><script>
const say = (m) => console.log('[check]' + m);
let blurs = 0;
addEventListener('blur', () => blurs++);
t.addEventListener('paste', (e) => say('paste trusted=' + e.isTrusted + ' custom=' + e.clipboardData.getData('application/x-dock') +
  ' html=' + e.clipboardData.getData('text/html').includes('<b>') + ' files=' + [...e.clipboardData.files].map((f) => f.type + ':' + f.size)));
const onCopy = (f) => t.addEventListener('copy', (e) => { e.preventDefault(); f(e.clipboardData); }, { once: true });
const onPress = (f) => t.addEventListener('mousedown', () => f().catch((e) => say('failed ' + e)), { once: true });
async function picture(w, h) {
  const c = new OffscreenCanvas(w, h), x = c.getContext('2d'), d = x.createImageData(w, h);
  for (let i = 0; i < d.data.length; i++) d.data[i] = i % 4 == 3 ? 255 : (i * 2654435761 >>> 24) & 0xc0;
  x.putImageData(d, 0, 0);
  return navigator.clipboard.write([new ClipboardItem({ 'image/png': c.convertToBlob() })]);
}
</script>"#;

struct Check {
    views: Vec<WebView>,
    console: Vec<String>,
    copied: Vec<ClipboardData>,
    failures: u32,
}

impl Check {
    fn pump(&mut self) {
        engine::pump();
        for event in self.views.iter().flat_map(WebView::take_events) {
            match event {
                WebEvent::Console(line) => {
                    if let Some((_, m)) = line.split_once("[check]") {
                        self.console.push(m.to_string());
                    }
                }
                WebEvent::Copied(data) => self.copied.push(data),
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(2));
    }

    fn wait(&mut self, ms: u64) {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            self.pump();
        }
    }

    /// Pumps until `done`, for at most 8 s. Returns how long it took.
    fn until(&mut self, done: impl Fn(&Self) -> bool) -> Option<u128> {
        let start = Instant::now();
        while !done(self) {
            if start.elapsed() > Duration::from_secs(8) {
                return None;
            }
            self.pump();
        }
        Some(start.elapsed().as_millis())
    }

    fn report(&mut self, name: &str, ok: bool, detail: String) {
        println!("{} {name}: {detail}", if ok { "ok  " } else { "FAIL" });
        self.failures += !ok as u32;
        self.console.clear();
        self.copied.clear();
    }

    fn js(&mut self, view: usize, code: &str) {
        self.views[view].execute_js(code);
        self.wait(60);
    }

    fn click(&mut self, view: usize) {
        for pressed in [true, false] {
            let button = MouseButton::Left;
            self.views[view].input(InputEvent::MouseButton { button, pressed, x: 50, y: 50, click_count: 1, modifiers: 0 });
        }
    }

    fn paste(&self, view: usize, data: &ClipboardData) {
        self.views[view].input(InputEvent::Paste { key: key('V', 55, flags::CONTROL, None), data: data.clone() });
    }

    /// Asks the page for its text and returns it.
    fn value(&mut self, view: usize) -> String {
        self.js(view, "say('value ' + JSON.stringify(t.value)); t.value = ''");
        self.until(|c| c.console.iter().any(|l| l.starts_with("value ")));
        self.console.iter().rev().find_map(|l| l.strip_prefix("value ")).unwrap_or("none").to_string()
    }

    fn pasted(&self) -> Option<&String> {
        self.console.iter().find(|l| l.starts_with("paste "))
    }
}

fn key(c: char, native: i32, modifiers: u32, text: Option<&str>) -> KeyInput {
    KeyInput { pressed: true, windows_key_code: c as i32, native_key_code: native, text: text.map(Into::into), modifiers }
}

fn text(s: &str) -> ClipboardData {
    ClipboardData { text: Some(s.into()), ..Default::default() }
}

fn image(mime: &str, bytes: Vec<u8>) -> ClipboardData {
    ClipboardData { image: Some(Image { mime: mime.into(), bytes: Arc::new(bytes) }), ..Default::default() }
}

fn bmp(w: u32, h: u32) -> Vec<u8> {
    let size = w * h * 4;
    let mut out = b"BM".to_vec();
    for v in [54 + size, 0, 54, 40, w, h, 1 | 32 << 16, 0, size, 0, 0, 0, 0] {
        out.extend(v.to_le_bytes());
    }
    out.extend((0..size).map(|i| i as u8));
    out
}

fn main() {
    let root = std::env::temp_dir().join(format!("dock-clipboard-check-{}", std::process::id()));
    let config = engine::Config {
        root_cache: root.clone(),
        extra_switches: engine::default_switches(&[], false),
        verbose: false,
    };
    match engine::start(&config).expect("CEF starts") {
        engine::Startup::Helper(code) => std::process::exit(code),
        engine::Startup::Browser => {}
    }
    while !engine::is_ready() {
        engine::pump();
    }
    tracing_subscriber::fmt().with_env_filter("dock_web=info").without_time().init();
    let page = root.join("page.html");
    std::fs::write(&page, PAGE).expect("write the page");
    let url = format!("file://{}", page.display());
    let view = |p: &str| WebView::new(Options { url: &url, profile: Some(&root.join(p)), size: (400, 300), scale: 1.0, hidden: false, allow_media: Rc::new(|_| false), claim: Rc::new(|_| false) }).expect("a browser");
    let views = vec![view("profile-a"), view("profile-b")];
    let mut c = Check { views, console: Vec::new(), copied: Vec::new(), failures: 0 };
    c.until(|c| c.views.iter().all(WebView::is_created));
    c.wait(1200);
    c.views[0].input(InputEvent::Focus(true));
    c.click(0);
    c.wait(200);

    c.paste(0, &text("héllo 🎄"));
    c.views[0].input(InputEvent::Key(key('\r', 36, 0, Some("\r"))));
    let took = c.until(|c| c.pasted().is_some());
    c.wait(100);
    let trusted = c.pasted().is_some_and(|l| l.contains("trusted=true"));
    let value = c.value(0);
    c.report("text, then Enter typed straight after", trusted && value == r#""héllo 🎄\n""#, format!("{value} in {took:?} ms"));

    c.wait(200);
    let echoed = c.copied.len();
    c.report("a paste isn't sent back as a copy", echoed == 0, format!("{echoed} copies"));

    c.paste(0, &ClipboardData { html: Some("<b>rich</b>".into()), ..text("rich") });
    c.until(|c| c.pasted().is_some());
    let line = c.pasted().cloned().unwrap_or_default();
    c.report("formatted text", line.contains("html=true"), line);

    c.js(0, "t.value = 'x'; t.select(); onCopy((d) => { d.setData('text/plain', 'from page'); d.setData('text/html', '<b>from page</b>'); d.setData('application/x-dock', 'kept'); })");
    c.views[0].input(InputEvent::Key(key('C', 54, flags::CONTROL, None)));
    let took = c.until(|c| !c.copied.is_empty());
    let out = c.copied.first().cloned().unwrap_or_default();
    let ok = out.text.as_deref() == Some("from page") && out.html.as_ref().is_some_and(|h| h.contains("<b>"));
    c.report("Ctrl+C reaches the system", ok, format!("{out:?} in {took:?} ms"));

    c.wait(400);
    c.paste(0, &out);
    c.until(|c| c.pasted().is_some());
    let line = c.pasted().cloned().unwrap_or_default();
    c.report("pasting our own copy keeps private formats", line.contains("custom=kept"), line);

    c.js(0, "onPress(() => navigator.clipboard.writeText('via button'))");
    c.click(0);
    let took = c.until(|c| !c.copied.is_empty());
    let out = c.copied.first().cloned().unwrap_or_default();
    c.report("a page's Copy button", out == text("via button"), format!("{out:?} in {took:?} ms"));

    c.js(0, "onPress(() => picture(3840, 2160))");
    c.click(0);
    let took = c.until(|c| !c.copied.is_empty());
    let picture = c.copied.first().cloned().unwrap_or_default();
    c.report("copying a 4K image", picture.image.is_some(), format!("{picture:?} in {took:?} ms"));

    c.wait(400);
    c.paste(0, &text("between"));
    c.until(|c| c.pasted().is_some());
    c.wait(100);
    c.console.clear();
    c.paste(0, &picture);
    let took = c.until(|c| c.pasted().is_some());
    let line = c.pasted().cloned().unwrap_or_default();
    c.report("pasting a 4K image", line.contains("files=image/png:"), format!("{line} in {took:?} ms"));

    c.paste(0, &image("image/bmp", bmp(1920, 1080)));
    let took = c.until(|c| c.pasted().is_some());
    let line = c.pasted().cloned().unwrap_or_default();
    c.report("a BMP becomes PNG", line.contains("files=image/png:"), format!("{line} in {took:?} ms"));

    c.value(0);
    c.paste(0, &image("image/png", b"not a picture".to_vec()));
    c.views[0].input(InputEvent::Key(key('Z', 52, 0, Some("z"))));
    c.wait(700);
    let line = c.pasted().cloned();
    let value = c.value(0);
    c.report("a broken image is dropped, typing goes on", line.is_none() && value == "\"z\"", format!("{line:?} {value}"));

    c.js(0, "say('blurs ' + blurs)");
    c.until(|c| !c.console.is_empty());
    let line = c.console.first().cloned().unwrap_or_default();
    c.report("the page never lost focus", line == "blurs 0", line);

    c.views[0].input(InputEvent::Focus(false));
    c.views[1].input(InputEvent::Focus(true));
    c.click(1);
    c.wait(200);
    c.paste(1, &text("other profile"));
    c.until(|c| c.pasted().is_some());
    let value = c.value(1);
    c.report("a second profile", value == "\"other profile\"", value);

    c.wait(5200);
    c.js(1, "navigator.clipboard.writeText('sneaky').then(() => say('wrote'), (e) => say('refused ' + e.name))");
    c.wait(500);
    let (copies, line) = (c.copied.len(), c.console.first().cloned().unwrap_or_default());
    c.report("no copy without a recent click or key", copies == 0, format!("{copies} copies, page says: {line}"));

    let failures = c.failures;
    drop(c);
    engine::shutdown();
    let _ = std::fs::remove_dir_all(&root);
    println!("{}", if failures == 0 { "all passed".to_string() } else { format!("{failures} failed") });
    std::process::exit((failures > 0) as i32);
}
