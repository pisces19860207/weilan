// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 微澜（Weilan / ZG Kernel）第一方代码
// 本文件：Android 平台栈 HTTP(S) 传输（LlmHttp），按连接协议向模型接口发送请求。
// 口径：默认走 OpenAI 兼容 Chat Completions（覆盖最广）；可选 OpenAI Responses 与 Anthropic Messages 原生协议。
//      不静默把云端 https 降级为 http；错误只回传可读原因，不记录 API 密钥；不解析剧情语义。
// 依赖边界：仅使用 JDK HttpURLConnection，不引入 OkHttp/Retrofit。
package com.weilan.app

import java.io.BufferedReader
import java.io.IOException
import java.io.InputStreamReader
import java.net.HttpURLConnection
import java.net.URL

data class ChatResult(
    val ok: Boolean,
    val text: String = "",
    val errorCode: String = "",
    val message: String = "",
    val retryable: Boolean = false,
)

/** 连接协议口径：连接档案里以 `protocol` 字段保存（缺省 = OpenAI Chat Completions）。 */
object LlmProtocol {
    const val OPENAI_CHAT = "openai_chat"
    const val OPENAI_RESPONSES = "openai_responses"
    const val ANTHROPIC_MESSAGES = "anthropic_messages"

    val all: List<String> = listOf(OPENAI_CHAT, OPENAI_RESPONSES, ANTHROPIC_MESSAGES)

    fun normalize(raw: String?): String = when (raw?.trim()?.lowercase()) {
        OPENAI_RESPONSES, "responses" -> OPENAI_RESPONSES
        ANTHROPIC_MESSAGES, "anthropic", "messages" -> ANTHROPIC_MESSAGES
        else -> OPENAI_CHAT
    }

    fun label(protocol: String?): String = when (normalize(protocol)) {
        OPENAI_RESPONSES -> "OpenAI Responses"
        ANTHROPIC_MESSAGES -> "Anthropic Messages"
        else -> "OpenAI Chat Completions"
    }
}

/** Android 平台栈 HTTP(S) 传输：不引 OkHttp/Retrofit；不静默降级云端 https 到 http。 */
object LlmHttp {
    fun endpoint(apiBase: String, protocol: String = LlmProtocol.OPENAI_CHAT): String {
        val base = defaultVersionedBase(apiBase.trim().trimEnd('/'))
        return when (LlmProtocol.normalize(protocol)) {
            LlmProtocol.OPENAI_RESPONSES -> when {
                base.endsWith("/responses") -> base
                base.endsWith("/chat/completions") -> base.removeSuffix("/chat/completions") + "/responses"
                else -> "$base/responses"
            }
            LlmProtocol.ANTHROPIC_MESSAGES -> when {
                base.endsWith("/messages") -> base
                base.endsWith("/chat/completions") -> base.removeSuffix("/chat/completions") + "/messages"
                else -> "$base/messages"
            }
            else -> if (base.endsWith("/chat/completions")) base else "$base/chat/completions"
        }
    }

    /** 官方根地址常漏写 `/v1`，仅对 OpenAI / Anthropic 官方域名补齐，避免 404 而不是改写出错。 */
    private fun defaultVersionedBase(base: String): String {
        for (host in listOf("https://api.openai.com", "https://api.anthropic.com")) {
            if (base == host) return "$host/v1"
            if (base.startsWith("$host/")) {
                val rest = base.removePrefix(host)
                if (rest == "/v1" || rest.startsWith("/v1/")) return base
                return host + "/v1" + rest
            }
        }
        return base
    }

    fun validateBase(apiBase: String): String? {
        val v = apiBase.trim()
        if (v.isEmpty()) return "API 地址不能为空"
        return try {
            val url = URL(endpoint(v))
            val scheme = url.protocol.lowercase()
            when {
                scheme == "https" -> null
                scheme == "http" -> {
                    val host = url.host.lowercase()
                    val local = host == "localhost" || host == "127.0.0.1" || host == "::1" || host == "10.0.2.2"
                    if (local) null else "云端地址必须使用 https://（仅本地回环允许 http://）"
                }
                else -> "仅支持 https:// 或本地 http://"
            }
        } catch (_: Exception) {
            "API 地址格式非法"
        }
    }

    fun buildRequest(
        model: String,
        messages: List<Pair<String, String>>,
        maxTokens: Int,
        temperature: Double?,
        stream: Boolean = false,
        protocol: String = LlmProtocol.OPENAI_CHAT,
    ): String = when (LlmProtocol.normalize(protocol)) {
        LlmProtocol.OPENAI_RESPONSES -> buildResponsesRequest(model, messages, maxTokens, temperature, stream)
        LlmProtocol.ANTHROPIC_MESSAGES -> buildAnthropicRequest(model, messages, maxTokens, temperature, stream)
        else -> buildChatRequest(model, messages, maxTokens, temperature, stream)
    }

