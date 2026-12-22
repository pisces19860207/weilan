// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 动态加载系统 SQLite 库（ADR-0003 B 路线：不引任何第三方 crate）。
//!
//! - Windows：`LoadLibraryW("winsqlite3.dll")` + `GetProcAddress`；
//! - Linux/CI：`dlopen("libsqlite3.so.0")` → `"libsqlite3.so"` + `dlsym`；
//! - Android：预留 `dlopen("libsqlite.so")` 分支（M1 未在真机验证，待验证）；
//! - 环境变量 `WEILAN_SQLITE_LIB` 可覆盖库路径（覆盖时只尝试该路径）；
//! - 找不到库/符号 → `StoreError::Io`，不 panic、不崩溃。
//!
//! 本文件是 `world-store` 中仅有的两个允许 `unsafe` 的模块之一（另一个是 `sqlite_ffi.rs`）。
#![deny(unsafe_op_in_unsafe_fn)]

use crate::error::StoreError;
use crate::sqlite_ffi::SqliteFns;
use std::ffi::{CStr, c_void};
use std::sync::Arc;

/// 环境变量：覆盖系统 SQLite 动态库路径。
pub const SQLITE_LIB_ENV: &str = "WEILAN_SQLITE_LIB";

pub(crate) type LibHandle = *mut c_void;

#[cfg(windows)]
mod platform {
    use super::LibHandle;
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryW(lp_lib_file_name: *const u16) -> *mut c_void;
        fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const u8) -> *mut c_void;
        fn FreeLibrary(h_lib_module: *mut c_void) -> i32;
    }

    pub(crate) fn candidate_names() -> Vec<String> {
        vec!["winsqlite3.dll".to_string(), "sqlite3.dll".to_string()]
    }

    pub(crate) unsafe fn open(name: &str) -> Option<LibHandle> {
        let wide: Vec<u16> = std::ffi::OsStr::new(name)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let handle = unsafe { LoadLibraryW(wide.as_ptr()) };
        // Android "@self" 哨兵：空句柄表示 dlsym(RTLD_DEFAULT) 查本进程已导出符号。
        if name == "@self" {
            return Some(std::ptr::null_mut());
        }
        if handle.is_null() { None } else { Some(handle) }
    }

    pub(crate) unsafe fn symbol(handle: LibHandle, name: &str) -> Option<*mut c_void> {
        let cname = std::ffi::CString::new(name).ok()?;
        let ptr = unsafe { GetProcAddress(handle, cname.as_ptr().cast::<u8>()) };
        if ptr.is_null() { None } else { Some(ptr) }
    }

    pub(crate) unsafe fn close(handle: LibHandle) {
        unsafe {
            FreeLibrary(handle);
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "android", target_os = "macos"))]
mod platform {
    use super::LibHandle;
    use std::ffi::{CString, c_char, c_int, c_void};

    #[cfg_attr(any(target_os = "linux", target_os = "android"), link(name = "dl"))]
    unsafe extern "C" {
        fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        fn dlclose(handle: *mut c_void) -> c_int;
    }

    const RTLD_NOW: c_int = 2;

    pub(crate) fn candidate_names() -> Vec<String> {
        #[cfg(target_os = "android")]
        {
            // Android 10+ 不允许 App dlopen 平台私有 libsqlite.so；
            // 由 world-ffi 的 Android 垫片导出同名 C ABI（ADR-0006），从本进程符号表解析。
            vec!["@self".to_string()]
        }
        #[cfg(target_os = "linux")]
        {
            vec!["libsqlite3.so.0".to_string(), "libsqlite3.so".to_string()]
        }
        #[cfg(target_os = "macos")]
        {
            vec![
                "libsqlite3.dylib".to_string(),
                "/usr/lib/libsqlite3.dylib".to_string(),
            ]
        }
    }

    pub(crate) unsafe fn open(name: &str) -> Option<LibHandle> {
        // Android "@self" 哨兵：空句柄表示 dlsym(RTLD_DEFAULT) 查本进程已导出符号。
        if name == "@self" {
            return Some(std::ptr::null_mut());
        }
        let cname = CString::new(name).ok()?;
        let handle = unsafe { dlopen(cname.as_ptr(), RTLD_NOW) };
        if handle.is_null() { None } else { Some(handle) }
    }

