use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_void};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use tokio::sync::broadcast;

pub const STT_EVENT_NAME: &str = "stt-event";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SttAvailability {
    pub supported: bool,
    pub on_device_available: bool,
    pub locale: String,
    pub mic_permission: String,
    pub speech_permission: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SttEvent {
    Listening { session_id: u64, locale: String },
    Partial { session_id: u64, text: String },
    Final { session_id: u64, text: String },
    Stopped { session_id: u64 },
    Error { session_id: u64, code: String, message: String },
}

impl SttEvent {
    pub fn session_id(&self) -> u64 {
        match self {
            Self::Listening { session_id, .. }
            | Self::Partial { session_id, .. }
            | Self::Final { session_id, .. }
            | Self::Stopped { session_id }
            | Self::Error { session_id, .. } => *session_id,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SttStartResult {
    pub session_id: u64,
}

pub fn sanitize_locale(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() || trimmed.len() > 32 || trimmed.contains('\0') {
        return None;
    }
    let cleaned: String = trimmed
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .map(|c| if c == '_' { '-' } else { c })
        .collect();
    (!cleaned.is_empty()).then_some(cleaned)
}

pub fn decode_native_event(
    session_id: u64,
    kind: i32,
    text: Option<String>,
    code: Option<String>,
    message: Option<String>,
) -> Option<SttEvent> {
    match kind {
        0 => Some(SttEvent::Listening { session_id, locale: text.unwrap_or_else(|| "en-US".into()) }),
        1 => text.filter(|t| !t.is_empty()).map(|text| SttEvent::Partial { session_id, text }),
        2 => text.filter(|t| !t.is_empty()).map(|text| SttEvent::Final { session_id, text }),
        3 => Some(SttEvent::Stopped { session_id }),
        4 => Some(SttEvent::Error {
            session_id,
            code: code.unwrap_or_else(|| "recognition_error".into()),
            message: message.unwrap_or_else(|| "Speech recognition failed.".into()),
        }),
        _ => None,
    }
}

struct SttDispatcher {
    active_session_id: AtomicU64,
    tx: broadcast::Sender<SttEvent>,
    app_handle: Mutex<Option<AppHandle>>,
}

impl SttDispatcher {
    fn new() -> Self {
        let (tx, _) = broadcast::channel(128);
        Self { active_session_id: AtomicU64::new(0), tx, app_handle: Mutex::new(None) }
    }

    fn emit_raw(&self, event: &SttEvent) {
        let _ = self.tx.send(event.clone());
        if let Ok(guard) = self.app_handle.lock() {
            if let Some(handle) = guard.as_ref() {
                let _ = handle.emit(STT_EVENT_NAME, event);
            }
        }
    }

    fn emit(&self, event: SttEvent) -> bool {
        let sid = event.session_id();
        if sid != self.active_session_id.load(Ordering::SeqCst) {
            return false;
        }
        if matches!(event, SttEvent::Stopped { .. } | SttEvent::Error { .. }) {
            let _ = self.active_session_id.compare_exchange(sid, 0, Ordering::SeqCst, Ordering::SeqCst);
        }
        self.emit_raw(&event);
        true
    }
}

static ACTIVE_DISPATCHER: RwLock<Option<Arc<SttDispatcher>>> = RwLock::new(None);

#[cfg(target_os = "macos")]
mod native {
    use super::*;
    type NativeCb = extern "C" fn(u64, i32, *const c_char, *const c_char, *const c_char, *mut c_void);

    extern "C" {
        fn subcore_stt_probe(locale_utf8: *const c_char, out_json: *mut c_char, out_cap: usize) -> i32;
        fn subcore_stt_start(session_id: u64, locale_utf8: *const c_char, cb: NativeCb, user_data: *mut c_void);
        fn subcore_stt_stop(session_id: u64, immediate: bool);
    }

    unsafe fn cstr_opt(ptr: *const c_char) -> Option<String> {
        (!ptr.is_null()).then(|| CStr::from_ptr(ptr).to_string_lossy().into_owned())
    }

    extern "C" fn on_native_event(
        session_id: u64, kind: i32, text: *const c_char, code: *const c_char, message: *const c_char, _: *mut c_void,
    ) {
        let (t, c, m) = unsafe { (cstr_opt(text), cstr_opt(code), cstr_opt(message)) };
        let Some(ev) = decode_native_event(session_id, kind, t, c, m) else { return };
        if let Ok(guard) = ACTIVE_DISPATCHER.read() {
            if let Some(d) = guard.as_ref() { d.emit(ev); }
        }
    }

    pub fn probe(locale: Option<&str>) -> SttAvailability {
        let c_loc = sanitize_locale(locale).and_then(|s| CString::new(s).ok());
        let ptr = c_loc.as_ref().map_or(std::ptr::null(), |c| c.as_ptr());
        let mut buf = vec![0u8; 2048];
        let n = unsafe { subcore_stt_probe(ptr, buf.as_mut_ptr() as *mut c_char, buf.len()) };
        if n > 0 {
            if let Ok(parsed) = serde_json::from_slice::<SttAvailability>(&buf[..(n as usize)]) {
                return parsed;
            }
        }
        SttAvailability {
            supported: true, on_device_available: false,
            locale: locale.unwrap_or("en-US").into(),
            mic_permission: "unknown".into(), speech_permission: "unknown".into(),
            reason: Some("Could not query macOS speech recognizer.".into()),
        }
    }

    pub fn start(session_id: u64, locale: Option<&str>) {
        let c_loc = sanitize_locale(locale).and_then(|s| CString::new(s).ok());
        let ptr = c_loc.as_ref().map_or(std::ptr::null(), |c| c.as_ptr());
        unsafe { subcore_stt_start(session_id, ptr, on_native_event, std::ptr::null_mut()); }
    }

    pub fn stop(session_id: u64, immediate: bool) {
        unsafe { subcore_stt_stop(session_id, immediate); }
    }
}

#[cfg(not(target_os = "macos"))]
mod native {
    use super::*;
    pub fn probe(locale: Option<&str>) -> SttAvailability {
        SttAvailability {
            supported: false, on_device_available: false,
            locale: sanitize_locale(locale).unwrap_or_else(|| "en-US".into()),
            mic_permission: "unsupported".into(), speech_permission: "unsupported".into(),
            reason: Some("On-device SFSpeechRecognizer is only available on macOS.".into()),
        }
    }
    pub fn start(_: u64, _: Option<&str>) {}
    pub fn stop(_: u64, _: bool) {}
}

pub struct SttController {
    next_session_id: AtomicU64,
    dispatcher: Arc<SttDispatcher>,
}

impl Default for SttController {
    fn default() -> Self { Self::new() }
}

impl SttController {
    pub fn new() -> Self {
        Self { next_session_id: AtomicU64::new(1), dispatcher: Arc::new(SttDispatcher::new()) }
    }

    pub fn attach_app_handle(&self, handle: AppHandle) {
        if let Ok(mut guard) = self.dispatcher.app_handle.lock() { *guard = Some(handle); }
    }

    pub fn availability(&self, locale: Option<&str>) -> SttAvailability { native::probe(locale) }
    pub fn subscribe(&self) -> broadcast::Receiver<SttEvent> { self.dispatcher.tx.subscribe() }
    pub fn active_session_id(&self) -> Option<u64> {
        let id = self.dispatcher.active_session_id.load(Ordering::SeqCst);
        (id != 0).then_some(id)
    }

    pub fn start(&self, locale: Option<&str>) -> Result<SttStartResult, String> {
        if !cfg!(target_os = "macos") {
            return Err("On-device SFSpeechRecognizer is only available on macOS.".into());
        }
        let session_id = self.next_session_id.fetch_add(1, Ordering::SeqCst);
        let prev = self.dispatcher.active_session_id.swap(session_id, Ordering::SeqCst);
        if prev != 0 {
            self.dispatcher.emit_raw(&SttEvent::Stopped { session_id: prev });
        }
        if let Ok(mut slot) = ACTIVE_DISPATCHER.write() { *slot = Some(Arc::clone(&self.dispatcher)); }
        native::start(session_id, locale);
        Ok(SttStartResult { session_id })
    }

    pub fn stop(&self, session_id: Option<u64>, immediate: bool) {
        let active = self.dispatcher.active_session_id.load(Ordering::SeqCst);
        if active == 0 || session_id.is_some_and(|req| req != 0 && req != active) { return; }
        if immediate { self.dispatcher.emit(SttEvent::Stopped { session_id: active }); }
        native::stop(active, immediate);
    }

    pub fn shutdown(&self) { self.stop(None, true); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_locale_identifiers_safely() {
        assert_eq!(sanitize_locale(None), None);
        assert_eq!(sanitize_locale(Some("  ")), None);
        assert_eq!(sanitize_locale(Some("en_US")), Some("en-US".into()));
        assert_eq!(sanitize_locale(Some(" fr-FR ")), Some("fr-FR".into()));
        assert_eq!(sanitize_locale(Some("en-US\0evil")), None);
    }

    #[test]
    fn decodes_and_serializes_stt_events_cleanly() {
        let partial = decode_native_event(7, 1, Some("hello world".into()), None, None).unwrap();
        let json = serde_json::to_value(&partial).unwrap();
        assert_eq!((json["type"].as_str(), json["session_id"].as_u64(), json["text"].as_str()), (Some("partial"), Some(7), Some("hello world")));
        assert_eq!(decode_native_event(7, 1, Some("".into()), None, None), None);
        assert_eq!(decode_native_event(7, 2, None, None, None), None);
        let err = decode_native_event(7, 4, None, Some("on_device_unavailable".into()), Some("Model missing".into())).unwrap();
        assert_eq!(err, SttEvent::Error { session_id: 7, code: "on_device_unavailable".into(), message: "Model missing".into() });
    }

    #[test]
    fn dispatcher_drops_stale_sessions_and_clears_on_terminal_event() {
        let d = SttDispatcher::new();
        let mut rx = d.tx.subscribe();
        d.active_session_id.store(42, Ordering::SeqCst);
        assert!(!d.emit(SttEvent::Partial { session_id: 41, text: "stale".into() }));
        assert!(rx.try_recv().is_err());
        assert!(d.emit(SttEvent::Partial { session_id: 42, text: "live".into() }));
        assert_eq!(rx.try_recv().unwrap(), SttEvent::Partial { session_id: 42, text: "live".into() });
        assert!(d.emit(SttEvent::Stopped { session_id: 42 }));
        assert_eq!(d.active_session_id.load(Ordering::SeqCst), 0);
        assert!(!d.emit(SttEvent::Partial { session_id: 42, text: "after stop".into() }));
    }

    #[test]
    fn availability_probe_and_idle_stop_are_safe() {
        let ctrl = SttController::new();
        let avail = ctrl.availability(Some("en-US"));
        assert!(!avail.locale.is_empty() && !avail.mic_permission.is_empty() && !avail.speech_permission.is_empty());
        if cfg!(target_os = "macos") {
            assert!(avail.supported);
            assert_ne!(avail.mic_permission, "unknown", "native probe JSON must deserialize cleanly");
            assert_ne!(avail.speech_permission, "unknown", "native probe JSON must deserialize cleanly");
            assert_ne!(
                avail.reason.as_deref(),
                Some("Could not query macOS speech recognizer."),
                "native probe must not fall back to generic error"
            );
        }
        assert_eq!(ctrl.active_session_id(), None);
        ctrl.stop(None, true);
    }
}
