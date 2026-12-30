//! CEF callbacks for one browser. They run on CEF's UI thread (the main thread) and
//! only record what happened in [`Shared`](crate::view::Shared).

// The wrap_* macros generate constructors taking one argument per field.
#![allow(clippy::too_many_arguments)]

use cef::*;
use cosmic::iced::{Rectangle, mouse::Interaction};

use crate::clipboard::{self, MailRef};
use crate::renderer::{MSG_MEDIA, MSG_NOTIFY, MSG_SHARE};
use crate::surface::Region;
use crate::view::{DialogKind, FindResult, Navigation, PageDialog, SharedRef, WebEvent};

pub(crate) fn client(shared: SharedRef, helper: Option<MailRef>) -> Client {
    DockClient::new(
        DockRenderHandler::new(shared.clone()),
        DockDisplayHandler::new(shared.clone()),
        DockLifeSpanHandler::new(shared.clone()),
        DockLoadHandler::new(shared.clone()),
        DockPermissionHandler::new(shared.clone()),
        DockJsdialogHandler::new(shared.clone()),
        DockFindHandler::new(shared.clone()),
        DockRequestHandler::new(DockResourceRequestHandler::new(helper), shared.clone()),
        shared,
    )
}

fn string(s: Option<&CefString>) -> String {
    s.map(|s| s.to_string()).unwrap_or_default()
}

fn push(shared: &SharedRef, event: WebEvent) {
    shared.borrow_mut().events.push(event);
}

wrap_client! {
    struct DockClient {
        render: RenderHandler,
        display: DisplayHandler,
        life_span: LifeSpanHandler,
        load: LoadHandler,
        permission: PermissionHandler,
        jsdialog: JsdialogHandler,
        find: FindHandler,
        request: RequestHandler,
        shared: SharedRef,
    }

    impl Client {
        fn render_handler(&self) -> Option<RenderHandler> {
            Some(self.render.clone())
        }
        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(self.display.clone())
        }
        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(self.life_span.clone())
        }
        fn load_handler(&self) -> Option<LoadHandler> {
            Some(self.load.clone())
        }
        fn permission_handler(&self) -> Option<PermissionHandler> {
            Some(self.permission.clone())
        }
        fn jsdialog_handler(&self) -> Option<JsdialogHandler> {
            Some(self.jsdialog.clone())
        }
        fn find_handler(&self) -> Option<FindHandler> {
            Some(self.find.clone())
        }
        fn request_handler(&self) -> Option<RequestHandler> {
            Some(self.request.clone())
        }

        fn on_process_message_received(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _source_process: ProcessId,
            message: Option<&mut ProcessMessage>,
        ) -> ::std::os::raw::c_int {
            let Some(message) = message else { return 0 };
            let name = CefString::from(&message.name()).to_string();
            if ![MSG_NOTIFY, MSG_SHARE, MSG_MEDIA].contains(&name.as_str()) {
                return 0;
            }
            let Some(args) = message.argument_list() else { return 1 };
            let arg = |i| CefString::from(&args.string(i)).to_string();
            if name == MSG_MEDIA {
                self.shared.borrow_mut().media_changed(|m| (m.page_camera, m.page_screen) = (arg(0) == "1", arg(1) == "1"));
                return 1;
            }
            if name == MSG_SHARE {
                push(&self.shared, WebEvent::ShareRequested { id: arg(0) });
                return 1;
            }
            push(&self.shared, WebEvent::Notification {
                id: arg(0),
                title: arg(1),
                body: arg(2),
                icon: arg(3),
                tag: arg(4),
            });
            1
        }
    }
}

