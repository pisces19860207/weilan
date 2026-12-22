// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 最小 SQLite C ABI 声明与安全包装（`Connection` / `Statement`）。
//!
//! 只声明 M1 够用的函数（见 ADR-0003）；不封装完整 SQLite API，不向外暴露裸数据库句柄或裸 SQL。
//! 本文件是 `world-store` 中仅有的两个允许 `unsafe` 的模块之一。
#![deny(unsafe_op_in_unsafe_fn)]
// 最小 C ABI 声明保留完整“够用集合”，部分包装方法在 M1 暂未用到。
#![allow(dead_code)]

use crate::error::StoreError;
use crate::sqlite_loader::{self, LibHandle, LoadedLibrary};
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::Path;
use std::sync::Arc;

/// 不透明 `sqlite3` 句柄。
#[repr(C)]
pub(crate) struct Sqlite3 {
    _private: [u8; 0],
}

/// 不透明 `sqlite3_stmt` 句柄。
#[repr(C)]
pub(crate) struct Sqlite3Stmt {
    _private: [u8; 0],
}

pub(crate) const SQLITE_OK: c_int = 0;
pub(crate) const SQLITE_ROW: c_int = 100;
pub(crate) const SQLITE_DONE: c_int = 101;

pub(crate) const SQLITE_OPEN_READWRITE: c_int = 0x0000_0002;
pub(crate) const SQLITE_OPEN_CREATE: c_int = 0x0000_0004;
pub(crate) const SQLITE_OPEN_FULLMUTEX: c_int = 0x0001_0000;

pub(crate) const SQLITE_BUSY_TIMEOUT_MS: c_int = 5000;

type Destructor = Option<unsafe extern "C" fn(*mut c_void)>;

fn sqlite_transient() -> Destructor {
    // SQLITE_TRANSIENT 约定为 ((sqlite3_destructor_type)-1)
    unsafe { std::mem::transmute::<isize, Destructor>(-1isize) }
}

type OpenV2Fn =
    unsafe extern "C" fn(*const c_char, *mut *mut Sqlite3, c_int, *const c_char) -> c_int;
type PrepareV2Fn = unsafe extern "C" fn(
    *mut Sqlite3,
    *const c_char,
    c_int,
    *mut *mut Sqlite3Stmt,
    *mut *const c_char,
) -> c_int;
type CloseV2Fn = unsafe extern "C" fn(*mut Sqlite3) -> c_int;
type ErrmsgFn = unsafe extern "C" fn(*mut Sqlite3) -> *const c_char;
type BusyTimeoutFn = unsafe extern "C" fn(*mut Sqlite3, c_int) -> c_int;
type StmtFn = unsafe extern "C" fn(*mut Sqlite3Stmt) -> c_int;
type StmtIntFn = unsafe extern "C" fn(*mut Sqlite3Stmt, c_int) -> c_int;
type StmtI64Fn = unsafe extern "C" fn(*mut Sqlite3Stmt, c_int, i64) -> c_int;
type StmtF64Fn = unsafe extern "C" fn(*mut Sqlite3Stmt, c_int, f64) -> c_int;
type BindTextFn =
    unsafe extern "C" fn(*mut Sqlite3Stmt, c_int, *const c_char, c_int, Destructor) -> c_int;
type BindBlobFn =
    unsafe extern "C" fn(*mut Sqlite3Stmt, c_int, *const c_void, c_int, Destructor) -> c_int;
type ColumnCountFn = unsafe extern "C" fn(*mut Sqlite3Stmt) -> c_int;
type ColumnTypeFn = unsafe extern "C" fn(*mut Sqlite3Stmt, c_int) -> c_int;
type ColumnI64Fn = unsafe extern "C" fn(*mut Sqlite3Stmt, c_int) -> i64;
type ColumnF64Fn = unsafe extern "C" fn(*mut Sqlite3Stmt, c_int) -> f64;
type ColumnTextFn = unsafe extern "C" fn(*mut Sqlite3Stmt, c_int) -> *const u8;
type ColumnBlobFn = unsafe extern "C" fn(*mut Sqlite3Stmt, c_int) -> *const c_void;
type ColumnBytesFn = unsafe extern "C" fn(*mut Sqlite3Stmt, c_int) -> c_int;
type DbIntFn = unsafe extern "C" fn(*mut Sqlite3) -> c_int;
type DbI64Fn = unsafe extern "C" fn(*mut Sqlite3) -> i64;
type LibVersionFn = unsafe extern "C" fn() -> *const c_char;

