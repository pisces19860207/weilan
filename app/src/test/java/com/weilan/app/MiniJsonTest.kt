// 微澜（Weilan / ZG Kernel）第一方代码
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