wrap_render_handler! {
    struct DockRenderHandler {
        shared: SharedRef,
    }

    impl RenderHandler {
        fn view_rect(&self, _browser: Option<&mut Browser>, rect: Option<&mut Rect>) {
            if let Some(rect) = rect {
                let s = self.shared.borrow();
                rect.x = 0;
                rect.y = 0;
                rect.width = s.width as _;
                rect.height = s.height as _;
            }
        }

        fn screen_info(
            &self,
            _browser: Option<&mut Browser>,
            screen_info: Option<&mut ScreenInfo>,
        ) -> ::std::os::raw::c_int {
            let Some(info) = screen_info else { return 0 };
            let s = self.shared.borrow();
            info.device_scale_factor = s.scale;
            let rect = Rect { x: 0, y: 0, width: s.width as _, height: s.height as _ };
            info.rect = rect.clone();
            info.available_rect = rect;
            1
        }

        fn on_popup_show(&self, _browser: Option<&mut Browser>, show: ::std::os::raw::c_int) {
            if show == 0 {
                let mut s = self.shared.borrow_mut();
                s.popup_rect = None;
                s.frame.lock().unwrap_or_else(|e| e.into_inner()).hide_popup();
            }
        }

        fn on_popup_size(&self, _browser: Option<&mut Browser>, rect: Option<&Rect>) {
            if let Some(rect) = rect {
                self.shared.borrow_mut().popup_rect = Some(rect.clone());
            }
        }

        fn on_paint(
            &self,
            _browser: Option<&mut Browser>,
            type_: PaintElementType,
            dirty_rects: Option<&[Rect]>,
            buffer: *const u8,
            width: ::std::os::raw::c_int,
            height: ::std::os::raw::c_int,
        ) {
            if buffer.is_null() || width <= 0 || height <= 0 {
                return;
            }
            let (width, height) = (width as u32, height as u32);
            // SAFETY: CEF passes a BGRA buffer of width × height pixels that stays
            // valid for the duration of this call.
            let bgra = unsafe { std::slice::from_raw_parts(buffer, width as usize * height as usize * 4) };
            let mut s = self.shared.borrow_mut();
            let scale = s.scale;
            let mut frame = s.frame.lock().unwrap_or_else(|e| e.into_inner());
            if type_ == PaintElementType::POPUP {
                // The popup's position is in logical pixels; its buffer is physical.
                let Some(rect) = s.popup_rect.clone() else { return };
                let at = |v: i32| (v.max(0) as f32 * scale).round() as u32;
                frame.paint_popup(bgra, Region { x: at(rect.x), y: at(rect.y), width, height });
            } else {
                // Dirty rects are in the buffer's (physical) pixels.
                let dirty: Vec<Region> = dirty_rects
                    .unwrap_or_default()
                    .iter()
                    .filter(|r| r.width > 0 && r.height > 0)
                    .map(|r| Region {
                        x: r.x.max(0) as u32,
                        y: r.y.max(0) as u32,
                        width: r.width as u32,
                        height: r.height as u32,
                    })
                    .collect();
                frame.paint(bgra, width, height, &dirty);
                drop(frame);
                s.frames_painted += 1;
            }
        }

        fn on_ime_composition_range_changed(
            &self,
            _browser: Option<&mut Browser>,
            _selected_range: Option<&cef::Range>,
            character_bounds: Option<&[Rect]>,
        ) {
            if let Some(r) = character_bounds.and_then(|b| b.last()) {
                self.shared.borrow_mut().ime_caret = Some(Rectangle {
                    x: (r.x + r.width) as f32,
                    y: r.y as f32,
                    width: 1.0,
                    height: r.height.max(1) as f32,
                });
            }
        }
    }
}

wrap_display_handler! {
    struct DockDisplayHandler {
        shared: SharedRef,
    }

    impl DisplayHandler {
        fn on_title_change(&self, _browser: Option<&mut Browser>, title: Option<&CefString>) {
            push(&self.shared, WebEvent::TitleChanged(string(title)));
        }

        fn on_address_change(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            url: Option<&CefString>,
        ) {
            if frame.is_some_and(|f| f.is_main() == 1) {
                push(&self.shared, WebEvent::AddressChanged(string(url)));
            }
        }

        fn on_cursor_change(
            &self,
            _browser: Option<&mut Browser>,
            _cursor: ::std::os::raw::c_ulong,
            type_: CursorType,
            _custom_cursor_info: Option<&CursorInfo>,
        ) -> ::std::os::raw::c_int {
            self.shared.borrow_mut().cursor = interaction(type_);
            1
        }

        fn on_console_message(
            &self,
            _browser: Option<&mut Browser>,
            _level: LogSeverity,
            message: Option<&CefString>,
            source: Option<&CefString>,
            line: ::std::os::raw::c_int,
        ) -> ::std::os::raw::c_int {
            push(&self.shared, WebEvent::Console(format!("{}:{line}: {}", string(source), string(message))));
            0
        }

        fn on_media_access_change(
            &self,
            _browser: Option<&mut Browser>,
            has_video_access: ::std::os::raw::c_int,
            has_audio_access: ::std::os::raw::c_int,
        ) {
            let (video, mic) = (has_video_access == 1, has_audio_access == 1);
            self.shared.borrow_mut().media_changed(|m| {
                if m.video && !video {
                    // Also covers pages that are left without saying they stopped.
                    (m.page_camera, m.page_screen) = (false, false);
                }
                (m.video, m.mic) = (video, mic);
            });
        }
    }
}

