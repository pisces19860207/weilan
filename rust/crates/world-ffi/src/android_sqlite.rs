// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜（Weilan / ZG Kernel）第一方代码
//! Android 专用 SQLite C ABI 垫片（ADR-0006）：把 world-store 的 SQLite C 调用转给
//! Kotlin `AndroidSqliteBridge`（Android 官方 `SQLiteDatabase`），不引第三方库。
//!
//! 本模块只在 `world-ffi` 的 Android 构建中参与编译，符号经 `dlsym(RTLD_DEFAULT)` 由
//! world-store 解析。只做参数转发与错误码映射，不做业务裁决；不暴露裸 SQL 给 UI。
#![deny(unsafe_op_in_unsafe_fn)]

use crate::jni::{self, JniEnv};
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::ptr;
use world_core::Json;

type JClass = *mut c_void;
type JObject = *mut c_void;

const JNI_FIND_CLASS: usize = 6;
const JNI_EXCEPTION_CLEAR: usize = 17;
const JNI_DELETE_LOCAL_REF: usize = 23;
const JNI_GET_STATIC_METHOD_ID: usize = 113;
const JNI_CALL_STATIC_OBJECT_METHOD: usize = 114;

const SQLITE_OK: c_int = 0;
const SQLITE_ERROR: c_int = 1;
const SQLITE_ROW: c_int = 100;
const SQLITE_DONE: c_int = 101;

const BRIDGE_CLASS: &str = "com/weilan/kernel/AndroidSqliteBridge\0";
const METHOD_OPEN: &str = "open\0";
const SIG_OPEN: &str = "(Ljava/lang/String;)Ljava/lang/String;\0";
const METHOD_RUN: &str = "run\0";
const SIG_RUN: &str = "(ILjava/lang/String;)Ljava/lang/String;\0";
const METHOD_CLOSE: &str = "close\0";
const SIG_CLOSE: &str = "(I)Ljava/lang/String;\0";

type CallStaticObjectFn = unsafe extern "system" fn(JniEnv, JClass, *mut c_void, ...) -> JObject;

fn jni_find_class(env: JniEnv, name: &str) -> Option<JClass> {
    let f: unsafe extern "system" fn(JniEnv, *const c_char) -> JClass =
        unsafe { jni::raw_jni_fn(env, JNI_FIND_CLASS) };
    let ptr = unsafe { f(env, name.as_ptr().cast()) };
    if ptr.is_null() {
        unsafe {
            let clear: unsafe extern "system" fn(JniEnv) =
                jni::raw_jni_fn(env, JNI_EXCEPTION_CLEAR);
            clear(env);
        }
        None
    } else {
        Some(ptr)
    }
}

fn jni_static_method(env: JniEnv, class: JClass, name: &str, sig: &str) -> Option<*mut c_void> {
    let f: unsafe extern "system" fn(JniEnv, JClass, *const c_char, *const c_char) -> *mut c_void =
        unsafe { jni::raw_jni_fn(env, JNI_GET_STATIC_METHOD_ID) };
    let mid = unsafe { f(env, class, name.as_ptr().cast(), sig.as_ptr().cast()) };
    if mid.is_null() {
        unsafe {
            let clear: unsafe extern "system" fn(JniEnv) =
                jni::raw_jni_fn(env, JNI_EXCEPTION_CLEAR);
            clear(env);
        }
        None
    } else {
        Some(mid)
    }
}

fn jni_delete(env: JniEnv, obj: JObject) {
    if obj.is_null() {
        return;
    }
    let f: unsafe extern "system" fn(JniEnv, JObject) =
        unsafe { jni::raw_jni_fn(env, JNI_DELETE_LOCAL_REF) };
    unsafe { f(env, obj) };
}

