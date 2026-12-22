// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 微澜（Weilan / ZG Kernel）第一方代码
// 本文件：MiniJson 的 JVM 单测——覆盖解析、转义、类型读取与错误输入。
package com.weilan.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class MiniJsonTest {
    @Test fun roundTripNestedObject() {
        val src = """{"a":1,"b":[true,null,"x\n\"y\""],"c":{"d":1.5}}"""
        val parsed = JJson.parse(src) as J.O
        assertEquals(1L, parsed.long("a"))
        assertEquals(1.5, parsed.obj("c")!!.num("d")!!, 0.0001)
        assertTrue(parsed.str("a") == null)
        val again = JJson.parse(parsed.json()) as J.O
        assertEquals(parsed, again)
        assertEquals("x\n\"y\"", ((parsed.arr("b")?.v?.get(2)) as J.S).v)
    }

    @Test fun helpersWriteExpectedJson() {
        val o = jObj("k" to jStr("v"), "n" to jInt(3), "b" to jBool(false))
        assertEquals("""{"k":"v","n":3,"b":false}""", o.json())
        assertEquals("v", o.text("k"))
        assertEquals("", o.text("missing"))
        assertNull(o.obj("missing"))
    }

    @Test(expected = IllegalArgumentException::class)
    fun rejectsTrailingGarbage() {
        JJson.parse("{} trailing")
    }

    @Test(expected = IllegalArgumentException::class)
    fun rejectsUnclosedString() {
        JJson.parse("{\"a\":\"oops}")
    }
}
