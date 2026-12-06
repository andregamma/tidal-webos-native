//! The TV's persistent store: DB8, the webOS database behind `luna://com.palm.db`.
//!
//! A packaged app on a TV has no durable directory of its own. The app directory is replaced when the
//! app is installed over itself (and comes back unwritable on webOS 3), `/tmp` is a tmpfs, and
//! `$HOME` does not survive a reboot — which is why the session and the settings were lost on every
//! launch, whichever path the file was pointed at. DB8 is what webOS gives an app for exactly this:
//! it survives a relaunch, a reboot and an update, and a kind created with `private: true` is
//! deleted together with the app.
//!
//! Both payloads are the same JSON the desktop writes to its files (`Saved`, `Settings`), kept as one
//! string property per object: two objects, `session` and `settings`, in one kind.
//!
//! The bus is used through the platform's own libraries, opened with `dlopen` at run time, so the
//! binary keeps no `DT_NEEDED` on a firmware library: if a firmware moves or drops them the app still
//! starts and simply finds no store. Only the `webos` feature builds this (see
//! `ci/webos-build.sh`); on the desktop the stubs below report "nothing stored" and the files remain
//! the store.
//!
//! Status: **not verified on a TV.** It follows LG's DB8 guide (`putKind` with `private: true`,
//! objects addressed by `_id`, `put`/`get`/`del` over the Luna bus) and the permissions declared in
//! `packaging/appinfo.json`. DB8 is not a secret store: anything that can read the app's kind can
//! read the refresh token, which is the same exposure as the session file with mode 0600.

/// The app id in `packaging/appinfo.json`: DB8 lets this app — and nobody else — own the kind.
pub const APP_ID: &str = "dev.tidalwebos.app";
/// One kind for everything the app keeps; `session` and `settings` are objects in it.
pub const KIND: &str = "dev.tidalwebos.app:1";
/// The saved sign-in (refresh token + flow), the same JSON as `tidlers-session.json`.
pub const SESSION_KEY: &str = "session";
/// The app settings, the same JSON as `tide-settings.json`.
pub const SETTINGS_KEY: &str = "settings";

/// Whether this build has a DB8 store at all: false in the simulator, where the files are the store.
pub const AVAILABLE: bool = cfg!(feature = "webos");

#[cfg(feature = "webos")]
mod tv {
    use super::{APP_ID, KIND};
    use crate::diag;
    use serde_json::{json, Value};
    use std::{
        ffi::{c_char, c_int, c_ulong, c_void, CStr, CString},
        ptr,
        sync::{Mutex, OnceLock},
        thread,
        time::Duration,
    };

    /// Deadline for one round trip. A Luna call is local IPC; anything near this means the bus or the
    /// database is wedged, and callers (boot, sign-in, a settings change) must not wait forever.
    const TIMEOUT_MS: c_int = 4000;

    // Opaque handles of luna-service2 (`LSHandle`, `LSMessage`) and glib (`GMainLoop`, `GMainContext`).
    type Handle = c_void;
    type Message = c_void;
    type MainLoop = c_void;
    type MainContext = c_void;

    /// `LSFilterFunc`: called with each reply.
    type ReplyFn = unsafe extern "C" fn(*mut Handle, *mut Message, *mut c_void) -> bool;
    /// `GSourceFunc`: called by the glib timeout.
    type TimeoutFn = unsafe extern "C" fn(*mut c_void) -> c_int;

    /// `LSError`, with the layout of `luna-service2/lunaservice.h` (only `error_code` and `message`
    /// are read; the other fields have to be there for its size).
    #[repr(C)]
    struct LsError {
        error_code: c_int,
        message: *mut c_char,
        file: *const c_char,
        line: c_int,
        func: *const c_char,
        padding: *mut c_void,
        magic: c_ulong,
    }