#[derive(Clone, Copy)]
enum BridgeArg<'a> {
    Int(c_int),
    Str(&'a str),
    IntStr(c_int, &'a str),
}

fn invoke_bridge(
    env: JniEnv,
    method: &str,
    sig: &str,
    arg: BridgeArg<'_>,
) -> Result<Json, (c_int, String)> {
    let class = jni_find_class(env, BRIDGE_CLASS)
        .ok_or((SQLITE_ERROR, "找不到 SQLite 桥类".to_string()))?;
    let mid = match jni_static_method(env, class, method, sig) {
        Some(mid) => mid,
        None => {
            jni_delete(env, class);
            return Err((SQLITE_ERROR, "找不到 SQLite 桥方法".to_string()));
        }
    };
    let call: CallStaticObjectFn = unsafe { jni::raw_jni_fn(env, JNI_CALL_STATIC_OBJECT_METHOD) };
    let result = unsafe {
        match arg {
            BridgeArg::Int(id) => call(env, class, mid, id),
            BridgeArg::Str(text) => {
                let jtext = jni::jstring_from_rust(env, text);
                let out = call(env, class, mid, jtext);
                jni_delete(env, jtext);
                out
            }
            BridgeArg::IntStr(id, text) => {
                let jtext = jni::jstring_from_rust(env, text);
                let out = call(env, class, mid, id, jtext);
                jni_delete(env, jtext);
                out
            }
        }
    };
    jni_delete(env, class);
    if result.is_null() {
        unsafe {
            let clear: unsafe extern "system" fn(JniEnv) =
                jni::raw_jni_fn(env, JNI_EXCEPTION_CLEAR);
            clear(env);
        }
        return Err((SQLITE_ERROR, "SQLite 桥调用失败".to_string()));
    }
    let raw = unsafe { jni::string_from_jstring(env, result) }.unwrap_or_default();
    jni_delete(env, result);
    let parsed = world_core::json::parse_str(&raw)
        .map_err(|_| (SQLITE_ERROR, "SQLite 桥返回无效 JSON".to_string()))?;
    let ok = parsed
        .as_object()
        .and_then(|o| o.get("ok"))
        .and_then(Json::as_bool)
        .unwrap_or(false);
    if ok {
        Ok(parsed)
    } else {
        let obj = parsed.as_object();
        let code = obj
            .and_then(|o| o.get("code"))
            .and_then(Json::as_i64)
            .unwrap_or(SQLITE_ERROR as i64) as c_int;
        let message = obj
            .and_then(|o| o.get("message"))
            .and_then(Json::as_str)
            .unwrap_or("SQLite 调用失败")
            .to_string();
        Err((code, message))
    }
}

fn current_env() -> Option<JniEnv> {
    jni::current_env()
}

#[derive(Clone)]
enum BindVal {
    Null,
    Int(i64),
    Float(f64),
    Text(String),
    Blob(Vec<u8>),
}

struct DbState {
    id: i32,
    last_error: CString,
    changes: c_int,
    last_rowid: i64,
}

struct StmtState {
    db: *mut DbState,
    sql: String,
    binds: Vec<BindVal>,
    rows: Vec<Vec<Json>>,
    started: bool,
    row_idx: isize,
    text_cache: HashMap<usize, CString>,
}

fn set_db_error(db: &mut DbState, message: &str) {
    db.last_error = CString::new(message.replace('\0', " ")).unwrap_or_default();
}

fn sql_literal(val: &BindVal) -> String {
    match val {
        BindVal::Null => "NULL".to_string(),
        BindVal::Int(v) => v.to_string(),
        BindVal::Float(v) => {
            if v.is_finite() {
                format!("{v}")
            } else {
                "NULL".to_string()
            }
        }
        BindVal::Text(s) => format!("'{}'", s.replace('\0', " ").replace('\'', "''")),
        BindVal::Blob(bytes) => {
            let mut out = String::with_capacity(bytes.len() * 2 + 3);
            out.push_str("X'");
            for b in bytes {
                out.push_str(&format!("{b:02x}"));
            }
            out.push('\'');
            out
        }
    }
}

/// 把 `?` 占位符替换为已绑定字面量（跳过字符串/标识符引号内与注释内的 `?`）。
fn materialize_sql(stmt: &StmtState) -> String {
    let mut out = String::with_capacity(stmt.sql.len() + 32);
    let bytes = stmt.sql.as_bytes();
    let mut i = 0usize;
    let mut next_bind = 0usize;
    let mut quote = 0u8;
    while i < bytes.len() {
        let b = bytes[i];
        if quote != 0 {
            out.push(b as char);
            if b == quote {
                if i + 1 < bytes.len() && bytes[i + 1] == quote {
                    out.push(quote as char);
                    i += 2;
                    continue;
                }
                quote = 0;
            }
            i += 1;
            continue;
        }
        match b {
            b'\'' | b'"' => {
                quote = b;
                out.push(b as char);
                i += 1;
            }
            b'-' if i + 1 < bytes.len() && bytes[i + 1] == b'-' => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    out.push(bytes[i] as char);
                    i += 1;
                }
            }
            b'?' => {
                // 支持 SQLite 编号占位符 `?1`/`?2`，否则残留的数字会被拼进 SQL 字面量。
                i += 1;
                let mut explicit: Option<usize> = None;
                let mut number = 0usize;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    number = number
                        .saturating_mul(10)
                        .saturating_add((bytes[i] - b'0') as usize);
                    explicit = Some(number.saturating_sub(1));
                    i += 1;
                }
                let bind_pos = match explicit {
                    Some(pos) => pos,
                    None => {
                        let pos = next_bind;
                        next_bind += 1;
                        pos
                    }
                };
                let val = stmt.binds.get(bind_pos).cloned().unwrap_or(BindVal::Null);
                out.push_str(&sql_literal(&val));
            }
            _ => {
                // 按 UTF-8 字符推进，避免多字节被拆散
                let ch = stmt.sql[i..].chars().next().unwrap_or('\u{fffd}');
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }
    out
}

