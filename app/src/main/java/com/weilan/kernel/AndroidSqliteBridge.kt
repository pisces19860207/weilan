// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 微澜（Weilan / ZG Kernel）第一方代码
// 本文件：Android 平台 SQLite 薄桥（AndroidSqliteBridge，ADR-0006），把 Rust world-store 的 SQLite C ABI 调用转到系统 SQLiteDatabase。
// 口径：不做业务裁决、不保存第二份世界状态，只转发 SQL 与结果；错误文本不返回数据库绝对路径。
// 依赖边界：仅依赖 Android SDK 自带 SQLite 与 org.json；调用方为手写 JNI 薄桥。
package com.weilan.kernel

import android.database.Cursor
import android.database.sqlite.SQLiteDatabase
import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicInteger

/**
 * Android 平台 SQLite 薄桥（ADR-0006）：
 * Rust 内核 world-store 仍按 SQLite C ABI 调 SQL；Android 上由本类把等价调用转给 Android 官方
 * `SQLiteDatabase`（系统自带 SQLite）。不做业务裁决、不保存第二份世界状态，只转发 SQL 与结果。
 *
 * 安全：错误文本只返回 SQLite 错误原因，不返回数据库绝对路径；调用方为 hand-written JNI 薄桥。
 */
object AndroidSqliteBridge {
    private val nextId = AtomicInteger(1)
    private val dbs = ConcurrentHashMap<Int, Handle>()

    private class Handle(val db: SQLiteDatabase) {
        var inTx = false
        var changes = 0
    }

    private fun escape(text: String): String = JSONObject.quote(text)

    private fun fail(message: String, code: Int = 1): String =
        "{\"ok\":false,\"code\":$code,\"message\":${escape(message)}}"

    private fun errorCode(ex: Throwable): Int {
        val msg = (ex.message ?: "").lowercase()
        return when {
            msg.contains("constraint") || msg.contains("unique") || msg.contains("primary key") || msg.contains("foreign key") -> 19
            msg.contains("locked") || msg.contains("busy") -> 5
            else -> 1
        }
    }

    @JvmStatic
    fun open(path: String): String {
        return try {
            val db = SQLiteDatabase.openDatabase(path, null, SQLiteDatabase.OPEN_READWRITE or SQLiteDatabase.CREATE_IF_NECESSARY)
            try { db.enableWriteAheadLogging() } catch (_: Throwable) {}
            try { db.setForeignKeyConstraintsEnabled(true) } catch (_: Throwable) {}
            val id = nextId.getAndIncrement()
            dbs[id] = Handle(db)
            "{\"ok\":true,\"id\":$id}"
        } catch (ex: Throwable) {
            fail(ex.message ?: "SQLite 打开失败", errorCode(ex))
        }
    }

    @JvmStatic
    fun close(id: Int): String {
        val handle = dbs.remove(id) ?: return "{\"ok\":true}"
        return try {
            synchronized(handle) {
                if (handle.inTx) {
                    runCatching { handle.db.endTransaction() }
                    handle.inTx = false
                }
                handle.db.close()
            }
            "{\"ok\":true}"
        } catch (ex: Throwable) {
            fail(ex.message ?: "SQLite 关闭失败", errorCode(ex))
        }
    }

    @JvmStatic
    fun run(id: Int, sql: String): String {
        val handle = dbs[id] ?: return fail("SQLite 连接不存在")
        return try {
            synchronized(handle) {
                val rows = JSONArray()
                var changes = 0
                for (stmt in splitStatements(sql)) {
                    val one = runOne(handle, stmt, rows)
                    if (one >= 0) changes = one
                }
                handle.changes = changes
                "{\"ok\":true,\"rows\":$rows,\"changes\":${handle.changes}}"
            }
        } catch (ex: Throwable) {
            fail(ex.message ?: "SQLite 执行失败", errorCode(ex))
        }
    }