/// 最小函数指针表（由 `sqlite_loader` 解析填充）。
pub(crate) struct SqliteFns {
    pub open_v2: OpenV2Fn,
    pub close_v2: CloseV2Fn,
    pub errmsg: ErrmsgFn,
    pub busy_timeout: BusyTimeoutFn,
    pub prepare_v2: PrepareV2Fn,
    pub finalize: StmtFn,
    pub reset: StmtFn,
    pub clear_bindings: StmtFn,
    pub bind_null: StmtIntFn,
    pub bind_int64: StmtI64Fn,
    pub bind_double: StmtF64Fn,
    pub bind_text: BindTextFn,
    pub bind_blob: BindBlobFn,
    pub step: StmtFn,
    pub column_count: ColumnCountFn,
    pub column_type: ColumnTypeFn,
    pub column_int64: ColumnI64Fn,
    pub column_double: ColumnF64Fn,
    pub column_text: ColumnTextFn,
    pub column_blob: ColumnBlobFn,
    pub column_bytes: ColumnBytesFn,
    pub changes: DbIntFn,
    pub last_insert_rowid: DbI64Fn,
    pub libversion: LibVersionFn,
}

impl SqliteFns {
    pub(crate) fn resolve(handle: LibHandle) -> Result<Self, &'static str> {
        unsafe fn sym<T: Copy>(handle: LibHandle, name: &'static str) -> Result<T, &'static str> {
            let raw = unsafe { sqlite_loader::raw_symbol(handle, name) }.ok_or(name)?;
            Ok(unsafe { std::mem::transmute_copy::<*mut c_void, T>(&raw) })
        }
        let fns = Self {
            open_v2: unsafe { sym::<OpenV2Fn>(handle, "sqlite3_open_v2")? },
            close_v2: unsafe { sym::<CloseV2Fn>(handle, "sqlite3_close_v2")? },
            errmsg: unsafe { sym::<ErrmsgFn>(handle, "sqlite3_errmsg")? },
            busy_timeout: unsafe { sym::<BusyTimeoutFn>(handle, "sqlite3_busy_timeout")? },
            prepare_v2: unsafe { sym::<PrepareV2Fn>(handle, "sqlite3_prepare_v2")? },
            finalize: unsafe { sym::<StmtFn>(handle, "sqlite3_finalize")? },
            reset: unsafe { sym::<StmtFn>(handle, "sqlite3_reset")? },
            clear_bindings: unsafe { sym::<StmtFn>(handle, "sqlite3_clear_bindings")? },
            bind_null: unsafe { sym::<StmtIntFn>(handle, "sqlite3_bind_null")? },
            bind_int64: unsafe { sym::<StmtI64Fn>(handle, "sqlite3_bind_int64")? },
            bind_double: unsafe { sym::<StmtF64Fn>(handle, "sqlite3_bind_double")? },
            bind_text: unsafe { sym::<BindTextFn>(handle, "sqlite3_bind_text")? },
            bind_blob: unsafe { sym::<BindBlobFn>(handle, "sqlite3_bind_blob")? },
            step: unsafe { sym::<StmtFn>(handle, "sqlite3_step")? },
            column_count: unsafe { sym::<ColumnCountFn>(handle, "sqlite3_column_count")? },
            column_type: unsafe { sym::<ColumnTypeFn>(handle, "sqlite3_column_type")? },
            column_int64: unsafe { sym::<ColumnI64Fn>(handle, "sqlite3_column_int64")? },
            column_double: unsafe { sym::<ColumnF64Fn>(handle, "sqlite3_column_double")? },
            column_text: unsafe { sym::<ColumnTextFn>(handle, "sqlite3_column_text")? },
            column_blob: unsafe { sym::<ColumnBlobFn>(handle, "sqlite3_column_blob")? },
            column_bytes: unsafe { sym::<ColumnBytesFn>(handle, "sqlite3_column_bytes")? },
            changes: unsafe { sym::<DbIntFn>(handle, "sqlite3_changes")? },
            last_insert_rowid: unsafe { sym::<DbI64Fn>(handle, "sqlite3_last_insert_rowid")? },
            libversion: unsafe { sym::<LibVersionFn>(handle, "sqlite3_libversion")? },
        };
        Ok(fns)
    }
}