unsafe fn run_sql(db: &mut DbState, sql: &str) -> Result<(Vec<Vec<Json>>, c_int), (c_int, String)> {
    let env = current_env().ok_or((SQLITE_ERROR, "当前线程没有 JNI 环境".to_string()))?;
    let parsed = invoke_bridge(env, METHOD_RUN, SIG_RUN, BridgeArg::IntStr(db.id, sql))?;
    let rows = parsed
        .as_object()
        .and_then(|o| o.get("rows"))
        .and_then(Json::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|row| row.as_array().cloned())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let changes = parsed
        .as_object()
        .and_then(|o| o.get("changes"))
        .and_then(Json::as_i64)
        .unwrap_or(0) as c_int;
    Ok((rows, changes))
}

// ------------------------------ SQLite C ABI ------------------------------

/// # Safety
/// `filename` 为 NUL 结尾路径；`pp_db` 为可写指针。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sqlite3_open_v2(
    filename: *const c_char,
    pp_db: *mut *mut c_void,
    _flags: c_int,
    _vfs: *const c_char,
) -> c_int {
    if pp_db.is_null() {
        return SQLITE_ERROR;
    }
    unsafe {
        *pp_db = ptr::null_mut();
    }
    if filename.is_null() {
        return SQLITE_ERROR;
    }
    let path = unsafe { CStr::from_ptr(filename) }.to_string_lossy();
    let Some(env) = current_env() else {
        return SQLITE_ERROR;
    };
    let reply = match invoke_bridge(env, METHOD_OPEN, SIG_OPEN, BridgeArg::Str(path.as_ref())) {
        Ok(reply) => reply,
        Err(_) => return SQLITE_ERROR,
    };
    let id = reply
        .as_object()
        .and_then(|o| o.get("id"))
        .and_then(Json::as_i64)
        .unwrap_or(0) as i32;
    if id == 0 {
        return SQLITE_ERROR;
    }
    let db = Box::into_raw(Box::new(DbState {
        id,
        last_error: CString::new("").unwrap_or_default(),
        changes: 0,
        last_rowid: 0,
    }));
    unsafe {
        *pp_db = db.cast();
    }
    SQLITE_OK
}

/// # Safety
/// `db` 为 `sqlite3_open_v2` 返回句柄或空指针。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sqlite3_close_v2(db: *mut c_void) -> c_int {
    if db.is_null() {
        return SQLITE_OK;
    }
    let db = unsafe { Box::from_raw(db.cast::<DbState>()) };
    if let Some(env) = current_env() {
        let _ = invoke_bridge(env, METHOD_CLOSE, SIG_CLOSE, BridgeArg::Int(db.id));
    }
    SQLITE_OK
}