fn interaction(cursor: CursorType) -> Interaction {
    match cursor {
        CursorType::HAND => Interaction::Pointer,
        CursorType::IBEAM => Interaction::Text,
        CursorType::CROSS => Interaction::Crosshair,
        CursorType::WAIT => Interaction::Wait,
        CursorType::HELP => Interaction::Help,
        CursorType::EASTRESIZE | CursorType::WESTRESIZE | CursorType::EASTWESTRESIZE => Interaction::ResizingHorizontally,
        CursorType::COLUMNRESIZE => Interaction::ResizingColumn,
        CursorType::NORTHRESIZE | CursorType::SOUTHRESIZE | CursorType::NORTHSOUTHRESIZE => Interaction::ResizingVertically,
        CursorType::ROWRESIZE => Interaction::ResizingRow,
        CursorType::NORTHEASTRESIZE | CursorType::SOUTHWESTRESIZE | CursorType::NORTHEASTSOUTHWESTRESIZE => {
            Interaction::ResizingDiagonallyUp
        }
        CursorType::NORTHWESTRESIZE | CursorType::SOUTHEASTRESIZE | CursorType::NORTHWESTSOUTHEASTRESIZE => {
            Interaction::ResizingDiagonallyDown
        }
        CursorType::MOVE => Interaction::Move,
        CursorType::NOTALLOWED => Interaction::NotAllowed,
        CursorType::NODROP => Interaction::NoDrop,
        CursorType::GRAB => Interaction::Grab,
        CursorType::GRABBING => Interaction::Grabbing,
        CursorType::ZOOMIN => Interaction::ZoomIn,
        CursorType::ZOOMOUT => Interaction::ZoomOut,
        CursorType::CELL => Interaction::Cell,
        CursorType::ALIAS => Interaction::Alias,
        CursorType::COPY => Interaction::Copy,
        CursorType::PROGRESS => Interaction::Progress,
        CursorType::CONTEXTMENU => Interaction::ContextMenu,
        CursorType::NONE => Interaction::Hidden,
        _ => Interaction::Idle,
    }
}

wrap_life_span_handler! {
    struct DockLifeSpanHandler {
        shared: SharedRef,
    }

    impl LifeSpanHandler {
        fn on_after_created(&self, browser: Option<&mut Browser>) {
            let Some(browser) = browser else { return };
            let close = {
                let mut s = self.shared.borrow_mut();
                s.browser = Some(browser.clone());
                (s.close_when_created, s.hidden, s.focused)
            };
            let Some(host) = browser.host() else { return };
            let (close, hidden, focused) = close;
            if close {
                host.close_browser(1);
                return;
            }
            // Asked for before the browser existed.
            if hidden {
                host.was_hidden(1);
            }
            if focused {
                host.set_focus(1);
            }
        }

        fn on_before_close(&self, _browser: Option<&mut Browser>) {
            {
                let mut s = self.shared.borrow_mut();
                s.browser = None;
                s.dialog = None;
            }
            crate::view::browser_closed();
        }

        fn on_before_popup(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _popup_id: ::std::os::raw::c_int,
            target_url: Option<&CefString>,
            _target_frame_name: Option<&CefString>,
            _target_disposition: WindowOpenDisposition,
            user_gesture: ::std::os::raw::c_int,
            _popup_features: Option<&PopupFeatures>,
            _window_info: Option<&mut WindowInfo>,
            _client: Option<&mut Option<Client>>,
            _settings: Option<&mut BrowserSettings>,
            _extra_info: Option<&mut Option<DictionaryValue>>,
            _no_javascript_access: Option<&mut ::std::os::raw::c_int>,
        ) -> ::std::os::raw::c_int {
            push(&self.shared, WebEvent::OpenRequested { url: string(target_url), user_gesture: user_gesture == 1 });
            // Cancel: the app decides where it goes.
            1
        }
    }
}