/// 一个 SQLite 连接（封装动态库 + 句柄；Drop 时 `sqlite3_close_v2` 自动回滚未提交事务）。
pub(crate) struct Connection {
    db: *mut Sqlite3,
    lib: Arc<LoadedLibrary>,
    /// `sqlite3_open_v2` 的路径参数由 SQLite 保留到连接关闭（WAL/journal 边车文件会延迟拼路径），
    /// 必须比连接活得更久，不能只放在 `open` 的局部变量里。
    _path_cstr: CString,
}

impl Connection {
    /// 打开（或创建）数据库文件，并设置 `foreign_keys=ON`、`journal_mode=WAL`、`synchronous=FULL`、`busy_timeout`。
    pub(crate) fn open(path: &Path) -> Result<Self, StoreError> {
        let lib = sqlite_loader::load_sqlite_library()?;
        let path_str = path
            .to_str()
            .ok_or_else(|| StoreError::validation("数据库路径不是合法 UTF-8"))?;
        let c_path = CString::new(path_str)
            .map_err(|_| StoreError::validation("数据库路径包含非法 NUL 字符"))?;
        let mut db: *mut Sqlite3 = std::ptr::null_mut();
        let flags = SQLITE_OPEN_READWRITE | SQLITE_OPEN_CREATE | SQLITE_OPEN_FULLMUTEX;
        let rc = unsafe { (lib.fns.open_v2)(c_path.as_ptr(), &mut db, flags, std::ptr::null()) };
        if rc != SQLITE_OK || db.is_null() {
            let message = if db.is_null() {
                format!("sqlite3_open_v2 返回 {rc}")
            } else {
                let msg = unsafe { c_string_to_string((lib.fns.errmsg)(db)) };
                unsafe {
                    (lib.fns.close_v2)(db);
                }
                msg
            };
            return Err(StoreError::from_sqlite_rc(rc, &message));
        }
        let conn = Self {
            db,
            lib,
            _path_cstr: c_path,
        };
        let busy = unsafe { (conn.lib.fns.busy_timeout)(conn.db, SQLITE_BUSY_TIMEOUT_MS) };
        if busy != SQLITE_OK {
            return Err(conn.last_error(busy));
        }
        conn.execute_batch("PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL;")?;
        conn.execute_batch("PRAGMA journal_mode=WAL;")?;
        let journal = {
            let mut stmt = conn.prepare("PRAGMA journal_mode;")?;
            let mut value = String::new();
            while let Step::Row = stmt.step()? {
                value = stmt.column_text(0);
            }
            value
        };
        if !journal.eq_ignore_ascii_case("wal") {
            return Err(StoreError::io(format!(
                "无法启用 WAL 日志模式（journal_mode={journal}）"
            )));
        }
        Ok(conn)
    }

    pub(crate) fn version(&self) -> &str {
        &self.lib.version
    }

    pub(crate) fn loaded_from(&self) -> &str {
        &self.lib.loaded_from
    }

    fn last_error(&self, rc: c_int) -> StoreError {
        let message = unsafe { c_string_to_string((self.lib.fns.errmsg)(self.db)) };
        StoreError::from_sqlite_rc(rc, &message)
    }

