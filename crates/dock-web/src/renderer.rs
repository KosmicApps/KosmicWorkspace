//! The CEF `App`, shared by every process. In renderer processes it installs the
//! page shims (currently the `Notification` replacement) before page scripts run.

use cef::*;

/// Process message sent from a renderer when a page shows a notification.
/// Arguments: id, title, body, icon URL, tag.
pub(crate) const MSG_NOTIFY: &str = "dock.notify";

const NOTIFICATION_SHIM: &str = include_str!("shims/notification.js");
const BRAND_SHIM: &str = include_str!("shims/brand.js");

pub(crate) fn app(extra_switches: Vec<String>) -> cef::App {
    DockApp::new(extra_switches)
}

wrap_app! {
    struct DockApp {
        extra_switches: Vec<String>,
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
            Some(DockBrowserProcessHandler::new())
        }
    }
}

/// Set once CEF's browser context exists; browsers can only be created after that.
pub(crate) static READY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

wrap_browser_process_handler! {
    struct DockBrowserProcessHandler;

    impl BrowserProcessHandler {
        fn on_context_initialized(&self) {
            READY.store(true, std::sync::atomic::Ordering::SeqCst);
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
            // Top frame only, like Dock's preload.
            if frame.is_none_or(|f| f.is_main() != 1) {
                return;
            }
            let Some(context) = context else { return };
            let Some(global) = context.global() else { return };

            let mut handler = NotifyHandler::new();
            let name = CefString::from("__dockNotify");
            let Some(mut func) = v8_value_create_function(Some(&name), Some(&mut handler)) else {
                return;
            };
            let set = global.set_value_bykey(Some(&name), Some(&mut func), V8Propertyattribute::default());

            let mut retval = None;
            let mut exception = None;
            let ok = context.eval(
                Some(&CefString::from(NOTIFICATION_SHIM)),
                Some(&CefString::from("dock://shims/notification.js")),
                1,
                Some(&mut retval),
                Some(&mut exception),
            );
            let mut brand_exception = None;
            context.eval(
                Some(&CefString::from(BRAND_SHIM)),
                Some(&CefString::from("dock://shims/brand.js")),
                1,
                Some(&mut None),
                Some(&mut brand_exception),
            );
            if let Some(e) = brand_exception {
                eprintln!("dock-web: brand shim failed: {}", CefString::from(&e.message()));
            }
            if exception.is_some() || set != 1 || ok != 1 {
                let err = exception.map(|e| CefString::from(&e.message()).to_string());
                eprintln!("dock-web: notification shim failed (set={set} eval={ok}): {err:?}");
            }
        }
    }
}

wrap_v8_handler! {
    struct NotifyHandler;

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
            let Some(mut msg) = process_message_create(Some(&CefString::from(MSG_NOTIFY))) else {
                return 1;
            };
            if let Some(list) = msg.argument_list() {
                for i in 0..5 {
                    list.set_string(i, Some(&CefString::from(arg(i).as_str())));
                }
            }
            frame.send_process_message(ProcessId::BROWSER, Some(&mut msg));
            1
        }
    }
}