wrap_load_handler! {
    struct DockLoadHandler {
        shared: SharedRef,
    }

    impl LoadHandler {
        fn on_loading_state_change(
            &self,
            _browser: Option<&mut Browser>,
            is_loading: ::std::os::raw::c_int,
            _can_go_back: ::std::os::raw::c_int,
            _can_go_forward: ::std::os::raw::c_int,
        ) {
            push(&self.shared, WebEvent::LoadingChanged(is_loading == 1));
        }
    }
}

wrap_permission_handler! {
    struct DockPermissionHandler {
        shared: SharedRef,
    }

    impl PermissionHandler {
        // Camera, microphone and screen are up to the app. Phase 2 adds per-app rules
        // for the rest.
        fn on_request_media_access_permission(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            requesting_origin: Option<&CefString>,
            requested_permissions: u32,
            callback: Option<&mut MediaAccessCallback>,
        ) -> ::std::os::raw::c_int {
            let Some(callback) = callback else { return 0 };
            let origin = string(requesting_origin);
            let allow = self.shared.borrow().allow_media.clone();
            if !allow(&origin) {
                callback.cancel();
                tracing::info!("[permission] refused {} for {origin}", media_names(requested_permissions));
                return 1;
            }
            callback.cont(requested_permissions);
            // Remember it, so the site's permission checks report "granted" from now on.
            let context = browser.and_then(|b| b.host()).and_then(|h| h.request_context());
            if let (Some(context), Some(origin)) = (context, requesting_origin) {
                for (bit, kind) in [(1, ContentSettingTypes::MEDIASTREAM_MIC), (2, ContentSettingTypes::MEDIASTREAM_CAMERA)] {
                    if requested_permissions & bit != 0 {
                        context.set_content_setting(Some(origin), Some(origin), kind, ContentSettingValues::ALLOW);
                    }
                }
            }
            push(&self.shared, WebEvent::PermissionGranted {
                origin,
                what: format!("media {}", media_names(requested_permissions)),
            });
            1
        }

        fn on_show_permission_prompt(
            &self,
            _browser: Option<&mut Browser>,
            _prompt_id: u64,
            requesting_origin: Option<&CefString>,
            requested_permissions: u32,
            callback: Option<&mut PermissionPromptCallback>,
        ) -> ::std::os::raw::c_int {
            let Some(callback) = callback else { return 0 };
            let origin = string(requesting_origin);
            let allow = self.shared.borrow().allow_media.clone();
            let ordinary = requested_permissions & !(ORDINARY_PERMISSIONS | MEDIA_PERMISSIONS) == 0;
            if !ordinary || (requested_permissions & MEDIA_PERMISSIONS != 0 && !allow(&origin)) {
                callback.cont(PermissionRequestResult::DENY);
                tracing::info!("[permission] refused 0x{requested_permissions:x} for {origin}");
                return 1;
            }
            callback.cont(PermissionRequestResult::ACCEPT);
            push(&self.shared, WebEvent::PermissionGranted {
                origin,
                what: format!("prompt 0x{requested_permissions:x}"),
            });
            1
        }
    }
}

const fn bit(kind: sys::cef_permission_request_types_t) -> u32 {
    kind as u32
}

/// Permissions every app gets.
const ORDINARY_PERMISSIONS: u32 = bit(sys::cef_permission_request_types_t::CEF_PERMISSION_TYPE_NOTIFICATIONS)
    | bit(sys::cef_permission_request_types_t::CEF_PERMISSION_TYPE_CLIPBOARD)
    | bit(sys::cef_permission_request_types_t::CEF_PERMISSION_TYPE_DISK_QUOTA)
    | bit(sys::cef_permission_request_types_t::CEF_PERMISSION_TYPE_STORAGE_ACCESS)
    | bit(sys::cef_permission_request_types_t::CEF_PERMISSION_TYPE_TOP_LEVEL_STORAGE_ACCESS)
    | bit(sys::cef_permission_request_types_t::CEF_PERMISSION_TYPE_IDENTITY_PROVIDER);
const MEDIA_PERMISSIONS: u32 = bit(sys::cef_permission_request_types_t::CEF_PERMISSION_TYPE_CAMERA_STREAM)
    | bit(sys::cef_permission_request_types_t::CEF_PERMISSION_TYPE_MIC_STREAM)
    | bit(sys::cef_permission_request_types_t::CEF_PERMISSION_TYPE_CAMERA_PAN_TILT_ZOOM);