    /// 批量执行内部固定 SQL（不接收外部输入）。
    ///
    /// 逐条用 `sqlite3_prepare_v2` + `step` 到 `Done` 执行，不依赖 `sqlite3_exec`：
    /// 本机 winsqlite3 3.53.4 上 `sqlite3_exec` 曾出现返回 OK 却未执行首条 CREATE、
    /// 导致新建存档偶发 “no such table: schema_migrations” 的现象（与路径相关，根因未完全定位）；
    /// 走 prepare/step 路径可稳定建表并完整消费每条语句。
    pub(crate) fn execute_batch(&self, sql: &str) -> Result<(), StoreError> {
        let c_sql = CString::new(sql).map_err(|_| StoreError::validation("SQL 文本包含 NUL"))?;
        let mut cursor: *const c_char = c_sql.as_ptr();
        loop {
            let mut stmt: *mut Sqlite3Stmt = std::ptr::null_mut();
            let mut tail: *const c_char = std::ptr::null();
            let rc =
                unsafe { (self.lib.fns.prepare_v2)(self.db, cursor, -1, &mut stmt, &mut tail) };
            if rc != SQLITE_OK {
                return Err(self.last_error(rc));
            }
            if stmt.is_null() {
                break;
            }
            {
                let mut statement = Statement {
                    conn: self,
                    stmt,
                    _sql: None,
                };
                statement.execute()?;
            }
            if tail.is_null() || unsafe { *tail == 0 } {
                break;
            }
            cursor = tail;
        }
        Ok(())
    }

    pub(crate) fn prepare<'a>(&'a self, sql: &str) -> Result<Statement<'a>, StoreError> {
        let c_sql = CString::new(sql).map_err(|_| StoreError::validation("SQL 文本包含 NUL"))?;
        let mut stmt: *mut Sqlite3Stmt = std::ptr::null_mut();
        let rc = unsafe {
            (self.lib.fns.prepare_v2)(self.db, c_sql.as_ptr(), -1, &mut stmt, std::ptr::null_mut())
        };
        if rc != SQLITE_OK || stmt.is_null() {
            return Err(self.last_error(rc));
        }
        Ok(Statement {
            conn: self,
            stmt,
            _sql: Some(c_sql),
        })
    }

    pub(crate) fn changes(&self) -> i32 {
        unsafe { (self.lib.fns.changes)(self.db) }
    }

    pub(crate) fn last_insert_rowid(&self) -> i64 {
        unsafe { (self.lib.fns.last_insert_rowid)(self.db) }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        if !self.db.is_null() {
            unsafe {
                (self.lib.fns.close_v2)(self.db);
            }
            self.db = std::ptr::null_mut();
        }
    }
}

/// 预编译语句（Drop 时 `sqlite3_finalize`）。
pub(crate) struct Statement<'a> {
    conn: &'a Connection,
    stmt: *mut Sqlite3Stmt,
    /// winsqlite3 会保留 SQL 文本指针直到语句 finalize；必须比语句活得更久，不能只放在 `prepare` 的局部变量里。
    /// `execute_batch` 中多条语句共享同一个批次 `CString`，由其函数栈帧负责存活，因此为 `None`。
    _sql: Option<CString>,
}

/// `step` 返回值。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    Row,
    Done,
}