    /** 执行单条 SQL；DML 返回 changes，查询/DDL/事务控制返回 -1。查询结果追加到 rows。 */
    private fun runOne(handle: Handle, sql: String, rows: JSONArray): Int {
        val db = handle.db
        val keyword = keywordOf(sql)
        when (keyword) {
            "BEGIN" -> {
                if (!handle.inTx) {
                    db.beginTransactionNonExclusive()
                    handle.inTx = true
                }
                return -1
            }
            "COMMIT" -> {
                if (handle.inTx) {
                    db.setTransactionSuccessful()
                    db.endTransaction()
                    handle.inTx = false
                }
                return -1
            }
            "ROLLBACK" -> {
                if (handle.inTx) {
                    db.endTransaction()
                    handle.inTx = false
                }
                return -1
            }
            "INSERT", "UPDATE", "DELETE", "REPLACE" -> {
                val changed = db.compileStatement(sql).use { it.executeUpdateDelete() }
                return if (changed < 0) 0 else changed.toInt()
            }
            "CREATE", "DROP", "ALTER", "VACUUM", "ATTACH", "DETACH", "REINDEX", "ANALYZE" -> {
                db.execSQL(sql)
                return -1
            }
            "PRAGMA" -> {
                // PRAGMA 既可能返回结果行（journal_mode），也可能只是设置开关（foreign_keys）；
                // 统一走 rawQuery：无结果行时 rawQuery 也会 step 到 DONE，副作用照常生效。
                collectRows(db, sql, rows)
                return -1
            }
            else -> {
                collectRows(db, sql, rows)
                return -1
            }
        }
    }

    private fun collectRows(db: SQLiteDatabase, sql: String, rows: JSONArray) {
        db.rawQuery(sql, null).use { cursor ->
            val cols = cursor.columnCount
            while (cursor.moveToNext()) {
                val row = JSONArray()
                for (i in 0 until cols) {
                    when (cursor.getType(i)) {
                        Cursor.FIELD_TYPE_NULL -> row.put(JSONObject.NULL)
                        Cursor.FIELD_TYPE_INTEGER -> row.put(cursor.getLong(i))
                        Cursor.FIELD_TYPE_FLOAT -> row.put(cursor.getDouble(i))
                        else -> row.put(cursor.getString(i))
                    }
                }
                rows.put(row)
            }
        }
    }

    private fun keywordOf(sql: String): String {
        var i = 0
        val n = sql.length
        while (i < n) {
            while (i < n && sql[i].isWhitespace()) i++
            if (i + 1 < n && sql[i] == '-' && sql[i + 1] == '-') {
                while (i < n && sql[i] != '\n') i++
            } else if (i + 1 < n && sql[i] == '/' && sql[i + 1] == '*') {
                i += 2
                while (i + 1 < n && !(sql[i] == '*' && sql[i + 1] == '/')) i++
                i += 2
            } else break
        }
        val start = i
        while (i < n && sql[i].isLetter()) i++
        return sql.substring(start, i).uppercase()
    }

    /** 把批量 SQL 按分号拆成单条（跳过单/双引号与注释内的分号）。 */
    private fun splitStatements(sql: String): List<String> {
        val out = ArrayList<String>()
        val cur = StringBuilder()
        var i = 0
        val n = sql.length
        var quote = 0.toChar()
        while (i < n) {
            val ch = sql[i]
            if (quote != 0.toChar()) {
                cur.append(ch)
                if (ch == quote) {
                    if (i + 1 < n && sql[i + 1] == quote) {
                        cur.append(sql[i + 1]); i += 2; continue
                    }
                    quote = 0.toChar()
                }
                i++
                continue
            }
            when {
                ch == '\'' || ch == '"' -> { quote = ch; cur.append(ch); i++ }
                ch == '-' && i + 1 < n && sql[i + 1] == '-' -> {
                    while (i < n && sql[i] != '\n') { cur.append(sql[i]); i++ }
                }
                ch == '/' && i + 1 < n && sql[i + 1] == '*' -> {
                    cur.append(sql[i]); cur.append(sql[i + 1]); i += 2
                    while (i + 1 < n && !(sql[i] == '*' && sql[i + 1] == '/')) { cur.append(sql[i]); i++ }
                    if (i + 1 < n) { cur.append(sql[i]); cur.append(sql[i + 1]); i += 2 }
                }
                ch == ';' -> {
                    val text = cur.toString().trim()
                    if (text.isNotEmpty()) out.add(text)
                    cur.setLength(0); i++
                }
                else -> { cur.append(ch); i++ }
            }
        }
        val text = cur.toString().trim()
        if (text.isNotEmpty()) out.add(text)
        return out
    }
}
