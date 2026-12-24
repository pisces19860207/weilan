// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 微澜（Weilan / ZG Kernel）第一方代码
// 本文件：S10-C 制卡页纯状态辅助逻辑的 JVM 单测（不依赖 Android 运行时与 SQLite）。
package com.weilan.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class CardForgeUiTest {
    @Test
    fun cycleForgeIndexWrapsBothDirections() {
        assertEquals(0, cycleForgeIndex(0, 0, 1))
        assertEquals(2, cycleForgeIndex(0, 3, -1))
        assertEquals(0, cycleForgeIndex(2, 3, 1))
        assertEquals(1, cycleForgeIndex(1, 3, 0))
    }

    @Test
    fun forgeDraftHeadlineShowsKindLoreAndWarnings() {
        val report = JJson.parse(
            """{"kind":"card","format_version":"chara-card-v3","lore_count":2,"warnings":[{"code":"x"},{"code":"y"}]}"""
        ) as J.O
        val text = forgeDraftHeadline("demo.png", report)
        assertTrue(text.contains("demo.png"))
        assertTrue(text.contains("chara-card-v3"))
        assertTrue(text.contains("世界书 2 条"))
        assertTrue(text.contains("提醒 2 条"))
    }
}