    /// The functions this needs, resolved from the firmware's libraries.
    struct Api {
        ls_register: unsafe extern "C" fn(*const c_char, *mut *mut Handle, *mut LsError) -> bool,
        ls_register_app: unsafe extern "C" fn(*const c_char, *const c_char, *mut *mut Handle, *mut LsError) -> bool,
        ls_unregister: unsafe extern "C" fn(*mut Handle, *mut LsError) -> bool,
        ls_error_init: unsafe extern "C" fn(*mut LsError) -> bool,
        ls_error_free: unsafe extern "C" fn(*mut LsError),
        ls_gmain_attach: unsafe extern "C" fn(*mut Handle, *mut MainLoop, *mut LsError) -> bool,
        ls_call_one_reply: unsafe extern "C" fn(
            *mut Handle,
            *const c_char,
            *const c_char,
            ReplyFn,
            *mut c_void,
            *mut c_ulong,
            *mut LsError,
        ) -> bool,
        ls_call_set_timeout: unsafe extern "C" fn(*mut Handle, c_ulong, c_int, *mut LsError) -> bool,
        ls_payload: unsafe extern "C" fn(*mut Message) -> *const c_char,
        loop_new: unsafe extern "C" fn(*mut MainContext, c_int) -> *mut MainLoop,
        loop_run: unsafe extern "C" fn(*mut MainLoop),
        loop_quit: unsafe extern "C" fn(*mut MainLoop),
        loop_unref: unsafe extern "C" fn(*mut MainLoop),
        timeout_add: unsafe extern "C" fn(u32, TimeoutFn, *mut c_void) -> u32,
        source_remove: unsafe extern "C" fn(u32) -> c_int,
    }

    /// What the reply callback leaves behind for [`round_trip`].
    struct Reply {
        api: &'static Api,
        event_loop: *mut MainLoop,
        payload: Option<String>,
    }

    /// Why the store is not usable, for the log (see [`status`]).
    static REASON: OnceLock<String> = OnceLock::new();

    /// One line for `tide.log`: whether DB8 can be reached at all, and why not.
    pub fn status() -> String {
        if api().is_some() {
            return "available (luna://com.palm.db)".to_string();
        }
        format!("unavailable: {}", REASON.get().map(String::as_str).unwrap_or("not resolved"))
    }

