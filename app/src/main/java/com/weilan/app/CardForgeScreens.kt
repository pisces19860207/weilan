// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 微澜（Weilan / ZG Kernel）第一方代码
// 本文件：S10-C 制卡功能页——五族卡交换草稿、网络平台世界书导出、世界书条目编辑与提示词模板编辑的 Compose 入口。
// 口径：解析、校验、导出与落库全部经 NativeBridge 走 Rust 内核；UI 只展示内核结果与草稿，不直连 SQLite、不保存第二份权威状态。
package com.weilan.app

import android.net.Uri
import android.util.Base64
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

internal fun cycleForgeIndex(index: Int, size: Int, delta: Int): Int {
    if (size <= 0) return 0
    return ((index + delta) % size + size) % size
}

internal fun forgeDraftHeadline(filename: String, report: J.O): String {
    val warningCount = (report["warnings"] as? J.A)?.v?.size ?: 0
    return "文件：$filename · 类型：${report.str("kind") ?: "未知"} / ${report.str("format_version") ?: "-"}" +
        " · 世界书 ${report.long("lore_count") ?: 0} 条 · 提醒 $warningCount 条"
}

@Composable
internal fun CardForgeTab(
    state: WeilanState,
    header: @Composable () -> Unit,
    footer: @Composable () -> Unit,
    onRegisterLeaveGuard: (LoreLeaveGuard?) -> Unit,
) {
    var subTab by remember { mutableStateOf("exchange") }
    var loreGuard by remember { mutableStateOf<LoreLeaveGuard?>(null) }
    val latestGuard = rememberUpdatedState(loreGuard)
    val latestSubTab = rememberUpdatedState(subTab)

    DisposableEffect(Unit) {
        onRegisterLeaveGuard(LoreLeaveGuard { action ->
            if (latestSubTab.value == "books") {
                val guard = latestGuard.value
                if (guard != null) guard.run(action) else action()
            } else {
                action()
            }
        })
        onDispose { onRegisterLeaveGuard(null) }
    }

    val switchSubTab: (String) -> Unit = { target ->
        if (target != subTab) {
            if (subTab == "books" && loreGuard != null) {
                loreGuard!!.run { subTab = target }
            } else {
                subTab = target
            }
        }
    }

    when (subTab) {
        "books" -> {
            // 直接把现有世界书页签的 LazyColumn 搬进制卡页，不复制第二套条目编辑逻辑。
            LorebookTab(
                state = state,
                header = {
                    header()
                    ForgeSubTabs(subTab, switchSubTab)
                },
                footer = footer,
                onRegisterLeaveGuard = { loreGuard = it },
            )
        }
        "prompt" -> {
            Column(
                Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 14.dp),
            ) {
                header()
                ForgeSubTabs(subTab, switchSubTab)
                Notice("提示词模板与「提示词」页签共用同一份 Prompt 数据与保存路径。", tone = "teal")
                Spacer(Modifier.height(8.dp))
                PromptTab(state)
                footer()
            }
        }
        else -> {
            Column(
                Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 14.dp),
            ) {
                header()
                ForgeSubTabs(subTab, switchSubTab)
                ForgeExchangePanel(state)
                footer()
            }
        }
    }
}

@Composable
private fun ForgeSubTabs(selected: String, onSelect: (String) -> Unit) {
    Spacer(Modifier.height(2.dp))
    SegmentedTabs(
        listOf(
            "exchange" to "制卡交换",
            "books" to "世界书条目",
            "prompt" to "提示词模板",
        ),
        selected,
        onSelect,
    )
    Spacer(Modifier.height(8.dp))
}