fn media_names(bits: u32) -> String {
    let names = [(1, "mic"), (2, "camera"), (4, "desktop-audio"), (8, "screen")];
    let list: Vec<_> = names.iter().filter(|(b, _)| bits & b != 0).map(|(_, n)| *n).collect();
    list.join("+")
}

wrap_jsdialog_handler! {
    struct DockJsdialogHandler {
        shared: SharedRef,
    }

    impl JsdialogHandler {
        // The page waits until the app answers with `WebView::answer_dialog`.
        fn on_jsdialog(
            &self,
            _browser: Option<&mut Browser>,
            origin_url: Option<&CefString>,
            dialog_type: JsdialogType,
            message_text: Option<&CefString>,
            default_prompt_text: Option<&CefString>,
            callback: Option<&mut JsdialogCallback>,
            _suppress_message: Option<&mut ::std::os::raw::c_int>,
        ) -> ::std::os::raw::c_int {
            let Some(callback) = callback else { return 0 };
            let kind = if dialog_type == JsdialogType::ALERT {
                DialogKind::Alert
            } else if dialog_type == JsdialogType::CONFIRM {
                DialogKind::Confirm
            } else {
                DialogKind::Prompt(string(default_prompt_text))
            };
            let dialog = PageDialog { kind, origin: string(origin_url), message: string(message_text) };
            self.shared.borrow_mut().dialog = Some((dialog, callback.clone()));
            1
        }

        fn on_before_unload_dialog(
            &self,
            _browser: Option<&mut Browser>,
            _message_text: Option<&CefString>,
            is_reload: ::std::os::raw::c_int,
            callback: Option<&mut JsdialogCallback>,
        ) -> ::std::os::raw::c_int {
            let Some(callback) = callback else { return 0 };
            // Chromium no longer passes on the page's own message.
            let kind = DialogKind::Leave { reload: is_reload == 1 };
            let dialog = PageDialog { kind, origin: String::new(), message: String::new() };
            self.shared.borrow_mut().dialog = Some((dialog, callback.clone()));
            1
        }

        fn on_reset_dialog_state(&self, _browser: Option<&mut Browser>) {
            let dialog = self.shared.borrow_mut().dialog.take();
            drop(dialog);
        }
    }
}

wrap_find_handler! {
    struct DockFindHandler {
        shared: SharedRef,
    }

    impl FindHandler {
        fn on_find_result(
            &self,
            browser: Option<&mut Browser>,
            _identifier: ::std::os::raw::c_int,
            count: ::std::os::raw::c_int,
            _selection_rect: Option<&Rect>,
            active_match_ordinal: ::std::os::raw::c_int,
            final_update: ::std::os::raw::c_int,
        ) {
            let first = {
                let mut s = self.shared.borrow_mut();
                s.find = Some(FindResult { current: active_match_ordinal.max(0) as u32, total: count.max(0) as u32 });
                // A new search counts the matches but may not select one: step onto it.
                if final_update == 1 { s.find_first.take().filter(|_| count > 0 && active_match_ordinal == 0) } else { None }
            };
            if let (Some((text, forward)), Some(host)) = (first, browser.and_then(|b| b.host())) {
                host.find(Some(&CefString::from(text.as_str())), forward as _, 0, 1);
            }
        }
    }
}

wrap_request_handler! {
    struct DockRequestHandler {
        resource: ResourceRequestHandler,
        shared: SharedRef,
    }

    impl RequestHandler {
        fn on_before_browse(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            user_gesture: ::std::os::raw::c_int,
            is_redirect: ::std::os::raw::c_int,
        ) -> ::std::os::raw::c_int {
            let Some(request) = request else { return 0 };
            let to = CefString::from(&request.url()).to_string();
            // Embedded frames are the page's own business, unless they call another program.
            if to.starts_with("http:") || to.starts_with("https:") {
                let get = CefString::from(&request.method()).to_string() == "GET";
                if is_redirect == 1 || !get || frame.is_none_or(|f| f.is_main() != 1) {
                    return 0;
                }
            }
            let from = browser.and_then(|b| b.main_frame()).map(|f| CefString::from(&f.url()).to_string());
            let navigation = Navigation { from: from.unwrap_or_default(), to, clicked: user_gesture == 1 };
            let claim = self.shared.borrow().claim.clone();
            if !claim(&navigation) {
                return 0;
            }
            push(&self.shared, WebEvent::Claimed(navigation));
            1
        }

        fn resource_request_handler(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _request: Option<&mut Request>,
            _is_navigation: ::std::os::raw::c_int,
            _is_download: ::std::os::raw::c_int,
            _request_initiator: Option<&CefString>,
            _disable_default_handling: Option<&mut ::std::os::raw::c_int>,
        ) -> Option<ResourceRequestHandler> {
            Some(self.resource.clone())
        }
    }
}