/// # Safety
/// `db` 为有效连接句柄。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sqlite3_errmsg(db: *mut c_void) -> *const c_char {
    if db.is_null() {
        return c"error".as_ptr();
    }
    let db = unsafe { &*db.cast::<DbState>() };
    db.last_error.as_ptr()
}

/// # Safety
/// `db` 为有效连接句柄。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sqlite3_busy_timeout(_db: *mut c_void, _ms: c_int) -> c_int {
    SQLITE_OK
}

/// # Safety
/// `sql` 为 NUL 结尾 SQL；回调可为空，errmsg 为可空输出指针。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sqlite3_exec(
    db: *mut c_void,
    sql: *const c_char,
    _callback: *const c_void,
    _arg: *mut c_void,
    errmsg: *mut *mut c_char,
) -> c_int {
    if db.is_null() || sql.is_null() {
        return SQLITE_ERROR;
    }
    let db = unsafe { &mut *db.cast::<DbState>() };
    let text = unsafe { CStr::from_ptr(sql) }.to_string_lossy().to_string();
    match unsafe { run_sql(db, &text) } {
        Ok((_rows, changes)) => {
            db.changes = changes;
            db.last_error = CString::new("").unwrap_or_default();
            SQLITE_OK
        }
        Err((code, message)) => {
            set_db_error(db, &message);
            if !errmsg.is_null() {
                let c = CString::new(message.replace('\0', " ")).unwrap_or_default();
                unsafe {
                    *errmsg = c.into_raw();
                }
            }
            code
        }
    }
}

/// # Safety
/// `pp_stmt` 可写；`sql` 为 NUL 结尾或按 nByte 指定长度的 SQL。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sqlite3_prepare_v2(
    db: *mut c_void,
    sql: *const c_char,
    n_byte: c_int,
    pp_stmt: *mut *mut c_void,
    _tail: *mut *const c_char,
) -> c_int {
    if db.is_null() || sql.is_null() || pp_stmt.is_null() {
        return SQLITE_ERROR;
    }
    let sql_text = if n_byte < 0 {
        unsafe { CStr::from_ptr(sql) }
            .to_string_lossy()
            .into_owned()
    } else {
        let slice = unsafe { std::slice::from_raw_parts(sql.cast::<u8>(), n_byte as usize) };
        String::from_utf8_lossy(slice).into_owned()
    };
    let stmt = Box::into_raw(Box::new(StmtState {
        db: db.cast(),
        sql: sql_text,
        binds: Vec::new(),
        rows: Vec::new(),
        started: false,
        row_idx: -1,
        text_cache: HashMap::new(),
    }));
    unsafe {
        *pp_stmt = stmt.cast();
    }
    SQLITE_OK
}

/// # Safety
/// `stmt` 为 `sqlite3_prepare_v2` 返回句柄或空指针。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sqlite3_finalize(stmt: *mut c_void) -> c_int {
    if !stmt.is_null() {
        unsafe {
            drop(Box::from_raw(stmt.cast::<StmtState>()));
        }
    }
    SQLITE_OK
}

/// # Safety
/// `stmt` 为有效预编译语句。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sqlite3_reset(stmt: *mut c_void) -> c_int {
    if !stmt.is_null() {
        let s = unsafe { &mut *stmt.cast::<StmtState>() };
        s.started = false;
        s.rows.clear();
        s.row_idx = -1;
        s.text_cache.clear();
    }
    SQLITE_OK
}

/// # Safety
/// `stmt` 为有效预编译语句。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sqlite3_clear_bindings(stmt: *mut c_void) -> c_int {
    if !stmt.is_null() {
        let s = unsafe { &mut *stmt.cast::<StmtState>() };
        s.binds.clear();
    }
    SQLITE_OK
}

