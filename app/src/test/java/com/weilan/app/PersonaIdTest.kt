// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 本文件：新建人物 persona_id「留空自动生成」的 JVM 单测，不依赖 Android 运行时。
package com.weilan.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class PersonaIdTest {
    @Test fun blankIdGeneratesNonEmptyId() {
        val id = resolvePersonaId("   ", 1_766_000_000_000L)
        assertTrue(id.isNotEmpty())
        assertTrue(id.startsWith("p_"))
    }

    @Test fun providedIdIsTrimmedAndKept() {
        assertEquals("tester-01", resolvePersonaId("  tester-01 ", 1_766_000_000_000L))
    }

    @Test fun generatedIdsDifferAcrossMillis() {
        assertNotEquals(
            resolvePersonaId("", 1_766_000_000_000L),
            resolvePersonaId("", 1_766_000_000_001L),
        )
    }
}