    private fun buildChatRequest(
        model: String,
        messages: List<Pair<String, String>>,
        maxTokens: Int,
        temperature: Double?,
        stream: Boolean,
    ): String {
        val msgArray = jArr(messages.map { (role, content) ->
            jObj("role" to jStr(role), "content" to jStr(content))
        })
        val fields = linkedMapOf<String, J>(
            "model" to jStr(model),
            "messages" to msgArray,
            "max_tokens" to jInt(maxTokens),
            "stream" to jBool(stream),
        )
        if (temperature != null) fields["temperature"] = J.N(temperature)
        return J.O(fields).json()
    }

    /** OpenAI Responses API（`POST /v1/responses`，新集成推荐路径）：system → instructions，其余 → input。 */
    private fun buildResponsesRequest(
        model: String,
        messages: List<Pair<String, String>>,
        maxTokens: Int,
        temperature: Double?,
        stream: Boolean,
    ): String {
        val system = messages.filter { it.first == "system" }.joinToString("\n\n") { it.second }
        val input = messages.filter { it.first != "system" }.map { (role, content) ->
            val r = when (role) { "assistant" -> "assistant"; else -> "user" }
            jObj("role" to jStr(r), "content" to jStr(content))
        }
        val fields = linkedMapOf<String, J>(
            "model" to jStr(model),
            "input" to J.A(input),
            "max_output_tokens" to jInt(maxTokens),
            "stream" to jBool(stream),
        )
        if (system.isNotBlank()) fields["instructions"] = jStr(system)
        if (temperature != null) fields["temperature"] = J.N(temperature)
        return J.O(fields).json()
    }

    /** Anthropic Messages API（`POST /v1/messages`）：顶层 system，messages 只含 user/assistant 且角色交替。 */
    private fun buildAnthropicRequest(
        model: String,
        messages: List<Pair<String, String>>,
        maxTokens: Int,
        temperature: Double?,
        stream: Boolean,
    ): String {
        val system = messages.filter { it.first == "system" }.joinToString("\n\n") { it.second }
        val turns = ArrayList<Pair<String, String>>()
        for ((role, content) in messages) {
            if (role == "system") continue
            val r = if (role == "assistant") "assistant" else "user"
            val last = turns.lastOrNull()
            if (last != null && last.first == r) {
                turns[turns.size - 1] = r to (last.second + "\n\n" + content)
            } else {
                turns.add(r to content)
            }
        }
        // Anthropic 要求第一条消息是 user：历史以角色发言开头时补一条极短的引导，不改原意。
        if (turns.isEmpty() || turns.first().first != "user") {
            turns.add(0, "user" to "（故事开始）")
        }
        val msgArray = jArr(turns.map { (role, content) ->
            jObj("role" to jStr(role), "content" to jStr(content))
        })
        val fields = linkedMapOf<String, J>(
            "model" to jStr(model),
            "messages" to msgArray,
            "max_tokens" to jInt(maxTokens),
            "stream" to jBool(stream),
        )
        if (system.isNotBlank()) fields["system"] = jStr(system)
        if (temperature != null) fields["temperature"] = J.N(temperature.coerceIn(0.0, 1.0))
        return J.O(fields).json()
    }

    fun parseContent(
        body: String,
        contentType: String?,
        protocol: String = LlmProtocol.OPENAI_CHAT,
    ): ChatResult {
        val p = LlmProtocol.normalize(protocol)
        return try {
            if ((contentType ?: "").contains("text/event-stream") || body.trimStart().startsWith("data:")) {
                parseSse(body, p)
            } else {
                val root = JJson.parse(body) as? J.O ?: return ChatResult(false, errorCode = "BAD_RESPONSE", message = "响应不是 JSON 对象")
                when (p) {
                    LlmProtocol.OPENAI_RESPONSES -> parseResponsesObject(root)
                    LlmProtocol.ANTHROPIC_MESSAGES -> parseAnthropicObject(root)
                    else -> parseChatObject(root)
                }
            }
        } catch (e: Exception) {
            ChatResult(false, errorCode = "BAD_RESPONSE", message = "响应解析失败：${e.message ?: "格式错误"}")
        }
    }