    /// The libraries, opened once.
    fn api() -> Option<&'static Api> {
        static API: OnceLock<Option<Api>> = OnceLock::new();
        API.get_or_init(|| match resolve() {
            Ok(api) => Some(api),
            Err(why) => {
                diag::log(&format!("db8: {why}"));
                let _ = REASON.set(why);
                None
            }
        })
        .as_ref()
    }

    fn resolve() -> Result<Api, String> {
        // By name, with fallbacks: the soname is a firmware detail, and a build that cannot find them
        // has no store instead of no app.
        let ls = ["libluna-service2.so.2", "libluna-service2.so.0", "libluna-service2.so"]
            .iter()
            .find_map(|name| open(name))
            .ok_or("libluna-service2 is not on this firmware")?;
        let glib = ["libglib-2.0.so.0", "libglib-2.0.so"]
            .iter()
            .find_map(|name| open(name))
            .ok_or("libglib-2.0 is not on this firmware")?;
        // SAFETY: every name is a function of the library it is looked up in, with the signature the
        // field declares.
        unsafe {
            Ok(Api {
                ls_register: need(ls, "LSRegister")?,
                ls_register_app: need(ls, "LSRegisterApplicationService")?,
                ls_unregister: need(ls, "LSUnregister")?,
                ls_error_init: need(ls, "LSErrorInit")?,
                ls_error_free: need(ls, "LSErrorFree")?,
                ls_gmain_attach: need(ls, "LSGmainAttach")?,
                ls_call_one_reply: need(ls, "LSCallOneReply")?,
                ls_call_set_timeout: need(ls, "LSCallSetTimeout")?,
                ls_payload: need(ls, "LSMessageGetPayload")?,
                loop_new: need(glib, "g_main_loop_new")?,
                loop_run: need(glib, "g_main_loop_run")?,
                loop_quit: need(glib, "g_main_loop_quit")?,
                loop_unref: need(glib, "g_main_loop_unref")?,
                timeout_add: need(glib, "g_timeout_add_seconds")?,
                source_remove: need(glib, "g_source_remove")?,
            })
        }
    }

    #[link(name = "dl")]
    extern "C" {
        fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }

    /// `RTLD_LAZY`, the value glibc's `<dlfcn.h>` gives it.
    const RTLD_LAZY: c_int = 1;

    fn open(name: &str) -> Option<*mut c_void> {
        let name = CString::new(name).ok()?;
        let library = unsafe { dlopen(name.as_ptr(), RTLD_LAZY) };
        (!library.is_null()).then_some(library)
    }

    unsafe fn sym<F: Copy>(library: *mut c_void, name: &str) -> Option<F> {
        let name = CString::new(name).ok()?;
        let symbol = unsafe { dlsym(library, name.as_ptr()) };
        if symbol.is_null() {
            return None;
        }
        // SAFETY: `F` is the C signature the caller declared for this symbol, and a data pointer and
        // a function pointer are the same size on every target this builds for.
        Some(unsafe { std::mem::transmute_copy::<*mut c_void, F>(&symbol) })
    }

    unsafe fn need<F: Copy>(library: *mut c_void, name: &str) -> Result<F, String> {
        // SAFETY: the caller names a symbol whose C signature is `F`.
        unsafe { sym(library, name) }
            .ok_or_else(|| format!("{name} is not exported by the bus library"))
    }

    /// One Luna round trip, retried once: the bus can still be coming up when the app saves right
    /// after signing in, and a save that fails is a sign-in that does not survive the night.
    fn call(uri: &str, payload: &str) -> Result<String, String> {
        // Resolved outside the retry: a bus that is not there at all will not appear 700 ms later.
        let api = api().ok_or("no luna bus on this device")?;
        match try_call(api, uri, payload) {
            Ok(reply) => Ok(reply),
            Err(first) => {
                thread::sleep(Duration::from_millis(700));
                try_call(api, uri, payload).map_err(|second| format!("{first}; retry: {second}"))
            }
        }
    }

    /// One synchronous Luna round trip: the reply, or why there is none.
    fn try_call(api: &'static Api, uri: &str, payload: &str) -> Result<String, String> {
        static BUS: Mutex<()> = Mutex::new(());
        // One handle at a time: they all register the same app id, and DB8 checks the caller against
        // the kind's owner.
        let _busy = BUS.lock().unwrap_or_else(|e| e.into_inner());
        let name = CString::new(APP_ID).map_err(|e| e.to_string())?;
        let uri = CString::new(uri).map_err(|e| e.to_string())?;
        let payload = CString::new(payload).map_err(|e| e.to_string())?;
        // SAFETY: every pointer passed out lives until the call returns; `handle` is unregistered
        // before this block ends.
        unsafe {
            let mut err: LsError = std::mem::zeroed();
            (api.ls_error_init)(&mut err);
            let mut handle: *mut Handle = ptr::null_mut();
            // The current call first, the old one as a firmware fallback. The failed attempt leaves
            // its own error behind, so the fallback must start from a clean one.
            let mut registered =
                (api.ls_register_app)(name.as_ptr(), name.as_ptr(), &mut handle, &mut err);
            if !registered {
                (api.ls_error_init)(&mut err);
                registered = (api.ls_register)(name.as_ptr(), &mut handle, &mut err);
            }
            let out = if registered {
                let out = round_trip(api, handle, &uri, &payload, &mut err);
                (api.ls_unregister)(handle, &mut err);
                out
            } else {
                Err(error_text(&err, "registering with the bus"))
            };
            (api.ls_error_free)(&mut err);
            out
        }
    }

    unsafe fn round_trip(
        api: &'static Api,
        handle: *mut Handle,
        uri: &CString,
        payload: &CString,
        err: &mut LsError,
    ) -> Result<String, String> {
        let event_loop = (api.loop_new)(ptr::null_mut(), 0);
        if event_loop.is_null() {
            return Err("could not create a glib main loop".into());
        }
        let mut reply = Reply { api, event_loop, payload: None };
        let slot = &mut reply as *mut Reply as *mut c_void;
        let out = if !(api.ls_gmain_attach)(handle, event_loop, err) {
            Err(error_text(err, "LSGmainAttach"))
        } else {
            let mut token: c_ulong = 0;
            if !(api.ls_call_one_reply)(
                handle,
                uri.as_ptr(),
                payload.as_ptr(),
                on_reply,
                slot,
                &mut token,
                err,
            ) {
                Err(error_text(err, "LSCallOneReply"))
            } else {
                let _ = (api.ls_call_set_timeout)(handle, token, TIMEOUT_MS, err);
                // The hub answers a call that timed out, but a hub that is gone never will: this ends
                // the loop anyway, a little after the call's own deadline.
                let guard = (api.timeout_add)(TIMEOUT_MS as u32 / 1000 + 2, on_timeout, slot);
                (api.loop_run)(event_loop);
                (api.source_remove)(guard);
                reply
                    .payload
                    .ok_or_else(|| format!("no reply to {}", uri.to_string_lossy()))
            }
        };
        (api.loop_unref)(event_loop);
        out
    }

    unsafe extern "C" fn on_reply(_handle: *mut Handle, message: *mut Message, data: *mut c_void) -> bool {
        let reply = &mut *(data as *mut Reply);
        // The payload belongs to the message and is only valid inside this callback.
        let payload = (reply.api.ls_payload)(message);
        if !payload.is_null() {
            reply.payload = Some(CStr::from_ptr(payload).to_string_lossy().into_owned());
        }
        (reply.api.loop_quit)(reply.event_loop);
        true
    }

    unsafe extern "C" fn on_timeout(data: *mut c_void) -> c_int {
        let reply = &mut *(data as *mut Reply);
        (reply.api.loop_quit)(reply.event_loop);
        0 // G_SOURCE_REMOVE
    }

    fn error_text(err: &LsError, what: &str) -> String {
        let message = if err.message.is_null() {
            String::new()
        } else {
            unsafe { CStr::from_ptr(err.message).to_string_lossy().into_owned() }
        };
        if message.is_empty() {
            format!("{what} failed ({})", err.error_code)
        } else {
            format!("{what}: {message} ({})", err.error_code)
        }
    }

    /// One DB8 method, decoded. `None` means the call failed or the service said no (both logged).
    fn db8(method: &str, params: Value) -> Option<Value> {
        let reply = match call(&format!("luna://com.palm.db/{method}"), &params.to_string()) {
            Ok(text) => text,
            Err(e) => {
                diag::log(&format!("db8 {method}: {e}"));
                return None;
            }
        };
        let Ok(reply) = serde_json::from_str::<Value>(&reply) else {
            diag::log(&format!("db8 {method}: unreadable reply"));
            return None;
        };
        if reply.get("returnValue").and_then(Value::as_bool).unwrap_or(false) {
            return Some(reply);
        }
        diag::log(&format!(
            "db8 {method}: {} ({})",
            reply.get("errorText").and_then(Value::as_str).unwrap_or("no reason given"),
            reply.get("errorCode").and_then(Value::as_i64).unwrap_or(0),
        ));
        None
    }

    /// Store `bytes` under `key`. True only when the database confirmed the write.
    pub fn save(key: &str, bytes: &[u8]) -> bool {
        // Both callers hand over JSON. It is kept as one string property, so a payload that somehow
        // is not UTF-8 is stored lossily instead of breaking the object.
        let value = String::from_utf8_lossy(bytes);
        let objects = json!({ "objects": [{ "_kind": KIND, "_id": key, "value": value }] });
        if db8("put", objects.clone()).is_some() {
            return true;
        }
        // -3970 "kind not registered": the first write of a fresh install. Register the kind and retry
        // once; after that it stays until the app is uninstalled (the kind is `private`).
        if db8("putKind", json!({ "id": KIND, "owner": APP_ID, "private": true })).is_none() {
            return false;
        }
        db8("put", objects).is_some()
    }

    /// Whatever was stored under `key`, if anything.
    pub fn load(key: &str) -> Option<Vec<u8>> {
        let reply = db8("get", json!({ "ids": [key] }))?;
        let value = reply.get("results")?.as_array()?.first()?.get("value")?.as_str()?;
        Some(value.as_bytes().to_vec())
    }

    /// Delete `key`. Not an error when there is nothing there (a fresh install has no object).
    pub fn forget(key: &str) -> bool {
        // `purge`: the point of signing out is that the token is gone, not tombstoned.
        db8("del", json!({ "ids": [key], "purge": true })).is_some()
    }
}

#[cfg(not(feature = "webos"))]
mod desktop {
    //! Off the TV there is no Luna bus: the files are the store, so this never holds anything.

    pub fn save(_key: &str, _bytes: &[u8]) -> bool {
        false
    }

    pub fn load(_key: &str) -> Option<Vec<u8>> {
        None
    }

    pub fn forget(_key: &str) -> bool {
        false
    }

    pub fn status() -> String {
        "off (this build has no TV store)".to_string()
    }
}

#[cfg(feature = "webos")]
pub use tv::{forget, load, save, status};
#[cfg(not(feature = "webos"))]
pub use desktop::{forget, load, save, status};
