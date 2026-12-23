// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 微澜（Weilan / ZG Kernel）第一方代码
// 本文件：世界书「书 → 展示分组 → 条目」懒加载、缓存与展示分组编辑的标准单测。
package com.weilan.app

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class LoreGroupingLazyTest {
    private fun entry(id: String, group: String? = null, enabled: Boolean = true, title: String = id): J.O = jObj(
        "id" to jStr(id),
        "title" to jStr(title),
        "keys" to J.A(listOf(jStr("潮汐"))),
        "content" to jStr("正文 $id"),
        "conditions" to jObj("enabled" to jBool(enabled)),
    ).let { base ->
        if (group == null) base else J.O(LinkedHashMap(base.v).apply { put("group", jStr(group)) })
    }

    private fun book(entries: List<J.O>): J.O = jObj(
        "card_id" to jStr("card-1"),
        "lore_id" to jStr("lore-1"),
        "name" to jStr("千条测试书"),
        "scope" to jStr("world"),
        "entries" to J.A(entries),
    )

    private fun libraryScreensSource(): String {
        val candidates = listOf(
            File("src/main/java/com/weilan/app/LibraryScreens.kt"),
            File("app/src/main/java/com/weilan/app/LibraryScreens.kt"),
        )
        return (candidates.firstOrNull { it.isFile } ?: error("找不到 LibraryScreens.kt")).readText()
    }

    @Test fun buildBookUiGroupsUngroupedAndCountsEnabled() {
        val ui = buildLoreBookUi(
            book(
                listOf(
                    entry("a", "场景"),
                    entry("b", null, enabled = false),
                    entry("c", "场景", enabled = false),
                    entry("d", "  ", enabled = true),
                    entry("e", "人物"),
                ),
            ),
        )
        assertEquals(5, ui.entries.size)
        assertEquals(3, ui.enabledCount)
        assertEquals("千条测试书", ui.displayName)
        assertEquals(listOf("场景", "未分组", "人物"), ui.groups.map { it.label })
        assertEquals(2, ui.groups[0].entries.size)
        assertEquals(1, ui.groups[0].enabledCount)
        assertEquals(2, ui.groups[1].entries.size)
        assertEquals(1, ui.groups[1].enabledCount)
    }

    @Test fun bookCacheReusesUntilBookContentChanges() {
        val cache = LoreBookUiCache()
        val original = book((1..30).map { entry("e$it", if (it % 2 == 0) "偶数组" else null) })
        val equalCopy = book((1..30).map { entry("e$it", if (it % 2 == 0) "偶数组" else null) })
        val first = cache.get("c|l", original)
        val second = cache.get("c|l", equalCopy)
        assertSame("书内容未变时应复用缓存，不因重组重算", first, second)
        val changed = book((1..30).map { entry("e$it", if (it % 2 == 0) "改过的组" else null) })
        val third = cache.get("c|l", changed)
        assertFalse(first === third)
        assertEquals("未分组", third.groups[0].label)
        assertEquals("改过的组", third.groups[1].label)
    }

    @Test fun groupFilterCacheDependsOnEntryListAndQuery() {
        val cache = LoreGroupFilterCache()
        val entries = listOf(entry("tide", "甲", title = "潮汐规则"), entry("moon", "甲", title = "月相"))
        val first = cache.filter("c|l|甲", entries, "规则")
        assertEquals(listOf("tide"), first.map { it.str("id") })
        val again = cache.filter("c|l|甲", entries, " 规则 ")
        assertSame("同条目列表与同搜索词应复用过滤结果", first, again)
        val other = cache.filter("c|l|甲", entries, "月相")
        assertEquals(listOf("moon"), other.map { it.str("id") })
        val changedEntries = entries + entry("new", "甲", title = "规则二")
        val changed = cache.filter("c|l|甲", changedEntries, "规则")
        assertEquals(listOf("tide", "new"), changed.map { it.str("id") })
    }

    @Test fun thousandEntriesWithGroupsStayLazyFriendly() {
        val ui = buildLoreBookUi(
            book((1..1000).map { i -> entry("e$i", if (i % 10 == 0) null else "组${i % 25}") }),
        )
        assertEquals(1000, ui.entries.size)
        assertEquals(26, ui.groups.size)
        assertTrue(ui.groups.any { it.label == "未分组" && it.entries.size == 100 })
    }

    @Test fun draftEditsDisplayGroupSeparatelyAndValidatesBeforeSave() {
        val source = entry("e1", "旧分组").let { base ->
            J.O(
                LinkedHashMap(base.v).apply {
                    put("inclusion_group", jStr("运行互斥组"))
                    put("conditions", jObj("enabled" to jBool(true), "constant" to jBool(false)))
                },
            )
        }
        val draft = LoreEntryDraft(source)
        assertFalse(draft.isDirty())
        draft.keysText = ""
        draft.aliasesText = ""
        assertNotNull("启用且非常驻且无关键词应校验失败", draft.validate())
        draft.group = "新分组"
        assertTrue(draft.isDirty())
        draft.constant = true
        assertNull(draft.validate())
        val patch = draft.buildPatch()
        assertEquals("新分组", patch.str("group"))
        assertEquals("运行互斥组", patch.str("inclusion_group"))
        assertEquals(true, patch.bool("constant"))
    }

    @Test fun lorebookTabUsesLazyColumnWithStableKeysAndPageTwenty() {
        val source = libraryScreensSource()
        assertTrue(source.contains("private const val LORE_ENTRY_PAGE = 20"))
        assertTrue(source.contains("LazyColumn("))
        val start = source.indexOf("private fun LorebookTab(")
        val end = source.indexOf("private fun LoreEntryEditor(")
        assertTrue(start >= 0 && end > start)
        val tab = source.substring(start, end)
        assertFalse("世界书页签不得再嵌套 verticalScroll", tab.contains("verticalScroll"))
        assertTrue(tab.contains("key = { _, entry -> \"\$bookKey|\${group.id}|\${entry.str(\"id\") ?: \"\"}\" }"))
        assertTrue(tab.contains("item(key = \"book|\$bookKey\")"))
        assertTrue(tab.contains("item(key = \"group|\$bookKey|\${group.id}\")"))
        assertTrue(tab.contains("item(key = \"more|\$bookKey|\${group.id}\")"))
        // 书收起/分组收起时提前返回：不会生成后续分组或条目 item。
        assertTrue(tab.contains("if (!open) return@forEach"))
        assertTrue(tab.contains("if (!groupOpen) return@forEach"))
        // 自动保存必须在真正成功后才执行 action，失败时保留编辑并报错。
        assertTrue(tab.contains("onResult = { failure ->"))
        assertTrue(tab.contains("if (failure != null)"))
        assertTrue(tab.contains("保存失败：\$failure"))
        assertTrue(source.contains("\"group\" to jStr(group.trim())"))
        assertTrue(source.contains("\"inclusion_group\" to jStr(inclusionGroup.trim())"))
    }
}