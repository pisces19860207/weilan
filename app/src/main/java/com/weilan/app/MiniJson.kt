// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 微澜（Weilan / ZG Kernel）第一方代码
// 本文件：零第三方依赖的最小 JSON 模型与编解码（J / JJson 与 jObj/jStr 等工厂）。
// 口径：只服务手写 FFI 信封、网络请求与界面表单；不承担业务校验（合法性由微澜内核裁决）。
// 依赖边界：纯 Kotlin 标准库，不引第三方 JSON 库。
package com.weilan.app

/** 零第三方依赖的最小 JSON 模型与编解码（仅用于手写 FFI 信封与网络请求）。 */
sealed class J {
    data class O(val v: Map<String, J>) : J() {
        operator fun get(key: String): J? = v[key]
        fun str(key: String): String? = (v[key] as? S)?.v
        fun bool(key: String): Boolean? = (v[key] as? B)?.v
        fun num(key: String): Double? = (v[key] as? N)?.v
        fun long(key: String): Long? = num(key)?.toLong()
        fun arr(key: String): A? = v[key] as? A
        fun obj(key: String): O? = v[key] as? O
    }
    data class A(val v: List<J>) : J()
    data class S(val v: String) : J()
    data class N(val v: Double) : J()
    data class B(val v: Boolean) : J()
    object Null : J()

    fun json(): String = JJson.write(this)
}

object JJson {
    fun parse(text: String): J {
        val p = Parser(text)
        val value = p.value()
        p.skipWs()
        if (p.pos != text.length) throw IllegalArgumentException("JSON 尾部有多余内容")
        return value
    }

    fun write(value: J): String = StringBuilder().also { writeTo(value, it) }.toString()

    private fun writeTo(value: J, out: StringBuilder) {
        when (value) {
            is J.O -> {
                out.append('{')
                var first = true
                for ((k, v) in value.v) {
                    if (!first) out.append(',')
                    first = false
                    writeString(k, out); out.append(':'); writeTo(v, out)
                }
                out.append('}')
            }
            is J.A -> {
                out.append('[')
                value.v.forEachIndexed { i, v -> if (i > 0) out.append(','); writeTo(v, out) }
                out.append(']')
            }
            is J.S -> writeString(value.v, out)
            is J.N -> {
                if (value.v == value.v.toLong().toDouble()) out.append(value.v.toLong()) else out.append(value.v)
            }
            is J.B -> out.append(if (value.v) "true" else "false")
            J.Null -> out.append("null")
        }
    }

    private fun writeString(s: String, out: StringBuilder) {
        out.append('"')
        for (ch in s) {
            when (ch) {
                '"' -> out.append("\\\"")
                '\\' -> out.append("\\\\")
                '\n' -> out.append("\\n")
                '\r' -> out.append("\\r")
                '\t' -> out.append("\\t")
                else -> if (ch.code < 0x20) out.append(String.format("\\u%04x", ch.code)) else out.append(ch)
            }
        }
        out.append('"')
    }

    private class Parser(private val s: String) {
        var pos = 0
        fun skipWs() { while (pos < s.length && s[pos].isWhitespace()) pos++ }
        fun value(): J {
            skipWs(); if (pos >= s.length) throw IllegalArgumentException("JSON 提前结束")
            return when (s[pos]) {
                '{' -> obj(); '[' -> arr(); '"' -> J.S(str()); 't' -> literal("true", J.B(true))
                'f' -> literal("false", J.B(false)); 'n' -> literal("null", J.Null)
                else -> number()
            }
        }
        private fun literal(lit: String, value: J): J {
            if (!s.startsWith(lit, pos)) throw IllegalArgumentException("JSON 字面量非法")
            pos += lit.length; return value
        }
        private fun obj(): J.O {
            pos++; val map = LinkedHashMap<String, J>(); skipWs()
            if (pos < s.length && s[pos] == '}') { pos++; return J.O(map) }
            while (true) {
                skipWs(); if (pos >= s.length || s[pos] != '"') throw IllegalArgumentException("JSON 对象键非法")
                val key = str(); skipWs()
                if (pos >= s.length || s[pos] != ':') throw IllegalArgumentException("JSON 缺少冒号")
                pos++; map[key] = value(); skipWs()
                if (pos >= s.length) throw IllegalArgumentException("JSON 对象未闭合")
                when (s[pos]) {
                    ',' -> pos++
                    '}' -> { pos++; return J.O(map) }
                    else -> throw IllegalArgumentException("JSON 对象分隔符非法")
                }
            }
        }
        private fun arr(): J.A {
            pos++; val list = ArrayList<J>(); skipWs()
            if (pos < s.length && s[pos] == ']') { pos++; return J.A(list) }
            while (true) {
                list.add(value()); skipWs()
                if (pos >= s.length) throw IllegalArgumentException("JSON 数组未闭合")
                when (s[pos]) {
                    ',' -> pos++
                    ']' -> { pos++; return J.A(list) }
                    else -> throw IllegalArgumentException("JSON 数组分隔符非法")
                }
            }
        }
        private fun str(): String {
            pos++; val out = StringBuilder()
            while (pos < s.length) {
                val ch = s[pos++]
                when (ch) {
                    '"' -> return out.toString()
                    '\\' -> {
                        if (pos >= s.length) throw IllegalArgumentException("JSON 转义未闭合")
                        when (val e = s[pos++]) {
                            '"' -> out.append('"'); '\\' -> out.append('\\'); '/' -> out.append('/')
                            'b' -> out.append('\b'); 'f' -> out.append('\u000C'); 'n' -> out.append('\n')
                            'r' -> out.append('\r'); 't' -> out.append('\t')
                            'u' -> {
                                if (pos + 4 > s.length) throw IllegalArgumentException("JSON unicode 转义非法")
                                out.append(s.substring(pos, pos + 4).toInt(16).toChar()); pos += 4
                            }
                            else -> throw IllegalArgumentException("JSON 未知转义：$e")
                        }
                    }
                    else -> out.append(ch)
                }
            }
            throw IllegalArgumentException("JSON 字符串未闭合")
        }
        private fun number(): J.N {
            val start = pos
            if (pos < s.length && s[pos] == '-') pos++
            while (pos < s.length && (s[pos].isDigit() || s[pos] in ".eE+-")) pos++
            if (start == pos) throw IllegalArgumentException("JSON 数字非法")
            return J.N(s.substring(start, pos).toDouble())
        }
    }
}

fun jObj(vararg pairs: Pair<String, J>): J.O = J.O(linkedMapOf(*pairs))
fun jArr(items: List<J>): J.A = J.A(items)
fun jStr(v: String): J = J.S(v)
fun jLong(v: Long): J = J.N(v.toDouble())
fun jInt(v: Int): J = J.N(v.toDouble())
fun jBool(v: Boolean): J = J.B(v)
