// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜（Weilan / ZG Kernel）第一方代码
//! 手写 C ABI + JNI 薄桥（ADR-0005）。
//!
//! 本模块是 `world-ffi` 唯一允许 `unsafe` 的边界：只做字符串/JSON 参数转发与错误映射，
//! 不做业务裁决；不暴露裸 SQL、句柄、绝对路径或密钥。
#![deny(unsafe_op_in_unsafe_fn)]

use crate::{Engine, FfiError};
use std::collections::BTreeMap;
use std::ffi::{CStr, CString, c_char, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::ptr;
use world_core::Json;
use world_core::json::parse_str;

pub(crate) type JniEnv = *mut *const c_void;
pub(crate) type JString = *mut c_void;

thread_local! {
    static CURRENT_ENV: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(target_os = "android")]
pub(crate) fn current_env() -> Option<JniEnv> {
    CURRENT_ENV.with(|c| {
        let raw = c.get();
        if raw == 0 { None } else { Some(raw as JniEnv) }
    })
}

#[cfg(target_os = "android")]
pub(crate) unsafe fn raw_jni_fn<F: Copy>(env: JniEnv, index: usize) -> F {
    unsafe { jni_fn(env, index) }
}

#[cfg(target_os = "android")]
pub(crate) unsafe fn jstring_from_rust(env: JniEnv, text: &str) -> JString {
    unsafe { string_to_jstring(env, text) }
}

#[cfg(target_os = "android")]
pub(crate) unsafe fn string_from_jstring(env: JniEnv, value: JString) -> Option<String> {
    unsafe { jstring_to_string(env, value) }
}

fn envelope_ok(data: Json) -> Json {
    Json::object(vec![("ok", Json::from(true)), ("data", data)])
}

fn error_json(err: &FfiError) -> Json {
    let mut o = BTreeMap::new();
    o.insert("code".into(), Json::from(err.error_code()));
    o.insert("message".into(), Json::from(err.user_message()));
    match err {
        FfiError::Validation(detail) => {
            o.insert("detail_code".into(), Json::from(detail.code.clone()));
            o.insert("detail_message".into(), Json::from(detail.message.clone()));
        }
        FfiError::EpochMismatch { expected, actual } => {
            o.insert("expected".into(), Json::from(*expected));
            o.insert("actual".into(), Json::from(*actual));
        }
        _ => {}
    }
    Json::Object(o)
}

fn envelope_err(err: &FfiError) -> Json {
    Json::object(vec![("ok", Json::from(false)), ("error", error_json(err))])
}

/// 纯 Rust 调用入口：将请求 JSON 交给引擎并返回稳定 envelope JSON。
pub fn call_json_text(root: &Path, method: &str, request_text: &str) -> String {
    let request = match parse_str(request_text) {
        Ok(v) => v,
        Err(_) => {
            let err = FfiError::Validation(crate::ErrorDetail {
                code: "INVALID_JSON".into(),
                message: "请求不是合法 JSON".into(),
                path: None,
            });
            return envelope_err(&err).to_json_string();
        }
    };
    let mut engine = match Engine::open(root) {
        Ok(engine) => engine,
        Err(err) => return envelope_err(&err).to_json_string(),
    };
    match engine.call(method, &request) {
        Ok(data) => envelope_ok(data).to_json_string(),
        Err(err) => envelope_err(&err).to_json_string(),
    }
}

fn panic_envelope() -> Json {
    let err = FfiError::Io("内核内部错误".into());
    envelope_err(&err)
}

/// C ABI：返回已分配的 UTF-8 envelope JSON；调用方用 `weilan_ffi_string_free` 释放。
///
/// # Safety
/// 三个指针都必须指向以 `\0` 结尾的合法 UTF-8 字符串。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn weilan_ffi_call_json(
    root: *const c_char,
    method: *const c_char,
    request_json: *const c_char,
) -> *mut c_char {
    if root.is_null() || method.is_null() || request_json.is_null() {
        return ptr::null_mut();
    }
    let result = catch_unwind(AssertUnwindSafe(|| {
        let root = unsafe { CStr::from_ptr(root) }.to_string_lossy();
        let method = unsafe { CStr::from_ptr(method) }.to_string_lossy();
        let request = unsafe { CStr::from_ptr(request_json) }.to_string_lossy();
        call_json_text(Path::new(root.as_ref()), method.as_ref(), request.as_ref())
    }))
    .unwrap_or_else(|_| panic_envelope().to_json_string());
    match CString::new(result) {
        Ok(text) => text.into_raw(),
        Err(_) => ptr::null_mut(),
    }
}