impl Statement<'_> {
    pub(crate) fn bind_text(&mut self, index: i32, value: &str) -> Result<(), StoreError> {
        let rc = unsafe {
            (self.conn.lib.fns.bind_text)(
                self.stmt,
                index,
                value.as_ptr().cast::<c_char>(),
                value.len() as c_int,
                sqlite_transient(),
            )
        };
        if rc != SQLITE_OK {
            return Err(self.conn.last_error(rc));
        }
        Ok(())
    }

    pub(crate) fn bind_opt_text(
        &mut self,
        index: i32,
        value: Option<&str>,
    ) -> Result<(), StoreError> {
        match value {
            Some(text) => self.bind_text(index, text),
            None => self.bind_null(index),
        }
    }

    pub(crate) fn bind_null(&mut self, index: i32) -> Result<(), StoreError> {
        let rc = unsafe { (self.conn.lib.fns.bind_null)(self.stmt, index) };
        if rc != SQLITE_OK {
            return Err(self.conn.last_error(rc));
        }
        Ok(())
    }

    pub(crate) fn bind_i64(&mut self, index: i32, value: i64) -> Result<(), StoreError> {
        let rc = unsafe { (self.conn.lib.fns.bind_int64)(self.stmt, index, value) };
        if rc != SQLITE_OK {
            return Err(self.conn.last_error(rc));
        }
        Ok(())
    }

    pub(crate) fn bind_blob(&mut self, index: i32, value: &[u8]) -> Result<(), StoreError> {
        let rc = unsafe {
            (self.conn.lib.fns.bind_blob)(
                self.stmt,
                index,
                value.as_ptr().cast::<c_void>(),
                value.len() as c_int,
                sqlite_transient(),
            )
        };
        if rc != SQLITE_OK {
            return Err(self.conn.last_error(rc));
        }
        Ok(())
    }

    pub(crate) fn step(&mut self) -> Result<Step, StoreError> {
        let rc = unsafe { (self.conn.lib.fns.step)(self.stmt) };
        match rc {
            SQLITE_ROW => Ok(Step::Row),
            SQLITE_DONE => Ok(Step::Done),
            other => Err(self.conn.last_error(other)),
        }
    }

    pub(crate) fn reset(&mut self) -> Result<(), StoreError> {
        let rc = unsafe { (self.conn.lib.fns.reset)(self.stmt) };
        if rc != SQLITE_OK {
            return Err(self.conn.last_error(rc));
        }
        Ok(())
    }

    pub(crate) fn clear_bindings(&mut self) -> Result<(), StoreError> {
        let rc = unsafe { (self.conn.lib.fns.clear_bindings)(self.stmt) };
        if rc != SQLITE_OK {
            return Err(self.conn.last_error(rc));
        }
        Ok(())
    }

    pub(crate) fn column_count(&self) -> i32 {
        unsafe { (self.conn.lib.fns.column_count)(self.stmt) }
    }

    pub(crate) fn column_text(&self, index: i32) -> String {
        let ptr = unsafe { (self.conn.lib.fns.column_text)(self.stmt, index) };
        let len = unsafe { (self.conn.lib.fns.column_bytes)(self.stmt, index) };
        if ptr.is_null() || len <= 0 {
            return String::new();
        }
        let slice = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
        String::from_utf8_lossy(slice).into_owned()
    }

    pub(crate) fn column_opt_text(&self, index: i32) -> Option<String> {
        let ptr = unsafe { (self.conn.lib.fns.column_text)(self.stmt, index) };
        if ptr.is_null() {
            None
        } else {
            Some(self.column_text(index))
        }
    }

    pub(crate) fn column_i64(&self, index: i32) -> i64 {
        unsafe { (self.conn.lib.fns.column_int64)(self.stmt, index) }
    }

    pub(crate) fn column_f64(&self, index: i32) -> f64 {
        unsafe { (self.conn.lib.fns.column_double)(self.stmt, index) }
    }

    pub(crate) fn column_blob(&self, index: i32) -> Vec<u8> {
        let ptr = unsafe { (self.conn.lib.fns.column_blob)(self.stmt, index) };
        let len = unsafe { (self.conn.lib.fns.column_bytes)(self.stmt, index) };
        if ptr.is_null() || len <= 0 {
            return Vec::new();
        }
        let slice = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), len as usize) };
        slice.to_vec()
    }

    pub(crate) fn column_is_null(&self, index: i32) -> bool {
        const SQLITE_NULL: c_int = 5;
        unsafe { (self.conn.lib.fns.column_type)(self.stmt, index) == SQLITE_NULL }
    }

    /// 执行一条“非查询”语句（`step` 到 `Done`）。
    pub(crate) fn execute(&mut self) -> Result<(), StoreError> {
        loop {
            match self.step()? {
                Step::Done => return Ok(()),
                Step::Row => continue,
            }
        }
    }
}

impl Drop for Statement<'_> {
    fn drop(&mut self) {
        if !self.stmt.is_null() {
            unsafe {
                (self.conn.lib.fns.finalize)(self.stmt);
            }
            self.stmt = std::ptr::null_mut();
        }
    }
}

unsafe fn c_string_to_string(ptr: *const c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned()
}
