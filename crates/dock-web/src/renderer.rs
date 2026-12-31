//! The CEF `App`, shared by every process. In renderer processes it installs the
//! page shims (currently the `Notification` replacement) before page scripts run.

use cef::*;

/// Process message sent from a renderer when a page shows a notification.
/// Arguments: id, title, body, icon URL, tag.
pub(crate) const MSG_NOTIFY: &str = "dock.notify";
/// Process message sent when a page calls `getDisplayMedia`. Argument: request id.
pub(crate) const MSG_SHARE: &str = "dock.share";
/// Process message sent when a page starts or stops a camera or a screen share.
/// Arguments: "1" if a camera is on, "1" if a screen is shared.
pub(crate) const MSG_MEDIA: &str = "dock.media";

/// Process message sent when a page sets its app badge. Argument: a number, "dot", or
/// nothing to clear it.
pub(crate) const MSG_BADGE: &str = "dock.badge";

/// Process message sent when a frame starts or stops playing sound or a call.
/// Arguments: "1" for sound, "1" for a call.
pub(crate) const MSG_BUSY: &str = "dock.busy";

const NOTIFICATION_SHIM: &str = include_str!("shims/notification.js");
const BRAND_SHIM: &str = include_str!("shims/brand.js");
const DISPLAY_MEDIA_SHIM: &str = include_str!("shims/display_media.js");
const BADGE_SHIM: &str = include_str!("shims/badge.js");
const MEDIA_USE_SHIM: &str = include_str!("shims/media_use.js");
const BUSY_SHIM: &str = include_str!("shims/busy.js");

type Native = (&'static str, &'static str, usize);
type Shim = (&'static str, &'static str);

/// For every frame: functions as (name, message, arguments), and scripts as (file, source).
const EVERY_FRAME: (&[Native], &[Shim]) = (&[("__dockBusy", MSG_BUSY, 2)], &[("busy.js", BUSY_SHIM)]);
/// For the top frame only, like Dock's preload.
const TOP_FRAME: (&[Native], &[Shim]) = (
    &[
        ("__dockNotify", MSG_NOTIFY, 5),
        ("__dockShare", MSG_SHARE, 1),
        ("__dockMedia", MSG_MEDIA, 2),
        ("__dockBadge", MSG_BADGE, 1),
    ],
    &[
        ("notification.js", NOTIFICATION_SHIM),
        ("brand.js", BRAND_SHIM),
        ("display_media.js", DISPLAY_MEDIA_SHIM),
        ("media_use.js", MEDIA_USE_SHIM),
        ("badge.js", BADGE_SHIM),
    ],
);

pub(crate) fn app(extra_switches: Vec<String>, verbose: bool) -> cef::App {
    DockApp::new(extra_switches, verbose)
}

wrap_app! {
    struct DockApp {
        extra_switches: Vec<String>,
        verbose: bool,
    }

    impl App {
        fn on_before_command_line_processing(
            &self,
            process_type: Option<&CefString>,
            command_line: Option<&mut CommandLine>,
        ) {
            // Only the browser process: helpers inherit what they need from it.
            if process_type.is_some_and(|t| !t.to_string().is_empty()) {
                return;
            }
            let Some(cmd) = command_line else { return };
            for switch in &self.extra_switches {
                match switch.split_once('=') {
                    Some((name, value)) => cmd.append_switch_with_value(
                        Some(&CefString::from(name)),
                        Some(&CefString::from(value)),
                    ),
                    None => cmd.append_switch(Some(&CefString::from(switch.as_str()))),
                }
            }
        }

        fn render_process_handler(&self) -> Option<RenderProcessHandler> {
            Some(DockRenderProcessHandler::new())
        }

        fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
            Some(DockBrowserProcessHandler::new(self.verbose))
        }
    }
}

/// Set once CEF's browser context exists; browsers can only be created after that.
pub(crate) static READY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