    private fun parseChatObject(root: J.O): ChatResult {
        val choices = root.arr("choices")?.v ?: emptyList()
        val first = choices.firstOrNull() as? J.O ?: return ChatResult(false, errorCode = "BAD_RESPONSE", message = "响应缺少 choices")
        val message = first.obj("message") ?: first.obj("delta")
        val content = message?.str("content") ?: first.str("text")
        return if (content == null) ChatResult(false, errorCode = "BAD_RESPONSE", message = "响应缺少回复正文")
        else ChatResult(true, text = content)
    }

    private fun parseResponsesObject(root: J.O): ChatResult {
        root.str("output_text")?.takeIf { it.isNotBlank() }?.let { return ChatResult(true, text = it) }
        val text = extractResponsesText(root)
        if (text.isNotBlank()) return ChatResult(true, text = text)
        root.obj("error")?.str("message")?.let {
            return ChatResult(false, errorCode = "BAD_RESPONSE", message = "响应错误：$it")
        }
        val status = root.str("status").orEmpty()
        return ChatResult(false, errorCode = "BAD_RESPONSE", message = "响应缺少 output_text" + if (status.isNotBlank()) "（status=$status）" else "")
    }

    private fun extractResponsesText(root: J.O): String {
        val out = StringBuilder()
        val output = root.arr("output")?.v ?: return ""
        for (item in output) {
            val obj = item as? J.O ?: continue
            val content = obj.arr("content")?.v
            if (content != null) {
                for (part in content) {
                    val c = part as? J.O ?: continue
                    val type = c.str("type")
                    if (type == null || type == "output_text" || type == "text") {
                        c.str("text")?.let { out.append(it) }
                    }
                }
            } else if (obj.str("type") == "output_text") {
                obj.str("text")?.let { out.append(it) }
            }
        }
        return out.toString()
    }

    private fun parseAnthropicObject(root: J.O): ChatResult {
        if (root.str("type") == "error") {
            val msg = root.obj("error")?.str("message") ?: "未知错误"
            return ChatResult(false, errorCode = "BAD_RESPONSE", message = "响应错误：$msg")
        }
        val content = root.arr("content")?.v ?: return ChatResult(false, errorCode = "BAD_RESPONSE", message = "响应缺少 content")
        val out = StringBuilder()
        for (part in content) {
            val c = part as? J.O ?: continue
            if ((c.str("type") ?: "text") == "text") c.str("text")?.let { out.append(it) }
        }
        return if (out.isEmpty()) ChatResult(false, errorCode = "BAD_RESPONSE", message = "响应缺少回复正文")
        else ChatResult(true, text = out.toString())
    }

    fun parseSse(body: String, protocol: String = LlmProtocol.OPENAI_CHAT): ChatResult {
        val p = LlmProtocol.normalize(protocol)
        val out = StringBuilder()
        var errorMessage: String? = null
        for (line in body.lineSequence()) {
            val t = line.trim()
            if (!t.startsWith("data:")) continue
            val payload = t.removePrefix("data:").trim()
            if (payload.isEmpty() || payload == "[DONE]") continue
            try {
                val obj = JJson.parse(payload) as? J.O ?: continue
                when (p) {
                    LlmProtocol.OPENAI_RESPONSES -> when (val type = obj.str("type")) {
                        "response.output_text.delta" -> obj.str("delta")?.let { out.append(it) }
                        "response.completed", "response.incomplete" -> {
                            if (out.isEmpty()) obj.obj("response")?.let { out.append(extractResponsesText(it)) }
                        }
                        "response.failed", "error" -> {
                            errorMessage = obj.obj("response")?.obj("error")?.str("message")
                                ?: obj.obj("error")?.str("message") ?: errorMessage
                        }
                        else -> {
                            // 个别兼容网关会用 chat 式 delta 事件；仅在未命中 Responses 事件时兜底。
                            if (type == null) appendOpenAiDelta(obj, out)
                        }
                    }
                    LlmProtocol.ANTHROPIC_MESSAGES -> when (obj.str("type")) {
                        "content_block_delta" -> {
                            val delta = obj.obj("delta")
                            if (delta == null || delta.str("type") == null || delta.str("type") == "text_delta") {
                                delta?.str("text")?.let { out.append(it) }
                            }
                        }
                        "message_start" -> if (out.isEmpty()) {
                            obj.obj("message")?.let { out.append(anthropicText(it)) }
                        }
                        "error" -> {
                            errorMessage = obj.obj("error")?.str("message") ?: errorMessage
                        }
                        else -> Unit
                    }
                    else -> appendOpenAiDelta(obj, out)
                }
            } catch (_: Exception) {
                // 跳过无法解析的单条事件，但必须至少有一条有效增量
            }
        }
        if (out.isNotEmpty()) return ChatResult(true, text = out.toString())
        if (errorMessage != null) return ChatResult(false, errorCode = "BAD_RESPONSE", message = "流式响应错误：$errorMessage")
        return ChatResult(false, errorCode = "BAD_RESPONSE", message = "流式响应缺少有效增量")
    }

