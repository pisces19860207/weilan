// 微澜（Weilan / ZG Kernel）第一方代码
package com.weilan.kernel

/** 手写 JNI 薄桥：只做字符串/JSON 转发；业务裁决全部在 Rust 内核。 */
object NativeBridge {
    init {
        System.loadLibrary("world_ffi")
    }

    @JvmStatic
    external fun nativeCall(rootDir: String, method: String, requestJson: String): String

    @JvmStatic
    external fun nativeVersion(): String
}

class KernelException(val code: String, message: String, val detailCode: String? = null) : Exception(message)

/** Kotlin 侧唯一内核入口；UI 不直连 SQLite，不保存第二份世界状态。 */
class KernelClient(private val rootDir: String) {
    fun call(method: String, request: com.weilan.app.J.O): com.weilan.app.J {
        val raw = NativeBridge.nativeCall(rootDir, method, request.json())
        val resp = com.weilan.app.JJson.parse(raw)
        val obj = resp as? com.weilan.app.J.O ?: throw KernelException("IO", "内核返回格式异常")
        if (obj.bool("ok") == true) return obj["data"] ?: com.weilan.app.J.Null
        val err = obj.obj("error")
        throw KernelException(
            err?.str("code") ?: "IO",
            err?.str("message") ?: "内核调用失败",
            err?.str("detail_message")?.takeIf { it.isNotBlank() } ?: err?.str("detail_code")
        )
    }

    fun version(): String = NativeBridge.nativeVersion()
}