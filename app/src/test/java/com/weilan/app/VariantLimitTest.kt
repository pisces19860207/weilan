// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 本文件：候选硬上限（单草稿最多 5 个）的 JVM 单测，不依赖 Android 运行时。
package com.weilan.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class VariantLimitTest {
    private fun variant(id: String): J.O = jObj("variant_id" to jStr(id))

    @Test fun refusesSixthVariant() {
        assertTrue(canGenerateVariant(0))
        assertTrue(canGenerateVariant(4))
        assertFalse(canGenerateVariant(5))
        assertFalse(canGenerateVariant(6))
    }

    @Test fun appendNeverExceedsFive() {
        var list = emptyList<J.O>()
        for (i in 0 until 5) {
            list = appendVariantWithinLimit(list, variant("v$i"))
        }
        assertEquals(5, list.size)
        val sixth = appendVariantWithinLimit(list, variant("v5"))
        assertEquals(5, sixth.size)
        assertEquals("v0", sixth[0].str("variant_id"))
        assertEquals("v4", sixth[4].str("variant_id"))
    }

    @Test fun restoreCapsLegacyOverflow() {
        val restored = (0 until 9).map { variant("v$it") }
        assertEquals(5, restoreVariantsWithinLimit(restored).size)
        assertEquals(MAX_VARIANTS_PER_DRAFT, 5)
    }
}