// `helper` is set for the clipboard helper, whose requests Dock answers itself.
wrap_resource_request_handler! {
    struct DockResourceRequestHandler {
        helper: Option<MailRef>,
    }

    impl ResourceRequestHandler {
        fn resource_handler(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _request: Option<&mut Request>,
        ) -> Option<ResourceHandler> {
            let mail = self.helper.clone()?;
            Some(HelperResource::new(mail, Default::default()))
        }

        fn on_before_resource_load(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            _callback: Option<&mut Callback>,
        ) -> ReturnValue {
            if let Some(request) = request {
                for name in crate::brand::HEADERS {
                    let name = CefString::from(*name);
                    let value = CefString::from(&request.header_by_name(Some(&name))).to_string();
                    if let Some(value) = crate::brand::with_chrome(&value) {
                        request.set_header_by_name(Some(&name), Some(&CefString::from(value.as_str())), 1);
                        if std::env::var_os("KOSMIC_WORKSPACE_BRAND_DEBUG").is_some() {
                            eprintln!("[brand] {} {name}: {value}", CefString::from(&request.url()));
                        }
                    }
                }
            }
            ReturnValue::CONTINUE
        }
    }
}

/// Status, MIME type, body and how much of it has been read.
type Reply = std::sync::Arc<std::sync::Mutex<(i32, String, Vec<u8>, usize)>>;

// One request from the clipboard helper page. Runs on CEF's IO thread.
wrap_resource_handler! {
    struct HelperResource {
        mail: MailRef,
        reply: Reply,
    }

    impl ResourceHandler {
        fn open(
            &self,
            request: Option<&mut Request>,
            handle_request: Option<&mut ::std::os::raw::c_int>,
            _callback: Option<&mut Callback>,
        ) -> ::std::os::raw::c_int {
            let (Some(request), Some(handle)) = (request, handle_request) else { return 0 };
            let url = CefString::from(&request.url()).to_string();
            let (status, mime, body) = clipboard::respond(&self.mail, &url, body(request));
            if let Ok(mut reply) = self.reply.lock() {
                *reply = (status, mime, body, 0);
            }
            *handle = 1;
            1
        }

        fn response_headers(
            &self,
            response: Option<&mut Response>,
            response_length: Option<&mut i64>,
            _redirect_url: Option<&mut CefString>,
        ) {
            let Ok(reply) = self.reply.lock() else { return };
            if let Some(response) = response {
                response.set_status(reply.0);
                response.set_mime_type(Some(&CefString::from(reply.1.as_str())));
            }
            if let Some(length) = response_length {
                *length = reply.2.len() as i64;
            }
        }

        fn read(
            &self,
            data_out: *mut u8,
            bytes_to_read: ::std::os::raw::c_int,
            bytes_read: Option<&mut ::std::os::raw::c_int>,
            _callback: Option<&mut ResourceReadCallback>,
        ) -> ::std::os::raw::c_int {
            let (Ok(mut reply), Some(bytes_read)) = (self.reply.lock(), bytes_read) else { return 0 };
            let left = &reply.2[reply.3..];
            let n = left.len().min(bytes_to_read.max(0) as usize);
            // SAFETY: CEF gives a buffer of `bytes_to_read` bytes and n is at most that.
            unsafe { std::ptr::copy_nonoverlapping(left.as_ptr(), data_out, n) };
            reply.3 += n;
            *bytes_read = n as _;
            (n > 0) as _
        }
    }
}

fn body(request: &Request) -> Vec<u8> {
    let Some(post) = request.post_data() else { return Vec::new() };
    let mut elements = vec![None; post.element_count()];
    post.elements(Some(&mut elements));
    let mut out = Vec::new();
    for element in elements.into_iter().flatten() {
        let at = out.len();
        out.resize(at + element.bytes_count(), 0);
        let n = element.bytes(out.len() - at, out[at..].as_mut_ptr());
        out.truncate(at + n);
    }
    out
}
