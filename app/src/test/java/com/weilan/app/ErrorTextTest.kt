// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 微澜（Weilan / ZG Kernel）第一方代码
// 本文件：错误提示映射单测（V02-FIX-01 LORE_CONFLICT 具体冲突码展示，且不回显路径/密钥）。
package com.weilan.app

import com.weilan.kernel.KernelException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ErrorTextTest {
    @Test fun loreConflictShowsSpecificGarmentReason() {
        val text = ErrorText.friendly(
            code = "VALIDATION",
            detailCode = "LORE_CONFLICT",
            detailMessage = "lore_gate rejected: garment.fly_not_open (C:\\secret\\path)",
        )
        assertTrue(text.contains("裤装前襟尚未打开"))
        assertTrue(text.contains("garment.fly_not_open"))
        assertTrue(text.contains("本次未落库"))
        assertFalse(text.contains("C:\\"))
        assertFalse(text.contains("sk-"))
    }

    @Test fun loreConflictListsMultipleCodesDistinctly() {
        val text = ErrorText.loreConflict(
            "garment.fly_not_open; relationship.tug_stage_too_low; garment.fly_not_open",
        )
        assertTrue(text.contains("裤装前襟尚未打开"))
        assertTrue(text.contains("关系阶段不足"))
        assertEquals(1, Regex("garment\\.fly_not_open").findAll(text).count())
    }

    @Test fun loreConflictFallsBackForUnknownOrMissingCode() {
        assertEquals(
            "候选与世界状态冲突：世界状态规则冲突（custom.rule）。本次未落库，可重试",
            ErrorText.loreConflict("rejected custom.rule"),
        )
        assertTrue(ErrorText.loreConflict(null).contains("候选与当前世界状态冲突"))
        assertTrue(ErrorText.loreConflict("").contains("本次未落库"))
    }

    @Test fun kernelExceptionOverloadKeepsValidationCodeAndDetailCode() {
        val e = KernelException(
            code = "VALIDATION",
            message = "输入校验失败，请检查后重试",
            detailCode = "LORE_CONFLICT",
            detailMessage = "候选与当前世界状态冲突，请重试（garment.fly_not_open）：裤装前襟尚未打开",
        )
        val text = ErrorText.friendly(e)
        assertTrue(text.contains("裤装前襟尚未打开"))
        assertTrue(text.contains("garment.fly_not_open"))
        assertFalse(text.contains("输入校验失败，请检查后重试"))
    }

    @Test fun nonLoreConflictValidationStaysGeneric() {
        assertEquals(
            "输入校验失败，请检查后重试",
            ErrorText.friendly("VALIDATION", "原始错误", "OTHER", "detail"),
        )
    }
}