wrap_browser_process_handler! {
    struct DockBrowserProcessHandler {
        verbose: bool,
    }

    impl BrowserProcessHandler {
        // During video calls Chromium's GPU process logs "Could not find or create a
        // backing for stream kMemory" for every frame, then takes another path that works.
        // Installed, that would fill the system journal, so it only logs fatal errors.
        // The GPU process is forked from the unsandboxed zygote, which has already set up
        // logging, so the zygote is what needs the switch.
        fn on_before_child_process_launch(&self, command_line: Option<&mut CommandLine>) {
            let Some(cmd) = command_line else { return };
            let kind = CefString::from(&cmd.switch_value(Some(&CefString::from("type")))).to_string();
            let unsandboxed = cmd.has_switch(Some(&CefString::from("no-zygote-sandbox"))) == 1;
            if kind == "zygote" && unsandboxed && !self.verbose {
                let name = CefString::from("log-severity");
                cmd.remove_switch(Some(&name));
                cmd.append_switch_with_value(Some(&name), Some(&CefString::from("fatal")));
            }
        }

        fn on_context_initialized(&self) {
            READY.store(true, std::sync::atomic::Ordering::SeqCst);
        }

        // Called from any thread.
        fn on_schedule_message_pump_work(&self, delay_ms: i64) {
            crate::engine::schedule(std::time::Duration::from_millis(delay_ms.max(0) as u64));
        }
    }
}

wrap_render_process_handler! {
    struct DockRenderProcessHandler;

    impl RenderProcessHandler {
        fn on_context_created(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            context: Option<&mut V8Context>,
        ) {
            let Some(frame) = frame else { return };
            let Some(context) = context else { return };
            let Some(global) = context.global() else { return };
            let top: &[_] = if frame.is_main() == 1 { &[EVERY_FRAME, TOP_FRAME] } else { &[EVERY_FRAME] };

            for &(name, message, args) in top.iter().flat_map(|(natives, _)| *natives) {
                let mut handler = ForwardHandler::new(message, args);
                let name = CefString::from(name);
                let installed = v8_value_create_function(Some(&name), Some(&mut handler)).map(|mut func| {
                    global.set_value_bykey(Some(&name), Some(&mut func), V8Propertyattribute::default())
                });
                if installed != Some(1) {
                    eprintln!("dock-web: could not install {name}");
                }
            }
            for &(file, source) in top.iter().flat_map(|(_, shims)| *shims) {
                let mut exception = None;
                let ok = context.eval(
                    Some(&CefString::from(source)),
                    Some(&CefString::from(format!("dock://shims/{file}").as_str())),
                    1,
                    Some(&mut None),
                    Some(&mut exception),
                );
                if ok != 1 || exception.is_some() {
                    let err = exception.map(|e| CefString::from(&e.message()).to_string());
                    eprintln!("dock-web: shim {file} failed: {err:?}");
                }
            }
        }
    }
}

// Sends its first `args` string arguments to the browser process as `message`.
wrap_v8_handler! {
    struct ForwardHandler {
        message: &'static str,
        args: usize,
    }

    impl V8Handler {
        fn execute(
            &self,
            _name: Option<&CefString>,
            _object: Option<&mut V8Value>,
            arguments: Option<&[Option<V8Value>]>,
            _retval: Option<&mut Option<V8Value>>,
            _exception: Option<&mut CefString>,
        ) -> ::std::os::raw::c_int {
            let args = arguments.unwrap_or_default();
            let arg = |i: usize| -> String {
                match args.get(i) {
                    Some(Some(v)) if v.is_string() == 1 => CefString::from(&v.string_value()).to_string(),
                    _ => String::new(),
                }
            };
            let Some(frame) = v8_context_get_current_context().and_then(|c| c.frame()) else {
                return 1;
            };
            let Some(mut msg) = process_message_create(Some(&CefString::from(self.message))) else {
                return 1;
            };
            if let Some(list) = msg.argument_list() {
                for i in 0..self.args {
                    list.set_string(i, Some(&CefString::from(arg(i).as_str())));
                }
            }
            frame.send_process_message(ProcessId::BROWSER, Some(&mut msg));
            1
        }
    }
}