    pub(crate) unsafe fn symbol(handle: LibHandle, name: &str) -> Option<*mut c_void> {
        let cname = CString::new(name).ok()?;
        let ptr = unsafe {
            if handle.is_null() {
                dlsym(std::ptr::null_mut(), cname.as_ptr())
            } else {
                dlsym(handle, cname.as_ptr())
            }
        };
        if ptr.is_null() { None } else { Some(ptr) }
    }

    pub(crate) unsafe fn close(handle: LibHandle) {
        if handle.is_null() {
            return;
        }
        unsafe {
            dlclose(handle);
        }
    }
}

#[cfg(not(any(
    windows,
    target_os = "linux",
    target_os = "android",
    target_os = "macos"
)))]
mod platform {
    use super::LibHandle;

    pub(crate) fn candidate_names() -> Vec<String> {
        Vec::new()
    }

    pub(crate) unsafe fn open(_name: &str) -> Option<LibHandle> {
        None
    }

    pub(crate) unsafe fn symbol(_handle: LibHandle, _name: &str) -> Option<*mut std::ffi::c_void> {
        None
    }

    pub(crate) unsafe fn close(_handle: LibHandle) {}
}

/// 已加载的系统 SQLite 动态库（Drop 时释放句柄）。
pub(crate) struct LoadedLibrary {
    pub(crate) handle: LibHandle,
    pub(crate) loaded_from: String,
    pub(crate) version: String,
    pub(crate) fns: SqliteFns,
}

// FFI 函数指针表与动态库句柄可跨线程共享（SQLite 本身线程安全模式由连接标志决定）。
unsafe impl Send for LoadedLibrary {}
unsafe impl Sync for LoadedLibrary {}

impl Drop for LoadedLibrary {
    fn drop(&mut self) {
        unsafe {
            platform::close(self.handle);
        }
    }
}

/// 加载系统 SQLite 并解析最小 C ABI 函数表。
pub(crate) fn load_sqlite_library() -> Result<Arc<LoadedLibrary>, StoreError> {
    let override_path = std::env::var(SQLITE_LIB_ENV)
        .ok()
        .filter(|v| !v.trim().is_empty());
    let candidates: Vec<String> = match override_path {
        Some(path) => vec![path],
        None => platform::candidate_names(),
    };
    if candidates.is_empty() {
        return Err(StoreError::io(format!(
            "当前平台没有系统 SQLite 加载候选（可通过 {SQLITE_LIB_ENV} 指定库路径）"
        )));
    }
    let mut attempted = Vec::new();
    for name in candidates {
        let handle = unsafe { platform::open(&name) };
        let Some(handle) = handle else {
            attempted.push(format!("{name}（打开失败）"));
            continue;
        };
        match SqliteFns::resolve(handle) {
            Ok(fns) => {
                let version = unsafe {
                    let ptr = (fns.libversion)();
                    if ptr.is_null() {
                        String::from("unknown")
                    } else {
                        CStr::from_ptr(ptr).to_string_lossy().into_owned()
                    }
                };
                return Ok(Arc::new(LoadedLibrary {
                    handle,
                    loaded_from: name,
                    version,
                    fns,
                }));
            }
            Err(missing) => {
                attempted.push(format!("{name}（缺少符号 {missing}）"));
                unsafe {
                    platform::close(handle);
                }
            }
        }
    }
    Err(StoreError::io(format!(
        "无法加载系统 SQLite 动态库；已尝试：{}",
        attempted.join("、")
    )))
}

/// 当前系统 SQLite 版本与加载来源（用于 CLI/CI 版本读数）。
pub fn sqlite_runtime_info() -> Result<SqliteRuntimeInfo, StoreError> {
    let lib = load_sqlite_library()?;
    Ok(SqliteRuntimeInfo {
        loaded_from: lib.loaded_from.clone(),
        version: lib.version.clone(),
    })
}

/// 运行时系统 SQLite 信息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqliteRuntimeInfo {
    pub loaded_from: String,
    pub version: String,
}

/// 供 `sqlite_ffi` 解析单个符号的桥接函数。
pub(crate) unsafe fn raw_symbol(handle: LibHandle, name: &str) -> Option<*mut c_void> {
    unsafe { platform::symbol(handle, name) }
}