unsafe fn store_bind(stmt: *mut c_void, index: c_int, val: BindVal) -> c_int {
    if stmt.is_null() || index <= 0 {
        return SQLITE_ERROR;
    }
    let s = unsafe { &mut *stmt.cast::<StmtState>() };
    let idx = index as usize;
    if s.binds.len() < idx {
        s.binds.resize(idx, BindVal::Null);
    }
    s.binds[idx - 1] = val;
    SQLITE_OK
}

/// # Safety
/// 标准 SQLite bind 约定。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sqlite3_bind_null(stmt: *mut c_void, index: c_int) -> c_int {
    unsafe { store_bind(stmt, index, BindVal::Null) }
}

/// # Safety
/// 标准 SQLite bind 约定。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sqlite3_bind_int64(stmt: *mut c_void, index: c_int, value: i64) -> c_int {
    unsafe { store_bind(stmt, index, BindVal::Int(value)) }
}

/// # Safety
/// 标准 SQLite bind 约定。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sqlite3_bind_double(stmt: *mut c_void, index: c_int, value: f64) -> c_int {
    unsafe { store_bind(stmt, index, BindVal::Float(value)) }
}

/// # Safety
/// `text` 至少可读 `len` 字节（len<0 时按 NUL 结尾读取）。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sqlite3_bind_text(
    stmt: *mut c_void,
    index: c_int,
    text: *const c_char,
    len: c_int,
    _destructor: *const c_void,
) -> c_int {
    let value = if text.is_null() {
        BindVal::Null
    } else if len < 0 {
        BindVal::Text(
            unsafe { CStr::from_ptr(text) }
                .to_string_lossy()
                .into_owned(),
        )
    } else {
        let slice = unsafe { std::slice::from_raw_parts(text.cast::<u8>(), len as usize) };
        BindVal::Text(String::from_utf8_lossy(slice).into_owned())
    };
    unsafe { store_bind(stmt, index, value) }
}

/// # Safety
/// `blob` 至少可读 `len` 字节。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sqlite3_bind_blob(
    stmt: *mut c_void,
    index: c_int,
    blob: *const c_void,
    len: c_int,
    _destructor: *const c_void,
) -> c_int {
    let value = if blob.is_null() || len < 0 {
        BindVal::Null
    } else {
        let slice = unsafe { std::slice::from_raw_parts(blob.cast::<u8>(), len as usize) };
        BindVal::Blob(slice.to_vec())
    };
    unsafe { store_bind(stmt, index, value) }
}

/// # Safety
/// `stmt` 为有效预编译语句。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sqlite3_step(stmt: *mut c_void) -> c_int {
    if stmt.is_null() {
        return SQLITE_ERROR;
    }
    let s = unsafe { &mut *stmt.cast::<StmtState>() };
    if !s.started {
        let sql = materialize_sql(s);
        let db = unsafe { &mut *s.db };
        match unsafe { run_sql(db, &sql) } {
            Ok((rows, changes)) => {
                db.changes = changes;
                db.last_error = CString::new("").unwrap_or_default();
                s.rows = rows;
                s.started = true;
                s.row_idx = -1;
                s.text_cache.clear();
            }
            Err((code, message)) => {
                set_db_error(db, &message);
                return code;
            }
        }
    }
    s.row_idx += 1;
    if s.row_idx >= 0 && (s.row_idx as usize) < s.rows.len() {
        SQLITE_ROW
    } else {
        SQLITE_DONE
    }
}

/// # Safety
/// `stmt` 为有效预编译语句。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sqlite3_column_count(stmt: *mut c_void) -> c_int {
    if stmt.is_null() {
        return 0;
    }
    let s = unsafe { &*stmt.cast::<StmtState>() };
    s.rows.first().map(|r| r.len() as c_int).unwrap_or(0)
}

fn column_value(s: &StmtState, index: c_int) -> Option<&Json> {
    if index < 0 || s.row_idx < 0 {
        return None;
    }
    s.rows
        .get(s.row_idx as usize)
        .and_then(|row| row.get(index as usize))
}

