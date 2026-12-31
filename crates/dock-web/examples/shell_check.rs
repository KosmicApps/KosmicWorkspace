//! Checks what the Dock shell needs from a web view: dialogs, find, permissions,
//! background views and on-demand pumping. No window, no real sites, no camera.
//! Run with `just shell-check`.

use std::path::Path;
use std::pin::pin;
use std::rc::Rc;
use std::time::{Duration, Instant};

use cosmic::iced::futures::StreamExt;
use dock_web::{Close, DialogKind, DownloadState, FindResult, InputEvent, Navigation, Options, WebEvent, WebView, engine};

const PAGE: &str = "<!doctype html><title>start</title><script>window.atStart = matchMedia('(prefers-color-scheme: dark)').matches</script><link rel=icon href='data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAYAAADED76LAAAAEklEQVR4nGNQaPjwHx9mGBkKABNUo8F20FG9AAAAAElFTkSuQmCC'><body style='height:3000px'>
<p>apple pear apple</p><p>apple</p>
<script>
  addEventListener('visibilitychange', () => console.log('[check]' + document.visibilityState));
  addEventListener('resize', () => console.log('[check]size ' + innerWidth));
</script>";

struct Check {
    view: WebView,
    console: Vec<String>,
    claimed: Vec<Navigation>,
    badges: Vec<String>,
    icons: Vec<u32>,
    downloads: Vec<(String, DownloadState)>,
    opened: Vec<String>,
    popup: Option<WebView>,
    /// What the window the page opened logs.
    popup_console: Vec<String>,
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
                    WebEvent::Badge(b) => self.badges.push(b),
                    WebEvent::Icon { png, width } if png.starts_with(b"\x89PNG") => self.icons.push(width),
                    WebEvent::Download(d) => {
                        let name = d.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                        self.downloads.push((name, d.state));
                    }
                    WebEvent::OpenRequested { url, .. } => self.opened.push(url),
                    _ => {}
                }
            }
            if let Some(popup) = self.view.take_popup() {
                self.popup = Some(popup);
            }
            for event in self.popup.iter().flat_map(WebView::take_events) {
                if let WebEvent::Console(line) = event
                    && let Some((_, m)) = line.split_once("[check]")
                {
                    self.popup_console.push(m.to_string());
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
        click(&self.view, x, y);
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

fn click(view: &WebView, x: i32, y: i32) {
    for pressed in [true, false] {
        let button = dock_web::input::MouseButton::Left;
        view.input(InputEvent::MouseButton { button, pressed, x, y, click_count: 1, modifiers: 0 });
    }
}

fn main() {
    let root = std::env::temp_dir().join(format!("dock-shell-check-{}", std::process::id()));
    let config = engine::Config {
        dark: true,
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
    let saved = root.join("saved");
    std::fs::create_dir_all(&saved).expect("a folder for downloads");
    let saved_here = saved.clone();
    let view = WebView::new(Options {
        url: &url,
        profile: Some(&root.join("profile-check")),
        size: (400, 300),
        scale: 1.0,
        hidden: true,
        allow_media: Rc::new(|_| false),
        claim: Rc::new(|n| n.to.starts_with("slack:") || n.to.contains("other.invalid")),
        popup: Rc::new(|url, clicked| clicked && !url.contains("refused")),
        save_as: Rc::new(move |name| saved.join(format!("saved-{name}"))),
        icon: true,
        dark: true,
    })
    .expect("a browser");
    let mut c = Check { view, console: Vec::new(), claimed: Vec::new(),
        badges: Vec::new(),
        icons: Vec::new(),
        downloads: Vec::new(),
        opened: Vec::new(),
        popup: None,
        popup_console: Vec::new(),
        failures: 0,
    };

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

    let ok = c.until(3000, |c| c.icons.iter().any(|w| *w > 0)).await.0;
    c.report("the site's icon arrives", ok);
    let scheme = "matchMedia('(prefers-color-scheme: dark)')";
    c.view.execute_js(&format!("console.log('[check]dark ' + atStart + ' ' + {scheme}.matches)"));
    let ok = c.logged("dark true true").await;
    c.report("a page starts dark when the system is", ok);
    // An embedded page, from another site as far as Chromium is concerned.
    c.view.execute_js(&format!("{{const f = document.createElement('iframe'); f.src = 'data:text/html,<script>const q = {}; const tell = () => parent.postMessage(\"frame \" + q.matches, \"*\"); q.onchange = tell; tell()</script>'; \
         onmessage = (e) => console.log('[check]' + e.data); document.body.append(f); {scheme}.onchange = (e) => console.log('[check]now ' + e.matches)}}", scheme.replace('\'', "\\'")));
    let ok = c.logged("frame true").await;
    c.report("so does a page inside it", ok);
    c.view.set_dark(false);
    let ok = c.until(3000, |c| ["now false", "frame false"].iter().all(|l| c.console.iter().any(|m| m == l))).await.0;
    c.report("both follow a change to light", ok);
    c.console.clear();
    c.view.set_dark(true);
    let ok = c.logged("now true").await;
    c.report("and back", ok);
    // The next page, and one opened after a change.
    c.view.set_dark(false);
    c.view.reload();
    c.until(800, |_| false).await;
    c.console.clear();
    c.view.execute_js("console.log('[check]start ' + atStart)");
    let ok = c.logged("start false").await;
    c.report("the next page starts light too", ok);
    let late = WebView::new(Options { profile: Some(&root.join("profile-check")), ..Options::new(&url) }).expect("a browser");
    let mut said = Vec::new();
    for _ in 0..300 {
        engine::pump();
        tokio::time::sleep(Duration::from_millis(5)).await;
        late.execute_js("window.atStart === undefined || console.log('[check]late ' + atStart)");
        said.extend(late.take_events().into_iter().filter_map(|e| match e { WebEvent::Console(l) => Some(l), _ => None }));
        if said.iter().any(|l| l.contains("late ")) {
            break;
        }
    }
    if !said.iter().any(|l| l.contains("late false")) {
        println!("     new view: {said:?}");
    }
    c.report("and so does a new view", said.iter().any(|l| l.contains("late false")));
    drop(late);
    c.view.set_dark(true);
    c.badges.clear();
    c.view.execute_js("navigator.setAppBadge(3); navigator.setAppBadge(); navigator.setAppBadge(0); navigator.clearAppBadge(); navigator.setAppBadge(-1).catch(() => console.log('[check]refused'))");
    let refused = c.logged("refused").await;
    let ok = c.until(3000, |c| c.badges == ["3", "dot", "0", ""]).await.0;
    c.report("app badges arrive", ok && refused);

    let save = "{const a = document.createElement('a'); a.href = URL.createObjectURL(new Blob(['hello'])); a.download = 'a.txt'; document.body.append(a); a.click()}";
    c.view.execute_js(save);
    let done = ("saved-a.txt".to_string(), DownloadState::Done);
    let ok = c.until(5000, |c| c.downloads.contains(&done)).await.0;
    c.report("a file is saved where the app says", ok && std::fs::read(saved_here.join("saved-a.txt")).is_ok_and(|b| b == b"hello"));
    c.report("and reported from start to end", c.downloads.len() == 2 && c.downloads[0].1 == DownloadState::Running);

    // As "Continue with Google" does it: the window answers the page that opened it.
    let open = |url: &str| format!(
        "document.body.innerHTML = '<div style=\"position:fixed;inset:0\">x</div>'; \
         document.body.firstChild.onclick = () => {{ window.w = window.open('{url}', 'signin', 'width=320,height=280'); \
         console.log('[check]' + (window.w ? 'opened' : 'blocked')); \
         if (window.w) {{ window.onmessage = (e) => console.log('[check]' + e.data); \
         w.document.write('<title>sign in</title><script>onclick = () => {{ opener.postMessage(\"token\", \"*\"); close() }}; \
         setTimeout(() => console.log(\"[check]size \" + innerWidth + \" \" + innerHeight), 300)<\\/script>'); }} }}"
    );
    c.view.execute_js(&open("about:blank"));
    c.until(300, |_| false).await;
    c.click(200, 200);
    let ok = c.logged("opened").await;
    c.report("a page can open a small window", ok && c.popup.is_some());
    let ok = c.until(3000, |c| c.popup_console.iter().any(|l| l == "size 320 280")).await.0;
    if !ok {
        println!("     window: {:?} {:?}", c.popup_console, c.popup.as_ref().map(WebView::size));
    }
    c.report("of the size it wants", ok);
    let ok = c.until(3000, |c| c.popup.as_ref().is_some_and(|p| p.frames_painted() > 0)).await.0;
    c.report("which paints", ok);
    if let Some(popup) = &c.popup {
        click(popup, 100, 100);
    }
    let ok = c.logged("token").await;
    c.report("and answers the page", ok);
    let ok = c.until(3000, |c| c.popup.as_ref().is_some_and(WebView::is_closed)).await.0;
    c.report("then closes itself", ok);
    c.popup = None;
    c.view.execute_js(&open("https://refused.invalid/"));
    c.until(300, |_| false).await;
    c.click(200, 200);
    let ok = c.logged("blocked").await;
    c.report("other windows are left to the app", ok && c.popup.is_none() && c.opened == ["https://refused.invalid/"]);
    c.view.execute_js(&open("about:blank"));
    c.until(300, |_| false).await;
    c.click(200, 200);
    c.logged("opened").await;
    c.popup = None;
    c.until(500, |_| false).await;
    c.view.execute_js("console.log('[check]closed ' + window.w.closed); document.body.innerHTML = ''");
    let ok = c.logged("closed true").await;
    c.report("the app can close one", ok);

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

    // Going to sleep. The page has no unsaved changes at first: it was just reloaded.
    c.view.execute_js("addEventListener('beforeunload', (e) => e.preventDefault()); window.edited = true; localStorage.kept = 'yes'; console.log('[check]set')");
    c.logged("set").await;
    c.click(200, 200);
    c.until(300, |_| false).await;
    c.view.ask_to_close(Close::Quietly);
    let refused = c.until(5000, |c| !c.view.is_closing()).await.0;
    c.until(500, |_| false).await;
    c.report("a page with changes can refuse to close", refused && !c.view.is_closed() && !c.view.has_dialog());
    c.view.execute_js("console.log('[check]' + window.edited)");
    let ok = c.logged("true").await;
    c.report("and stays as it was", ok);
    c.view.ask_to_close(Close::Asking);
    c.until(5000, |c| c.view.has_dialog()).await;
    let ok = c.view.dialog().is_some_and(|d| d.kind == DialogKind::Leave { reload: false });
    c.report("or the user is asked", ok);
    c.view.answer_dialog(false, None);
    c.until(500, |_| false).await;
    c.view.execute_js("console.log('[check]' + window.edited)");
    let ok = c.logged("true").await;
    c.report("and can keep it", ok && !c.view.is_closing() && !c.view.is_closed());
    c.view.ask_to_close(Close::Asking);
    c.until(5000, |c| c.view.has_dialog()).await;
    c.view.answer_dialog(true, None);
    let ok = c.until(5000, |c| c.view.is_closed()).await.0;
    c.report("or let it close", ok);
    let again = || WebView::new(Options { profile: Some(&root.join("profile-check")), size: (400, 300), ..Options::new(&url) }).expect("a browser");
    c.view = again();
    c.until(10_000, |c| c.view.is_created()).await;
    c.until(1000, |_| false).await;
    c.view.execute_js("console.log('[check]kept ' + localStorage.kept)");
    let ok = c.logged("kept yes").await;
    c.report("what it saved is there when it's opened again", ok);
    c.view.ask_to_close(Close::Quietly);
    let ok = c.until(5000, |c| c.view.is_closed()).await.0;
    c.report("a page without changes closes when asked", ok);
    c.view = again();
    c.until(10_000, |c| c.view.is_created()).await;

    c.until(1500, |_| false).await;
    let (_, pumps) = c.until(2000, |_| false).await;
    println!("     idle: {} pumps a second", pumps / 2);
    c.report("idle pumping is slow", pumps / 2 < 40);
    c.failures
}