    private fun appendOpenAiDelta(obj: J.O, out: StringBuilder) {
        val choice = (obj.arr("choices")?.v?.firstOrNull() as? J.O) ?: return
        val delta = (choice.obj("delta") ?: choice.obj("message"))
        val piece = delta?.str("content") ?: choice.str("text")
        if (piece != null) out.append(piece)
    }

    private fun anthropicText(root: J.O): String {
        val content = root.arr("content")?.v ?: return ""
        val sb = StringBuilder()
        for (part in content) {
            val c = part as? J.O ?: continue
            if ((c.str("type") ?: "text") == "text") c.str("text")?.let { sb.append(it) }
        }
        return sb.toString()
    }

    fun postChat(
        apiBase: String,
        apiKey: String?,
        model: String,
        messages: List<Pair<String, String>>,
        maxTokens: Int = 1024,
        temperature: Double? = null,
        timeoutMs: Int = 60_000,
        stream: Boolean = false,
        isCancelled: () -> Boolean = { false },
        protocol: String = LlmProtocol.OPENAI_CHAT,
    ): ChatResult {
        validateBase(apiBase)?.let { return ChatResult(false, errorCode = "INVALID_API_BASE", message = it) }
        if (model.isBlank()) return ChatResult(false, errorCode = "INVALID_MODEL", message = "模型名不能为空")
        val proto = LlmProtocol.normalize(protocol)
        var conn: HttpURLConnection? = null
        return try {
            if (isCancelled()) return ChatResult(false, errorCode = "CANCELLED", message = "操作已取消")
            val url = URL(endpoint(apiBase, proto))
            val opened = url.openConnection() as HttpURLConnection
            conn = opened
            opened.requestMethod = "POST"
            opened.connectTimeout = timeoutMs
            opened.readTimeout = timeoutMs
            opened.doOutput = true
            opened.setRequestProperty("Content-Type", "application/json")
            opened.setRequestProperty("Accept", if (stream) "text/event-stream" else "application/json")
            if (!apiKey.isNullOrBlank()) {
                if (proto == LlmProtocol.ANTHROPIC_MESSAGES) {
                    opened.setRequestProperty("x-api-key", apiKey)
                    opened.setRequestProperty("anthropic-version", ANTHROPIC_VERSION)
                } else {
                    opened.setRequestProperty("Authorization", "Bearer $apiKey")
                }
            }
            val payload = buildRequest(model, messages, maxTokens, temperature, stream, proto).toByteArray(Charsets.UTF_8)
            opened.setFixedLengthStreamingMode(payload.size)
            opened.outputStream.use { it.write(payload) }
            val status = opened.responseCode
            val bodyStream = if (status in 200..299) opened.inputStream else opened.errorStream
            val body = bodyStream?.use { input ->
                val reader = BufferedReader(InputStreamReader(input, Charsets.UTF_8))
                reader.readText()
            } ?: ""
            when {
                status == 401 || status == 403 -> ChatResult(false, errorCode = "AUTH_FAILED", message = "认证失败（HTTP $status），请检查密钥与权限")
                status == 429 -> ChatResult(false, errorCode = "RATE_LIMITED", message = "请求过于频繁（HTTP 429），请稍后重试", retryable = true)
                status in 500..599 -> ChatResult(false, errorCode = "SERVER_ERROR", message = "模型服务暂时不可用（HTTP $status）", retryable = true)
                status !in 200..299 -> ChatResult(false, errorCode = "HTTP_ERROR", message = "请求失败（HTTP $status）")
                else -> parseContent(body, opened.contentType, proto)
            }
        } catch (e: java.net.SocketTimeoutException) {
            ChatResult(false, errorCode = "TIMEOUT", message = "请求超时，请检查网络后重试", retryable = true)
        } catch (e: javax.net.ssl.SSLException) {
            ChatResult(false, errorCode = "TLS_ERROR", message = "安全连接失败，请检查证书与网络", retryable = true)
        } catch (e: IOException) {
            ChatResult(false, errorCode = "NETWORK_ERROR", message = "网络不可用或连接失败，请检查网络后重试", retryable = true)
        } catch (e: Exception) {
            ChatResult(false, errorCode = "REQUEST_ERROR", message = e.message ?: "请求失败")
        } finally {
            conn?.disconnect()
        }
    }

    private const val ANTHROPIC_VERSION = "2023-06-01"
}