fn value_as_text(v: &Json) -> Option<String> {
    match v {
        Json::Null => None,
        Json::String(s) => Some(s.clone()),
        Json::Number(n) => Some(
            n.as_i64()
                .map(|i| i.to_string())
                .unwrap_or_else(|| n.as_f64().to_string()),
        ),
        Json::Bool(b) => Some(if *b { "1".into() } else { "0".into() }),
        other => Some(other.to_json_string()),
    }
}

/// # Safety
/// `stmt` 为有效预编译语句。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sqlite3_column_type(stmt: *mut c_void, index: c_int) -> c_int {
    if stmt.is_null() {
        return 5;
    }
    let s = unsafe { &*stmt.cast::<StmtState>() };
    match column_value(s, index) {
        None | Some(Json::Null) => 5,
        Some(Json::String(_)) => 3,
        Some(Json::Number(n)) => {
            if n.as_i64().is_some() {
                1
            } else {
                2
            }
        }
        Some(_) => 3,
    }
}

/// # Safety
/// `stmt` 为有效预编译语句。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sqlite3_column_int64(stmt: *mut c_void, index: c_int) -> i64 {
    if stmt.is_null() {
        return 0;
    }
    let s = unsafe { &*stmt.cast::<StmtState>() };
    match column_value(s, index) {
        Some(Json::Number(n)) => n.as_i64().unwrap_or_else(|| n.as_f64() as i64),
        Some(Json::String(t)) => t.trim().parse::<i64>().unwrap_or(0),
        _ => 0,
    }
}

/// # Safety
/// `stmt` 为有效预编译语句。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sqlite3_column_double(stmt: *mut c_void, index: c_int) -> f64 {
    if stmt.is_null() {
        return 0.0;
    }
    let s = unsafe { &*stmt.cast::<StmtState>() };
    match column_value(s, index) {
        Some(Json::Number(n)) => n.as_f64(),
        Some(Json::String(t)) => t.trim().parse::<f64>().unwrap_or(0.0),
        _ => 0.0,
    }
}

/// # Safety
/// `stmt` 为有效预编译语句；返回指针在下一次 step/reset/finalize 前有效。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sqlite3_column_text(stmt: *mut c_void, index: c_int) -> *const u8 {
    if stmt.is_null() || index < 0 {
        return ptr::null();
    }
    let s = unsafe { &mut *stmt.cast::<StmtState>() };
    let Some(text) = column_value(s, index).and_then(value_as_text) else {
        return ptr::null();
    };
    let c = CString::new(text.replace('\0', " ")).unwrap_or_default();
    let ptr = c.as_ptr();
    s.text_cache.insert(index as usize, c);
    ptr
}

/// # Safety
/// `stmt` 为有效预编译语句。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sqlite3_column_blob(_stmt: *mut c_void, _index: c_int) -> *const c_void {
    ptr::null()
}

/// # Safety
/// `stmt` 为有效预编译语句。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sqlite3_column_bytes(stmt: *mut c_void, index: c_int) -> c_int {
    if stmt.is_null() {
        return 0;
    }
    let s = unsafe { &*stmt.cast::<StmtState>() };
    column_value(s, index)
        .and_then(value_as_text)
        .map(|t| t.len() as c_int)
        .unwrap_or(0)
}

/// # Safety
/// `db` 为有效连接句柄。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sqlite3_changes(db: *mut c_void) -> c_int {
    if db.is_null() {
        return 0;
    }
    unsafe { &*db.cast::<DbState>() }.changes
}

/// # Safety
/// `db` 为有效连接句柄。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sqlite3_last_insert_rowid(db: *mut c_void) -> i64 {
    if db.is_null() {
        return 0;
    }
    unsafe { &*db.cast::<DbState>() }.last_rowid
}

/// # Safety
/// 无参数，返回静态字符串。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sqlite3_libversion() -> *const c_char {
    c"android-framework-sqlite".as_ptr()
}

/// # Safety
/// `ptr` 必须由本模块返回且尚未释放，或为空。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sqlite3_free(ptr: *mut c_void) {
    if !ptr.is_null() {
        unsafe {
            drop(CString::from_raw(ptr.cast::<c_char>()));
        }
    }
}
