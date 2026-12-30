//! Checks what the Dock shell needs from a web view: dialogs, find, permissions,
//! background views and on-demand pumping. No window, no real sites, no camera.
//! Run with `just shell-check`.

use std::path::Path;
use std::pin::pin;
use std::rc::Rc;
use std::time::{Duration, Instant};

use cosmic::iced::futures::StreamExt;
use dock_web::{DialogKind, FindResult, InputEvent, Navigation, Options, WebEvent, WebView, engine};

const PAGE: &str = "<!doctype html><title>start</title><body style='height:3000px'>
<p>apple pear apple</p><p>apple</p>
<script>
  addEventListener('visibilitychange', () => console.log('[check]' + document.visibilityState));
  addEventListener('resize', () => console.log('[check]size ' + innerWidth));
</script>";

struct Check {
    view: WebView,
    console: Vec<String>,
    claimed: Vec<Navigation>,
    failures: u32,
}

impl Check {
    /// Runs until `done`, pumping only when the engine asks. Returns the pumps used.
    async fn until(&mut self, ms: u64, done: impl Fn(&Self) -> bool) -> (bool, u32) {
        let end = Instant::now() + Duration::from_millis(ms);
        let mut requests = pin!(engine::pump_requests());
        let mut pumps = 0;
        while !done(self) {
            if Instant::now() > end {
                return (false, pumps);
            }
            requests.next().await;
            engine::pump();
            pumps += 1;
            for event in self.view.take_events() {
                match event {
                    WebEvent::Console(line) => {
                        if let Some((_, m)) = line.split_once("[check]") {
                            self.console.push(m.to_string());
                        }
                    }
                    WebEvent::Claimed(n) => self.claimed.push(n),
                    _ => {}
                }
            }
        }
        (true, pumps)
    }

    async fn logged(&mut self, line: &str) -> bool {
        let ok = self.until(3000, |c| c.console.iter().any(|l| l == line)).await.0;
        if !ok {
            println!("     console: {:?}", self.console);
        }
        self.console.clear();
        ok
    }

    fn report(&mut self, name: &str, ok: bool) {
        println!("{} {name}", if ok { "ok  " } else { "FAIL" });
        self.failures += !ok as u32;
    }

    fn click(&self, x: i32, y: i32) {
        for pressed in [true, false] {
            self.view.input(InputEvent::MouseButton {
                button: dock_web::input::MouseButton::Left,
                pressed,
                x,
                y,
                click_count: 1,
                modifiers: 0,
            });
        }
    }

    /// Runs `js`, clicks if asked, and returns the one navigation claimed.
    async fn claims(&mut self, js: &str, click: bool) -> Option<Navigation> {
        self.claimed.clear();
        self.view.execute_js(js);
        self.until(200, |_| false).await;
        if click {
            self.click(200, 200);
        }
        self.until(3000, |c| !c.claimed.is_empty()).await;
        self.until(300, |_| false).await;
        (self.claimed.len() == 1).then(|| self.claimed.remove(0))
    }

    async fn dialog(&mut self, js: &str) -> Option<dock_web::PageDialog> {
        self.view.execute_js(js);
        self.until(3000, |c| c.view.has_dialog()).await;
        self.view.dialog()
    }
}

fn main() {
    let root = std::env::temp_dir().join(format!("dock-shell-check-{}", std::process::id()));
    let config = engine::Config {
        root_cache: root.clone(),
        extra_switches: engine::default_switches(&["use-fake-device-for-media-stream".into()], false),
        verbose: false,
    };
    match engine::start(&config) {
        Ok(engine::Startup::Helper(code)) => std::process::exit(code),
        Ok(engine::Startup::Browser) => {}
        Err(e) => {
            eprintln!("shell-check: {e}");
            std::process::exit(1);
        }
    }
    let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().expect("a runtime");
    let failures = runtime.block_on(run(&root));
    engine::shutdown();
    let _ = std::fs::remove_dir_all(&root);
    println!("{}", if failures == 0 { "all passed".to_string() } else { format!("{failures} failed") });
    std::process::exit((failures > 0) as i32);
}