/// C ABI：释放 `weilan_ffi_call_json` 返回的字符串。
///
/// # Safety
/// `text` 必须是本模块 `CString::into_raw` 返回且尚未释放的指针。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn weilan_ffi_string_free(text: *mut c_char) {
    if !text.is_null() {
        unsafe {
            drop(CString::from_raw(text));
        }
    }
}

/// C ABI：契约版本（静态字符串，无需释放）。
#[unsafe(no_mangle)]
pub extern "C" fn weilan_ffi_version() -> *const c_char {
    static VERSION: &str = "m0-v1\0";
    VERSION.as_ptr() as *const c_char
}

unsafe fn jni_fn<F: Copy>(env: JniEnv, index: usize) -> F {
    unsafe {
        let table = *env as *const *const c_void;
        let slot = *table.add(index);
        std::mem::transmute_copy::<*const c_void, F>(&slot)
    }
}

const JNI_NEW_STRING_UTF: usize = 167;
const JNI_GET_STRING_UTF_CHARS: usize = 169;
const JNI_RELEASE_STRING_UTF_CHARS: usize = 170;

unsafe fn jstring_to_string(env: JniEnv, value: JString) -> Option<String> {
    if value.is_null() {
        return None;
    }
    unsafe {
        let get: unsafe extern "system" fn(JniEnv, JString, *mut u8) -> *const c_char =
            jni_fn(env, JNI_GET_STRING_UTF_CHARS);
        let release: unsafe extern "system" fn(JniEnv, JString, *const c_char) =
            jni_fn(env, JNI_RELEASE_STRING_UTF_CHARS);
        let chars = get(env, value, ptr::null_mut());
        if chars.is_null() {
            return None;
        }
        let text = CStr::from_ptr(chars).to_string_lossy().into_owned();
        release(env, value, chars);
        Some(text)
    }
}

unsafe fn string_to_jstring(env: JniEnv, text: &str) -> JString {
    let Ok(c_text) = CString::new(text) else {
        return ptr::null_mut();
    };
    unsafe {
        let new_string: unsafe extern "system" fn(JniEnv, *const c_char) -> JString =
            jni_fn(env, JNI_NEW_STRING_UTF);
        new_string(env, c_text.as_ptr())
    }
}

/// JNI 入口：`com.weilan.kernel.NativeBridge.nativeCall(rootDir, method, requestJson): String`
///
/// # Safety
/// 由 JVM 按 JNI 约定传入合法 `JNIEnv*`、`jobject` 与可空 `jstring`。
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_weilan_kernel_NativeBridge_nativeCall(
    env: JniEnv,
    _this: *mut c_void,
    root_dir: JString,
    method: JString,
    request_json: JString,
) -> JString {
    CURRENT_ENV.with(|c| c.set(env as usize));
    let result = catch_unwind(AssertUnwindSafe(|| unsafe {
        let root = match jstring_to_string(env, root_dir) {
            Some(s) => s,
            None => return "{\"ok\":false,\"error\":{\"code\":\"VALIDATION\",\"message\":\"输入校验失败，请检查后重试\"}}".to_string(),
        };
        let method = match jstring_to_string(env, method) {
            Some(s) => s,
            None => return "{\"ok\":false,\"error\":{\"code\":\"VALIDATION\",\"message\":\"输入校验失败，请检查后重试\"}}".to_string(),
        };
        let request = match jstring_to_string(env, request_json) {
            Some(s) => s,
            None => return "{\"ok\":false,\"error\":{\"code\":\"VALIDATION\",\"message\":\"输入校验失败，请检查后重试\"}}".to_string(),
        };
        call_json_text(Path::new(&root), &method, &request)
    }))
    .unwrap_or_else(|_| panic_envelope().to_json_string());
    CURRENT_ENV.with(|c| c.set(0));
    unsafe { string_to_jstring(env, &result) }
}

/// JNI 入口：契约版本。
///
/// # Safety
/// 由 JVM 按 JNI 约定传入合法 `JNIEnv*`。
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_weilan_kernel_NativeBridge_nativeVersion(
    env: JniEnv,
    _this: *mut c_void,
) -> JString {
    unsafe { string_to_jstring(env, crate::FFI_CONTRACT_VERSION) }
}
