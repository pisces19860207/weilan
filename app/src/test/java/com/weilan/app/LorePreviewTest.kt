// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 微澜（Weilan / ZG Kernel）第一方代码
// 本文件：世界书列表预览裁剪（lorePreview）的 JVM 单测——大正文只取前缀，换行折叠为空格，不改原文。
package com.weilan.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LorePreviewTest {
    @Test fun collapsesNewlinesAndTabsIntoSingleLine() {
        assertEquals("第一行 第二行 第三行", lorePreview("第一行\n第二行\r\n\t第三行"))
    }

    @Test fun truncatesHugeContentWithoutScanningWholeString() {
        val huge = "开篇" + "啊".repeat(2_000_000)
        val preview = lorePreview(huge, 80)
        assertTrue(preview.startsWith("开篇"))
        assertTrue(preview.length <= 82)
        assertFalse(preview.contains("\n"))
    }

    @Test fun emptyContentStaysEmpty() {
        assertEquals("", lorePreview(""))
    }
}