async fn run(root: &Path) -> u32 {
    let page = root.join("page.html");
    std::fs::write(&page, PAGE).expect("the page is written");
    let url = format!("file://{}", page.display());
    while !engine::is_ready() {
        engine::pump();
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let view = WebView::new(Options {
        url: &url,
        profile: Some(&root.join("profile-check")),
        size: (400, 300),
        scale: 1.0,
        hidden: true,
        allow_media: Rc::new(|_| false),
        claim: Rc::new(|n| n.to.starts_with("slack:") || n.to.contains("other.invalid")),
    })
    .expect("a browser");
    let mut c = Check { view, console: Vec::new(), claimed: Vec::new(), failures: 0 };

    let created = c.until(10_000, |c| c.view.is_created()).await.0;
    c.report("the browser is created with on-demand pumping", created);
    c.until(1500, |_| false).await;
    c.view.execute_js("console.log('[check]' + document.visibilityState)");
    let ok = c.logged("hidden").await;
    c.report("a view can start in the background", ok);
    let before = c.view.frames_painted();
    c.view.execute_js("document.body.style.background = 'red'");
    c.until(500, |_| false).await;
    let ok = c.view.frames_painted() == before;
    c.report("a background view doesn't paint", ok);

    c.view.set_hidden(false);
    let ok = c.logged("visible").await;
    c.report("it's told when it comes to the front", ok);
    let ok = c.until(2000, |c| c.view.frames_painted() > before).await.0;
    c.report("and paints", ok);
    c.view.input(InputEvent::Resized { width: 500, height: 300 });
    let ok = c.logged("size 500").await || c.logged("size 485").await;
    c.report("resizing reaches the page", ok);

    let d = c.dialog("alert('hi'); console.log('[check]after alert')").await;
    c.report("alert() asks", d.is_some_and(|d| d.kind == DialogKind::Alert && d.message == "hi"));
    let waited = !c.console.iter().any(|l| l == "after alert");
    c.report("and the page waits", waited);
    c.view.answer_dialog(true, None);
    let ok = c.logged("after alert").await;
    c.report("then carries on", ok);
    for (answer, want) in [(true, "true"), (false, "false")] {
        c.dialog("console.log('[check]' + confirm('sure?'))").await;
        c.view.answer_dialog(answer, None);
        let ok = c.logged(want).await;
        c.report(&format!("confirm() returns {want}"), ok);
    }
    let d = c.dialog("console.log('[check]' + prompt('name?', 'Ann'))").await;
    c.report("prompt() offers its default", d.is_some_and(|d| d.kind == DialogKind::Prompt("Ann".into())));
    c.view.answer_dialog(true, Some("Zoë"));
    let ok = c.logged("Zoë").await;
    c.report("and returns the answer", ok);
    c.dialog("console.log('[check]' + prompt('name?'))").await;
    c.view.answer_dialog(false, None);
    let ok = c.logged("null").await;
    c.report("or null when cancelled", ok);

    c.view.find("apple", true, false);
    let ok = c.until(3000, |c| c.view.find_result() == Some(FindResult { current: 1, total: 3 })).await.0;
    c.report("find counts matches", ok);
    c.view.find("apple", true, true);
    let ok = c.until(3000, |c| c.view.find_result() == Some(FindResult { current: 2, total: 3 })).await.0;
    c.report("and moves on", ok);
    c.view.stop_find();

    c.view.execute_js(
        "navigator.mediaDevices.getUserMedia({audio: true}).then(() => 'granted', (e) => e.name).then((r) => console.log('[check]' + r))",
    );
    let ok = c.logged("NotAllowedError").await;
    c.report("the microphone is refused when the app says so", ok);

    let cover = "document.body.innerHTML = '<a href=\"https://other.invalid/x\" style=\"position:fixed;inset:0\">x</a>'";
    let n = c.claims(cover, true).await;
    let ok = n.is_some_and(|n| n.clicked && n.from == url && n.to == "https://other.invalid/x");
    c.report("a clicked link can be claimed", ok);
    let n = c.claims("location.href = 'slack://channel?team=T1&id=C1'", false).await;
    c.report("so can a call to another program", n.is_some_and(|n| n.to == "slack://channel?team=T1&id=C1"));
    let frame = "document.body.append(Object.assign(document.createElement('iframe'), {src: 'slack://open?team=T1'}))";
    let n = c.claims(frame, false).await;
    c.report("even from an embedded frame", n.is_some_and(|n| n.to.starts_with("slack://open")));
    c.view.execute_js("document.body.innerHTML = ''; console.log('[check]' + document.title)");
    let ok = c.logged("start").await;
    c.report("and the page stays", ok);

    c.view.execute_js("addEventListener('beforeunload', (e) => e.preventDefault()); console.log('[check]set')");
    c.logged("set").await;
    // Browsers only ask if the user has touched the page.
    c.view.input(InputEvent::Focus(true));
    c.click(200, 200);
    c.until(300, |_| false).await;
    c.view.execute_js("window.edited = true");
    for (leave, name, want) in [(false, "staying keeps the page", "true"), (true, "leaving reloads it", "undefined")] {
        c.view.reload();
        c.until(3000, |c| c.view.has_dialog()).await;
        let ok = c.view.dialog().is_some_and(|d| d.kind == DialogKind::Leave { reload: true });
        c.report("leaving a page with changes asks", ok);
        c.view.answer_dialog(leave, None);
        c.until(800, |_| false).await;
        c.view.execute_js("console.log('[check]' + window.edited)");
        let ok = c.logged(want).await;
        c.report(name, ok);
    }

    c.until(1500, |_| false).await;
    let (_, pumps) = c.until(2000, |_| false).await;
    println!("     idle: {} pumps a second", pumps / 2);
    c.report("idle pumping is slow", pumps / 2 < 40);
    c.failures
}