@Composable
private fun ForgeExchangePanel(state: WeilanState) {
    val ctx = LocalContext.current
    val importPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri != null) {
            val bytes = runCatching {
                ctx.contentResolver.openInputStream(uri)?.use { it.readBytes() }
            }.getOrNull()
            if (bytes != null) state.inspectForgeBytes(bytes, uri.lastPathSegment ?: "import")
        }
    }
    val configuratorPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri != null) {
            val bytes = runCatching {
                ctx.contentResolver.openInputStream(uri)?.use { it.readBytes() }
            }.getOrNull()
            if (bytes != null) {
                state.inspectForgeWebConfigurator(bytes, uri.lastPathSegment ?: "configurator.html")
            }
        }
    }
    val savePicker = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("*/*")) { uri: Uri? ->
        if (uri != null) {
            val payload = if (state.forgeExportBase64) {
                runCatching { Base64.decode(state.forgeExportContent, Base64.NO_WRAP) }.getOrNull()
            } else {
                state.forgeExportContent.toByteArray(Charsets.UTF_8)
            }
            if (payload != null) {
                val saved = runCatching {
                    ctx.contentResolver.openOutputStream(uri)?.use { it.write(payload) } ?: error("无法打开输出流")
                }.isSuccess
                if (saved) state.info = "导出文件已保存" else state.error = "保存导出文件失败"
            } else {
                state.error = "导出内容解码失败"
            }
        }
    }

    Spacer(Modifier.height(4.dp))
    Notice(
        "制卡页只做格式交换：导入先出草稿、由你核对后再应用；导出只写文件，不覆盖已有卡或存档。",
        tone = "teal",
    )
    Spacer(Modifier.height(10.dp))

    // ---------------- 导入草稿 ----------------
    SectionTitle("导入草稿（人过目再应用）")
    WeilanCard(containerColor = SurfaceMuted) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            val draft = state.forgeDraftReport
            if (draft == null) {
                Text(
                    "支持五族：微澜标准卡、V3/V2 JSON、PNG 角色卡、Tavo 世界书、网络平台世界书（裸数组或整包）。",
                    style = WeilanType.Caption, lineHeight = 17.sp,
                )
                SmallButton("选择卡 / 世界书（先审阅）", enabled = !state.busy) {
                    importPicker.launch(arrayOf("*/*"))
                }
            } else {
                val label = forgeDraftHeadline(state.forgeDraftName, draft)
                Text(
                    label,
                    fontSize = 12.sp, fontWeight = FontWeight.SemiBold, color = Ink,
                    maxLines = 2, overflow = TextOverflow.Ellipsis,
                )
                Text(
                    "卡标识：${draft.str("card_id") ?: "-"}",
                    style = WeilanType.Meta, maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                Text(
                    draft.json().take(1600),
                    fontSize = 11.sp, lineHeight = 17.sp, color = InkSoft,
                    maxLines = 7, overflow = TextOverflow.Ellipsis,
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    SmallButton("应用到库", enabled = !state.busy, selected = true) {
                        state.commitForgeDraft()
                    }
                    SmallButton("丢弃草稿", enabled = !state.busy) { state.discardForgeDraft() }
                }
            }
        }
    }

    // ---------------- 卡片导出 ----------------
    val exportCards = state.cards.filter { it.str("kind") != "lorebook" }
    var cardIndex by remember { mutableStateOf(0) }
    var cardFormat by remember { mutableStateOf("weilan") }
    SectionTitle("导出卡片")
    WeilanCard(containerColor = SurfaceMuted) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            if (exportCards.isEmpty()) {
                Text("还没有可导出的角色卡或世界卡，先在上面导入一张。", style = WeilanType.Caption)
            } else {
                val safeIndex = cardIndex.coerceIn(0, exportCards.size - 1)
                val card = exportCards[safeIndex]
                val cardId = card.str("card_id") ?: ""
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    SmallButton("‹", enabled = exportCards.size > 1) {
                        cardIndex = cycleForgeIndex(safeIndex, exportCards.size, -1)
                    }
                    Text(
                        "${card.str("name") ?: cardId}（${safeIndex + 1}/${exportCards.size}）",
                        fontSize = 12.sp, fontWeight = FontWeight.SemiBold, color = Ink,
                        modifier = Modifier.weight(1f),
                        maxLines = 1, overflow = TextOverflow.Ellipsis,
                    )
                    SmallButton("›", enabled = exportCards.size > 1) {
                        cardIndex = cycleForgeIndex(safeIndex, exportCards.size, 1)
                    }
                }
                PillTabs(
                    listOf(
                        "weilan" to "微澜标准卡",
                        "v3" to "V3 JSON",
                        "v2" to "V2 JSON",
                        "png" to "PNG 角色卡",
                    ),
                    cardFormat,
                ) { cardFormat = it }
                SmallButton("导出卡片（含世界书）", enabled = !state.busy && cardId.isNotBlank(), selected = true) {
                    state.exportForgeCard(cardId, cardFormat)
                }
            }
        }
    }

    // ---------------- 世界书导出 ----------------
    val books = state.loreBooks
    var bookIndex by remember { mutableStateOf(0) }
    var bookFormat by remember { mutableStateOf("web_platform") }
    var wholePackage by remember { mutableStateOf(false) }
    SectionTitle("导出世界书")
    WeilanCard(containerColor = SurfaceMuted) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            if (books.isEmpty()) {
                Text("还没有世界书。导入一张带世界书的卡，或从世界书页签新增。", style = WeilanType.Caption)
            } else {
                val safeIndex = bookIndex.coerceIn(0, books.size - 1)
                val book = books[safeIndex]
                val cardId = book.str("card_id") ?: ""
                val loreId = book.str("lore_id") ?: ""
                val label = book.str("name")?.ifBlank { null }
                    ?: book.str("card_name")?.ifBlank { null }
                    ?: loreId
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    SmallButton("‹", enabled = books.size > 1) {
                        bookIndex = cycleForgeIndex(safeIndex, books.size, -1)
                    }
                    Column(Modifier.weight(1f)) {
                        Text(
                            label,
                            fontSize = 12.sp, fontWeight = FontWeight.SemiBold, color = Ink,
                            maxLines = 1, overflow = TextOverflow.Ellipsis,
                        )
                        Text(
                            "$loreId · ${safeIndex + 1}/${books.size}",
                            style = WeilanType.Meta, maxLines = 1, overflow = TextOverflow.Ellipsis,
                        )
                    }
                    SmallButton("›", enabled = books.size > 1) {
                        bookIndex = cycleForgeIndex(safeIndex, books.size, 1)
                    }
                }
                PillTabs(
                    listOf(
                        "web_platform" to "网络平台",
                        "tavo" to "Tavo 世界书",
                        "weilan" to "微澜标准",
                    ),
                    bookFormat,
                ) { bookFormat = it }
                if (bookFormat == "web_platform") {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        SmallButton(
                            if (wholePackage) "整包导出：开" else "整包导出：关",
                            selected = wholePackage,
                        ) { wholePackage = !wholePackage }
                        Text(
                            if (wholePackage) "输出包裹对象；关闭时输出裸数组。超限会报数，不截断。" else "默认裸数组；超限会报数，不截断。",
                            style = WeilanType.Caption, modifier = Modifier.weight(1f), lineHeight = 16.sp,
                        )
                    }
                }
                SmallButton(
                    "导出世界书",
                    enabled = !state.busy && cardId.isNotBlank() && loreId.isNotBlank(),
                    selected = true,
                ) {
                    state.exportForgeLorebook(cardId, loreId, bookFormat, wholePackage)
                }
                if (bookFormat == "web_platform") {
                    Text(
                        "展示分组 group 原样保留，不会写进运行期互斥组 inclusion_group；不改变 query_lore 匹配逻辑。",
                        style = WeilanType.Meta, lineHeight = 16.sp,
                    )
                }
            }
        }
    }

    // ---------------- 最近导出 ----------------
    if (state.forgeExportContent.isNotBlank()) {
        SectionTitle("最近导出")
        WeilanCard(containerColor = SurfaceMuted) {
            Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    state.forgeExportName,
                    fontSize = 12.sp, fontWeight = FontWeight.SemiBold, color = Ink,
                    maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                if (state.forgeExportMeta.isNotBlank()) {
                    Text(state.forgeExportMeta, style = WeilanType.Caption, lineHeight = 17.sp)
                }
                Text(
                    state.forgeExportContent.take(1600),
                    fontSize = 11.sp, lineHeight = 17.sp, color = InkSoft,
                    maxLines = 7, overflow = TextOverflow.Ellipsis,
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    SmallButton("保存到文件", enabled = !state.busy, selected = true) {
                        savePicker.launch(state.forgeExportName.ifBlank { "weilan-export" })
                    }
                    SmallButton("清空结果", enabled = !state.busy) {
                        state.clearForgeExport()
                    }
                }
            }
        }
    }

    // ---------------- 网络平台 HTML 配置器只读抽取 ----------------
    SectionTitle("网络平台 HTML 配置器（只读草稿）")
    WeilanCard(containerColor = SurfaceMuted) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(
                "只做 S9 数据层的只读抽取与字段校验；结果只供过目，不会自动覆盖 Persona 或任何存档。",
                style = WeilanType.Caption, lineHeight = 17.sp,
            )
            SmallButton("导入 HTML 配置器（只读）", enabled = !state.busy) {
                configuratorPicker.launch(arrayOf("*/*"))
            }
            val report = state.forgeWebConfigReport
            if (report != null) {
                val stored = report.bool("stored") == true
                Text(
                    "抽取完成 · stored=$stored",
                    fontSize = 12.sp, fontWeight = FontWeight.SemiBold, color = Ink,
                )
                Text(
                    report.json().take(1600),
                    fontSize = 11.sp, lineHeight = 17.sp, color = InkSoft,
                    maxLines = 9, overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }

    // ---------------- 网络平台变量四件校验 ----------------
    var skeleton by remember { mutableStateOf("") }
    var template by remember { mutableStateOf("") }
    var prompt by remember { mutableStateOf("") }
    var varsEnabled by remember { mutableStateOf(true) }
    SectionTitle("网络平台变量四件校验")
    WeilanCard(containerColor = SurfaceMuted) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(
                "四件：ai_variable_json / ai_variable_template / ai_variable_prompt / extend.ai_variable_enabled；走 world-card 的 Handlebars 子集校验。",
                style = WeilanType.Caption, lineHeight = 17.sp,
            )
            WeilanField(skeleton, { skeleton = it }, "ai_variable_json（变量骨架 JSON）", maxLines = 4, placeholder = "{\"affection\": 0}")
            WeilanField(template, { template = it }, "ai_variable_template（可选）", maxLines = 4, placeholder = "{{#if affection}}...{{/if}}")
            WeilanField(prompt, { prompt = it }, "ai_variable_prompt（可选）", maxLines = 3)
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                SmallButton(
                    if (varsEnabled) "ai_variable_enabled：开" else "ai_variable_enabled：关",
                    selected = varsEnabled,
                ) { varsEnabled = !varsEnabled }
                SmallButton(
                    "校验变量四件",
                    enabled = !state.busy && skeleton.isNotBlank(),
                    selected = true,
                ) {
                    state.checkForgeWebVars(skeleton, template, prompt, varsEnabled)
                }
            }
            val report = state.forgeWebVarsReport
            if (report != null) {
                Text(
                    "校验通过 · valid=${report.bool("valid") == true}",
                    fontSize = 12.sp, fontWeight = FontWeight.SemiBold, color = Ink,
                )
                Text(
                    report.json().take(1400),
                    fontSize = 11.sp, lineHeight = 17.sp, color = InkSoft,
                    maxLines = 8, overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
    Spacer(Modifier.height(8.dp))
}