// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 微澜（Weilan / ZG Kernel）第一方代码
// 本文件：HttpTransport 的 JVM 单测——覆盖明文限制、HTTPS 校验与错误映射，不访问真实网络。
package com.weilan.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class HttpTransportTest {
    @Test fun cloudMustUseHttpsButLoopbackCanUseHttp() {
        assertNull(LlmHttp.validateBase("https://api.example.com/v1"))
        assertNull(LlmHttp.validateBase("http://127.0.0.1:11434/v1"))
        assertNull(LlmHttp.validateBase("http://localhost:8080/v1"))
        assertNull(LlmHttp.validateBase("http://10.0.2.2:8000/v1"))
        assertNotNull(LlmHttp.validateBase("http://api.example.com/v1"))
        assertNotNull(LlmHttp.validateBase("ftp://example.com"))
        assertNotNull(LlmHttp.validateBase(""))
    }

    @Test fun endpointDoesNotDoubleAppend() {
        assertEquals("https://x/v1/chat/completions", LlmHttp.endpoint("https://x/v1/"))
        assertEquals("https://x/v1/chat/completions", LlmHttp.endpoint("https://x/v1/chat/completions"))
    }

    @Test fun requestBodyCarriesModelAndMessagesButNotSecret() {
        val body = LlmHttp.buildRequest("m1", listOf("user" to "你好"), 128, 0.5)
        val root = JJson.parse(body) as J.O
        assertEquals("m1", root.str("model"))
        assertEquals(128L, root.long("max_tokens"))
        assertEquals(false, root.bool("stream"))
        assertEquals("你好", ((root.arr("messages")!!.v[0] as J.O).str("content")))
        assertEquals(0.5, root.num("temperature")!!, 0.0001)
    }

    @Test fun parsesNonStreamResponse() {
        val body = """{"choices":[{"message":{"role":"assistant","content":"微澜回复"}}]}"""
        val r = LlmHttp.parseContent(body, "application/json")
        assertTrue(r.ok)
        assertEquals("微澜回复", r.text)
    }

    @Test fun parsesSseDeltas() {
        val body = "data: {\"choices\":[{\"delta\":{\"content\":\"你\"}}]}\n\n" +
            "data: {\"choices\":[{\"delta\":{\"content\":\"好\"}}]}\n\ndata: [DONE]\n"
        val r = LlmHttp.parseContent(body, "text/event-stream")
        assertTrue(r.ok)
        assertEquals("你好", r.text)
    }

    @Test fun malformedOrEmptyResponseIsExplicitError() {
        val a = LlmHttp.parseContent("not json", "application/json")
        assertFalse(a.ok)
        assertEquals("BAD_RESPONSE", a.errorCode)
        val b = LlmHttp.parseContent("data: [DONE]\n", "text/event-stream")
        assertFalse(b.ok)
        assertEquals("BAD_RESPONSE", b.errorCode)
    }

    @Test fun friendlyErrorsNeverLeakPathOrKey() {
        for (code in listOf("VALIDATION", "NOT_FOUND", "CONFLICT", "EPOCH_MISMATCH", "BUSY", "CANCELLED", "BUDGET_EXCEEDED", "UNSUPPORTED_FORMAT", "IO")) {
            val msg = ErrorText.friendly(code)
            assertFalse(msg.contains("/"))
            assertFalse(msg.contains("sk-"))
        }
        assertEquals("操作失败", ErrorText.friendly("UNKNOWN"))
    }
}
