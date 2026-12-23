// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 微澜（Weilan / ZG Kernel）第一方代码
// 本文件：世界书编辑页只读兼容项（regex_keys/position/depth）无假开关的源级守卫单测。
package com.weilan.app

import java.io.File
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LoreEditorPolicyTest {
    private fun libraryScreensSource(): String {
        val candidates = listOf(
            File("src/main/java/com/weilan/app/LibraryScreens.kt"),
            File("app/src/main/java/com/weilan/app/LibraryScreens.kt"),
        )
        val file = candidates.firstOrNull { it.isFile }
            ?: error("找不到 LibraryScreens.kt，候选路径：${candidates.joinToString()}")
        return file.readText()
    }

    @Test fun noEditableRegexKeysSwitchOrLegacyPositionInputs() {
        val source = libraryScreensSource()
        // v1 不支持 regex_keys：不得再出现可切换的 regexKeys 状态或开关。
        assertFalse(source.contains("var regexKeys"))
        assertFalse(source.contains("regexKeys = !regexKeys"))
        assertFalse(source.contains("WeilanField(legacyPosition"))
        assertFalse(source.contains("WeilanField(legacyDepth"))
        // 兼容项只能以只读提示出现，且明确标注 v1 不生效/不支持。
        assertTrue(source.contains("插入位置："))
        assertTrue(source.contains("v1 不生效，兼容保留"))
        assertTrue(source.contains("正则关键词："))
        assertTrue(source.contains("v1 不支持（兼容保留）"))
        // 假文案回归：不得再写「次级词 · 逻辑 · 扫描深度」，aliases 应显示为「别名」。
        assertFalse(source.contains("次级词 · 逻辑 · 扫描深度"))
        assertTrue(source.contains("别名（逗号分隔）"))
    }
}