// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 微澜（Weilan / ZG Kernel）第一方代码
// 本文件：Android 平台栈 HTTP(S) 传输（LlmHttp），向 OpenAI 兼容接口发送聊天补全请求。
// 口径：不静默把云端 https 降级为 http；错误只回传可读原因，不记录 API 密钥；不解析剧情语义。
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

/** Android 平台栈 HTTP(S) 传输：不引 OkHttp/Retrofit；不静默降级云端 https 到 http。 */
object LlmHttp {
    fun endpoint(apiBase: String): String {
        val base = apiBase.trim().trimEnd('/')
        return if (base.endsWith("/chat/completions")) base else "$base/chat/completions"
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

    fun parseContent(body: String, contentType: String?): ChatResult {
        return try {
            if ((contentType ?: "").contains("text/event-stream") || body.trimStart().startsWith("data:")) {
                parseSse(body)
            } else {
                val root = JJson.parse(body) as? J.O ?: return ChatResult(false, errorCode = "BAD_RESPONSE", message = "响应不是 JSON 对象")
                val choices = root.arr("choices")?.v ?: emptyList()
                val first = choices.firstOrNull() as? J.O ?: return ChatResult(false, errorCode = "BAD_RESPONSE", message = "响应缺少 choices")
                val message = first.obj("message") ?: first.obj("delta")
                val content = message?.str("content") ?: first.str("text")
                if (content == null) ChatResult(false, errorCode = "BAD_RESPONSE", message = "响应缺少回复正文")
                else ChatResult(true, text = content)
            }
        } catch (e: Exception) {
            ChatResult(false, errorCode = "BAD_RESPONSE", message = "响应解析失败：${e.message ?: "格式错误"}")
        }
    }

    fun parseSse(body: String): ChatResult {
        val out = StringBuilder()
        for (line in body.lineSequence()) {
            val t = line.trim()
            if (!t.startsWith("data:")) continue
            val payload = t.removePrefix("data:").trim()
            if (payload.isEmpty() || payload == "[DONE]") continue
            try {
                val obj = JJson.parse(payload) as? J.O ?: continue
                val choice = (obj.arr("choices")?.v?.firstOrNull() as? J.O) ?: continue
                val delta = (choice.obj("delta") ?: choice.obj("message"))
                val piece = delta?.str("content") ?: choice.str("text")
                if (piece != null) out.append(piece)
            } catch (_: Exception) {
                // 跳过无法解析的单条事件，但必须至少有一条有效增量
            }
        }
        return if (out.isEmpty()) ChatResult(false, errorCode = "BAD_RESPONSE", message = "流式响应缺少有效增量")
        else ChatResult(true, text = out.toString())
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
    ): ChatResult {
        validateBase(apiBase)?.let { return ChatResult(false, errorCode = "INVALID_API_BASE", message = it) }
        if (model.isBlank()) return ChatResult(false, errorCode = "INVALID_MODEL", message = "模型名不能为空")
        var conn: HttpURLConnection? = null
        return try {
            if (isCancelled()) return ChatResult(false, errorCode = "CANCELLED", message = "操作已取消")
            val url = URL(endpoint(apiBase))
            val opened = url.openConnection() as HttpURLConnection
            conn = opened
            opened.requestMethod = "POST"
            opened.connectTimeout = timeoutMs
            opened.readTimeout = timeoutMs
            opened.doOutput = true
            opened.setRequestProperty("Content-Type", "application/json")
            opened.setRequestProperty("Accept", if (stream) "text/event-stream" else "application/json")
            if (!apiKey.isNullOrBlank()) opened.setRequestProperty("Authorization", "Bearer $apiKey")
            val payload = buildRequest(model, messages, maxTokens, temperature, stream).toByteArray(Charsets.UTF_8)
            opened.setFixedLengthStreamingMode(payload.size)
            opened.outputStream.use { it.write(payload) }
            val status = opened.responseCode
            val stream = if (status in 200..299) opened.inputStream else opened.errorStream
            val body = stream?.use { input ->
                val reader = BufferedReader(InputStreamReader(input, Charsets.UTF_8))
                reader.readText()
            } ?: ""
            when {
                status == 401 || status == 403 -> ChatResult(false, errorCode = "AUTH_FAILED", message = "认证失败（HTTP $status），请检查密钥与权限")
                status == 429 -> ChatResult(false, errorCode = "RATE_LIMITED", message = "请求过于频繁（HTTP 429），请稍后重试", retryable = true)
                status in 500..599 -> ChatResult(false, errorCode = "SERVER_ERROR", message = "模型服务暂时不可用（HTTP $status）", retryable = true)
                status !in 200..299 -> ChatResult(false, errorCode = "HTTP_ERROR", message = "请求失败（HTTP $status）")
                else -> parseContent(body, opened.contentType)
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
}
