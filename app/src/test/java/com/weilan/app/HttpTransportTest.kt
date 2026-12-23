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

    @Test fun endpointsFollowProtocolAndDefaultVersion() {
        assertEquals("https://api.openai.com/v1/responses", LlmHttp.endpoint("https://api.openai.com", LlmProtocol.OPENAI_RESPONSES))
        assertEquals("https://api.openai.com/v1/responses", LlmHttp.endpoint("https://api.openai.com/v1", LlmProtocol.OPENAI_RESPONSES))
        assertEquals("https://api.openai.com/v1/responses", LlmHttp.endpoint("https://api.openai.com/v1/responses", LlmProtocol.OPENAI_RESPONSES))
        assertEquals("https://api.anthropic.com/v1/messages", LlmHttp.endpoint("https://api.anthropic.com", LlmProtocol.ANTHROPIC_MESSAGES))
        assertEquals("https://api.anthropic.com/v1/messages", LlmHttp.endpoint("https://api.anthropic.com/v1", LlmProtocol.ANTHROPIC_MESSAGES))
        assertEquals("https://api.deepseek.com/chat/completions", LlmHttp.endpoint("https://api.deepseek.com", LlmProtocol.OPENAI_CHAT))
        assertEquals("https://x/v1/messages", LlmHttp.endpoint("https://x/v1/chat/completions", LlmProtocol.ANTHROPIC_MESSAGES))
    }

    @Test fun responsesRequestUsesInstructionsAndInput() {
        val body = LlmHttp.buildRequest(
            "m", listOf("system" to "世界观", "user" to "你好"), 256, 0.7,
            protocol = LlmProtocol.OPENAI_RESPONSES,
        )
        val root = JJson.parse(body) as J.O
        assertEquals("m", root.str("model"))
        assertEquals("世界观", root.str("instructions"))
        assertEquals(256L, root.long("max_output_tokens"))
        assertNull(root.get("messages"))
        val input = root.arr("input")!!.v
        assertEquals(1, input.size)
        assertEquals("user", (input[0] as J.O).str("role"))
        assertEquals("你好", (input[0] as J.O).str("content"))
    }

    @Test fun anthropicRequestMovesSystemAndAlternatesRoles() {
        val body = LlmHttp.buildRequest(
            "claude",
            listOf("system" to "设定", "assistant" to "你好", "user" to "在吗", "user" to "补充"),
            512, 1.6,
            protocol = LlmProtocol.ANTHROPIC_MESSAGES,
        )
        val root = JJson.parse(body) as J.O
        assertEquals("设定", root.str("system"))
        assertEquals(512L, root.long("max_tokens"))
        assertEquals(1.0, root.num("temperature")!!, 0.0001)
        val msgs = root.arr("messages")!!.v.map { it as J.O }
        assertEquals("user", msgs.first().str("role"))
        assertEquals("user", msgs.last().str("role"))
        assertEquals("在吗\n\n补充", msgs.last().str("content"))
        assertTrue(msgs.none { it.str("role") == "system" })
    }

    @Test fun anthropicAcceptsOpenAiStyleMessages() {
        val body = LlmHttp.buildRequest(
            "claude",
            listOf("system" to "设定", "user" to "继续"),
            64, null,
            protocol = LlmProtocol.ANTHROPIC_MESSAGES,
        )
        val root = JJson.parse(body) as J.O
        val msgs = root.arr("messages")!!.v.map { it as J.O }
        assertEquals(1, msgs.size)
        assertEquals("user", msgs[0].str("role"))
    }

    @Test fun parsesResponsesOutput() {
        val body = """{"status":"completed","output":[{"type":"reasoning","content":[]},{"type":"message","content":[{"type":"output_text","text":"微澜"},{"type":"output_text","text":"回复"}]}]}"""
        val r = LlmHttp.parseContent(body, "application/json", LlmProtocol.OPENAI_RESPONSES)
        assertTrue(r.ok)
        assertEquals("微澜回复", r.text)
        val direct = LlmHttp.parseContent("""{"output_text":"直接正文"}""", "application/json", LlmProtocol.OPENAI_RESPONSES)
        assertTrue(direct.ok)
        assertEquals("直接正文", direct.text)
    }

    @Test fun parsesResponsesSse() {
        val body = "data: {\"type\":\"response.output_text.delta\",\"delta\":\"你\"}\n\n" +
            "data: {\"type\":\"response.output_text.delta\",\"delta\":\"好\"}\n\n" +
            "data: {\"type\":\"response.completed\"}\n"
        val r = LlmHttp.parseContent(body, "text/event-stream", LlmProtocol.OPENAI_RESPONSES)
        assertTrue(r.ok)
        assertEquals("你好", r.text)
    }

    @Test fun parsesAnthropicResponseAndSse() {
        val json = """{"type":"message","content":[{"type":"thinking","thinking":"..."},{"type":"text","text":"微澜"}]}"""
        val a = LlmHttp.parseContent(json, "application/json", LlmProtocol.ANTHROPIC_MESSAGES)
        assertTrue(a.ok)
        assertEquals("微澜", a.text)
        val sse = "event: content_block_delta\n" +
            "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"你好\"}}\n\n"
        val b = LlmHttp.parseContent(sse, "text/event-stream", LlmProtocol.ANTHROPIC_MESSAGES)
        assertTrue(b.ok)
        assertEquals("你好", b.text)
    }

    @Test fun protocolNormalizationDefaultsToChat() {
        assertEquals(LlmProtocol.OPENAI_CHAT, LlmProtocol.normalize(null))
        assertEquals(LlmProtocol.OPENAI_CHAT, LlmProtocol.normalize("vendor_unknown"))
        assertEquals(LlmProtocol.OPENAI_RESPONSES, LlmProtocol.normalize("openai_responses"))
        assertEquals(LlmProtocol.ANTHROPIC_MESSAGES, LlmProtocol.normalize("anthropic_messages"))
    }
}
