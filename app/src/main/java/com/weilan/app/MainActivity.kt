// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 微澜（Weilan / ZG Kernel）第一方代码
// 本文件：Android 启动入口——创建 WeilanState（唯一事实权威在 Rust 内核），并挂载「日光纸」主题。
// 说明：页面实现按职责拆在同包文件里；改 UI 前先看 docs/UIUX设计稿-v2-日光纸.md 与 docs/代码结构.md。
package com.weilan.app

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import com.weilan.kernel.KernelClient
import java.io.File

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // 数据目录固定放在应用私有目录；SQLite 由 Rust 内核与 Android 系统 SQLite 薄桥共同维护。
        val root = File(filesDir, "weilan-data").absolutePath
        val state = WeilanState(KernelClient(root), AndroidSecretStore(applicationContext))
        setContent {
            WeilanTheme {
                WeilanApp(state)
            }
        }
    }
}
