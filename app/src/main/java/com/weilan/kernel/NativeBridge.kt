// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 微澜（Weilan / ZG Kernel）第一方代码
// 本文件：手写 JNI 薄桥（NativeBridge）与 Kotlin 侧唯一内核入口（KernelClient）。
// 口径：只做 JSON 字符串转发与错误解包；所有世界状态、世界书裁决、存档与校验都在 Rust 微澜内核。
// 依赖边界：加载 world_ffi 动态库；UI 不直连 SQLite，也不保存第二份世界状态。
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

class KernelException(
    val code: String,
    message: String,
    val detailCode: String? = null,
    val detailMessage: String? = null,
) : Exception(message)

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
            err?.str("detail_code")?.takeIf { it.isNotBlank() },
            err?.str("detail_message")?.takeIf { it.isNotBlank() },
        )
    }

    fun version(): String = NativeBridge.nativeVersion()
}
