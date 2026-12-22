// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 微澜（Weilan / ZG Kernel）第一方代码
// 本文件：库页——角色卡 / 世界书 / 提示词 / 人物四个高频微调区，统一「点开就能改、保存并收起」。
// 口径：不保留原件，所有字段都可增删改；保存后下一回合生效，不改写已提交历史；卸载即彻底删除。
package com.weilan.app

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.roundToInt

/** 库的四个分段：角色卡、世界书、提示词、人物都在同一页完成高频微调。 */
@Composable
internal fun LibraryScreen(state: WeilanState, onStarted: () -> Unit) {
    val ctx = LocalContext.current
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri != null) {
            val bytes = runCatching { ctx.contentResolver.openInputStream(uri)?.use { it.readBytes() } }.getOrNull()
            if (bytes != null) state.importCardBytes(bytes, uri.lastPathSegment ?: "card")
        }
    }
    var section by remember { mutableStateOf("cards") }
    val roleCount = state.cards.count { it.str("kind") != "lorebook" }
    LaunchedEffect(Unit) {
        if (state.loreBooks.isEmpty()) state.refreshLorebooks()
    }

    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 14.dp)) {
        Spacer(Modifier.height(8.dp))
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text("库", fontSize = 24.sp, fontWeight = FontWeight.Bold, color = Ink)
                Text("所有字段都可以点开微调；保存后下一回合生效，不保留旧原件", fontSize = 12.sp, color = Muted)
            }
            SmallButton("刷新") {
                state.refreshCards()
                state.refreshLorebooks()
                state.refreshPrompt("default")
                state.refreshPersonas()
            }
        }
        Spacer(Modifier.height(10.dp))
        PrimaryButton(
            "＋ 导入角色卡 / 世界卡 / 世界书",
            onClick = { picker.launch(arrayOf("*/*")) },
            modifier = Modifier.fillMaxWidth(),
        )
        Text(
            "支持 V2/V3 JSON 与 PNG 角色卡；导入后可逐项修改，卸载会彻底删除该卡及其存档与关联数据。",
            fontSize = 12.sp, color = Muted, lineHeight = 18.sp,
            modifier = Modifier.padding(top = 8.dp, bottom = 10.dp),
        )
        SegmentedTabs(
            listOf(
                "cards" to "角色卡 $roleCount",
                "lore" to "世界书 ${state.loreBooks.size}",
                "prompt" to "提示词",
                "personas" to "人物 ${state.personas.size}",
            ),
            section,
        ) { section = it }
        Spacer(Modifier.height(10.dp))
        when (section) {
            "cards" -> CardLibraryTab(state, onOpenLore = { section = "lore" }, onStarted = onStarted)
            "lore" -> LorebookTab(state)
            "prompt" -> PromptTab(state)
            else -> PersonasTab(state)
        }
        if (state.lastImportReport.isNotBlank()) {
            SectionTitle("最近导入 / 清理报告")
            WeilanCard(containerColor = SurfaceMuted) {
                Text(state.lastImportReport, Modifier.padding(12.dp), fontSize = 12.sp, lineHeight = 18.sp)
            }
        }
        Spacer(Modifier.height(28.dp))
    }
}

// ------------------------------ 角色卡 / 世界卡 ------------------------------

@Composable
private fun CardLibraryTab(state: WeilanState, onOpenLore: () -> Unit, onStarted: () -> Unit) {
    var expandedId by remember { mutableStateOf<String?>(null) }
    var pendingNewChat by remember { mutableStateOf<J.O?>(null) }
    var pendingDelete by remember { mutableStateOf<J.O?>(null) }
    val editable = state.cards.filter { it.str("kind") != "lorebook" }

    if (editable.isEmpty()) {
        WeilanCard(Modifier.fillMaxWidth()) {
            Column(Modifier.padding(18.dp)) {
                Text("还没有角色卡或世界卡", fontWeight = FontWeight.SemiBold, fontSize = 15.sp, color = Ink)
                Text(
                    "点上方「导入角色卡 / 世界卡 / 世界书」，选一张 SillyTavern 角色卡（V2/V3 JSON 或 PNG）或微澜世界卡。导入后点开卡片即可改任何字段，改完从卡直接开始故事。",
                    fontSize = 13.sp, color = Muted, lineHeight = 20.sp,
                    modifier = Modifier.padding(top = 6.dp),
                )
            }
        }
        return
    }

    Text(
        "点开卡片可以改所有字段；「卸载并彻底删除」等于不想玩了，会连同该卡的存档一起删除。",
        fontSize = 12.sp, color = Muted, lineHeight = 18.sp,
        modifier = Modifier.padding(bottom = 4.dp),
    )
    editable.forEach { card ->
        val cid = card.str("card_id") ?: ""
        val name = card.str("name") ?: "未命名"
        val kind = card.str("kind") ?: "card"
        val expanded = expandedId == cid
        val bookCount = state.loreBooks.count { it.str("card_id") == cid }
        val cardSessions = state.sessions.filter { it.str("card_id") == cid }
            .sortedByDescending { it.str("created_at").orEmpty() }
        WeilanCard(Modifier.fillMaxWidth().padding(vertical = 4.dp)) {
            Column {
                Row(
                    Modifier.fillMaxWidth().clickable {
                        if (expanded) {
                            expandedId = null
                        } else {
                            expandedId = cid
                            state.loadCardDetail(cid)
                        }
                    }.padding(14.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    AvatarBadge(name, kind)
                    Spacer(Modifier.width(12.dp))
                    Column(Modifier.weight(1f)) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Text(
                                name, fontWeight = FontWeight.SemiBold, fontSize = 16.sp, color = Ink,
                                maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false),
                            )
                            Spacer(Modifier.width(8.dp))
                            MetaChip(if (kind == "world") "世界卡" else "角色卡")
                        }
                        Text(
                            "${card.str("format_version") ?: "v?"} · 世界书 $bookCount 本 · 故事 ${cardSessions.size} 段 · 点开微调",
                            fontSize = 12.sp, color = Muted, modifier = Modifier.padding(top = 3.dp),
                        )
                    }
                    Spacer(Modifier.width(8.dp))
                    MetaChip(if (expanded) "收起" else "编辑", active = expanded)
                }
                Row(
                    Modifier.fillMaxWidth().padding(start = 14.dp, end = 14.dp, bottom = 14.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    PrimaryButton(
                        if (state.busy) "准备故事中…" else if (cardSessions.isEmpty()) "用这张卡开始故事" else "继续这段故事",
                        enabled = !state.busy,
                        modifier = Modifier.weight(1f),
                        onClick = {
                            val promptProfileId = state.promptProfile?.str("profile_id")?.ifBlank { "default" } ?: "default"
                            state.startStory(card, promptProfileId) { onStarted() }
                        },
                    )
                    if (cardSessions.isNotEmpty()) {
                        SmallButton("＋ 新开一段", enabled = !state.busy) { pendingNewChat = card }
                    }
                }
                if (expanded) {
                    Box(Modifier.fillMaxWidth().height(1.dp).background(OutlineSoft))
                    val detail = state.cardDetail
                    if (state.cardDetailId == cid && detail != null) {
                        CardEditor(
                            state = state,
                            cardId = cid,
                            detail = detail,
                            bookCount = bookCount,
                            onOpenLore = onOpenLore,
                            onClose = { expandedId = null },
                            onDelete = { pendingDelete = card },
                        )
                    } else {
                        Text(
                            if (state.busy) "正在读取卡片完整设定…" else "点一下卡片标题重新读取",
                            fontSize = 13.sp, color = Muted, modifier = Modifier.padding(16.dp),
                        )
                    }
                }
            }
        }
    }

    pendingNewChat?.let { card ->
        val name = card.str("name") ?: "未命名"
        ConfirmDialog(
            title = "为《$name》新开一段？",
            message = "旧故事会保留；新故事会重新放入角色卡开场白，提示词预设与绑定世界书仍跟随这张卡。",
            confirmLabel = "新开一段",
            onConfirm = {
                pendingNewChat = null
                val promptProfileId = state.promptProfile?.str("profile_id")?.ifBlank { "default" } ?: "default"
                state.startStory(card, promptProfileId, forceNew = true) { onStarted() }
            },
            onDismiss = { pendingNewChat = null },
        )
    }
    pendingDelete?.let { card ->
        val cid = card.str("card_id") ?: ""
        val name = card.str("name") ?: "未命名"
        ConfirmDialog(
            title = "彻底卸载「$name」？",
            message = "卸载等于不想玩了：会删除角色卡、绑定世界书、所有故事存档与关联数据，不可恢复。",
            confirmLabel = "彻底删除",
            destructive = true,
            onConfirm = {
                pendingDelete = null
                expandedId = null
                state.removeCard(cid)
            },
            onDismiss = { pendingDelete = null },
        )
    }
}

/**
 * 角色卡编辑器：所有高频字段点开即可修改。
 * 保留「保存并收起」交互：保存成功后自动收起，失败时停留并展示校验原因。
 */
@Composable
private fun CardEditor(
    state: WeilanState,
    cardId: String,
    detail: J.O,
    bookCount: Int,
    onOpenLore: () -> Unit,
    onClose: () -> Unit,
    onDelete: () -> Unit,
) {
    val payload = detail.obj("payload")
    var name by remember(detail) { mutableStateOf(uiText(payload, "identity", "name").ifBlank { uiText(payload, "name") }) }
    var age by remember(detail) { mutableStateOf(uiText(payload, "identity", "age")) }
    var description by remember(detail) {
        mutableStateOf(uiText(payload, "psychology", "description").ifBlank { uiText(payload, "description") })
    }
    var personality by remember(detail) {
        mutableStateOf(uiText(payload, "psychology", "personality").ifBlank { uiText(payload, "personality") })
    }
    var scenario by remember(detail) {
        mutableStateOf(uiText(payload, "psychology", "scenario").ifBlank { uiText(payload, "scenario") })
    }
    var firstMes by remember(detail) {
        mutableStateOf(uiText(payload, "static_layer", "first_mes").ifBlank { uiText(payload, "first_mes") })
    }
    var mesExample by remember(detail) {
        mutableStateOf(uiText(payload, "static_layer", "mes_example").ifBlank { uiText(payload, "mes_example") })
    }
    var systemPrompt by remember(detail) {
        mutableStateOf(uiText(payload, "static_layer", "system_prompt").ifBlank { uiText(payload, "system_prompt") })
    }
    var postHistory by remember(detail) {
        mutableStateOf(uiText(payload, "static_layer", "post_history_instructions").ifBlank { uiText(payload, "post_history_instructions") })
    }
    var tags by remember(detail) { mutableStateOf(uiStrings(payload, "tags").joinToString("，")) }
    var creatorNotes by remember(detail) {
        mutableStateOf(uiText(payload, "static_layer", "creator_notes").ifBlank { uiText(payload, "creator_notes") })
    }
    var alternateGreetings by remember(detail) {
        val fromStatic = ((payload?.obj("static_layer")?.get("alternate_greetings")) as? J.A)?.v
            ?.mapNotNull { (it as? J.S)?.v }.orEmpty()
        val source = fromStatic.ifEmpty {
            (payload?.get("alternate_greetings") as? J.A)?.v?.mapNotNull { (it as? J.S)?.v }.orEmpty()
        }
        mutableStateOf(source.joinToString("\n---\n"))
    }
    var characterVersion by remember(detail) {
        mutableStateOf(uiText(payload, "static_layer", "character_version").ifBlank { uiText(payload, "character_version") })
    }
    var localError by remember(detail) { mutableStateOf<String?>(null) }

    Column(Modifier.padding(14.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("点开就能改", fontSize = 13.sp, fontWeight = FontWeight.SemiBold, color = Teal, modifier = Modifier.weight(1f))
            if (bookCount > 0) SmallButton("世界书 $bookCount 本") { onOpenLore() }
        }
        Text(
            "保存后下一回合起使用新设定，不改写已提交历史；没有只读字段，改坏了也可以再改回来。",
            fontSize = 12.sp, color = Muted, lineHeight = 18.sp, modifier = Modifier.padding(top = 4.dp, bottom = 8.dp),
        )
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            WeilanField(name, { name = it }, "名称", Modifier.weight(1f), singleLine = true)
            WeilanField(age, { age = it }, "年龄", Modifier.weight(0.38f), singleLine = true, placeholder = "可留空")
        }
        Spacer(Modifier.height(8.dp))
        WeilanField(description, { description = it }, "一句话描述 / 身份", minLines = 2, maxLines = 5)
        Spacer(Modifier.height(8.dp))
        WeilanField(personality, { personality = it }, "性格", minLines = 2, maxLines = 5)
        Spacer(Modifier.height(8.dp))
        WeilanField(scenario, { scenario = it }, "场景与世界背景", minLines = 2, maxLines = 5)
        Spacer(Modifier.height(8.dp))
        WeilanField(firstMes, { firstMes = it }, "开场白", minLines = 3, maxLines = 7)
        Spacer(Modifier.height(8.dp))
        WeilanField(alternateGreetings, { alternateGreetings = it }, "备用开场白（用单独一行 --- 分隔）", minLines = 2, maxLines = 7)
        Spacer(Modifier.height(8.dp))
        WeilanField(mesExample, { mesExample = it }, "对话示例", minLines = 2, maxLines = 6)
        Spacer(Modifier.height(8.dp))
        WeilanField(systemPrompt, { systemPrompt = it }, "角色卡系统提示词", minLines = 2, maxLines = 5)
        Spacer(Modifier.height(8.dp))
        WeilanField(postHistory, { postHistory = it }, "历史后指令", minLines = 2, maxLines = 5)
        Spacer(Modifier.height(8.dp))
        WeilanField(creatorNotes, { creatorNotes = it }, "作者备注", minLines = 2, maxLines = 5)
        Spacer(Modifier.height(8.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            WeilanField(tags, { tags = it }, "标签（逗号分隔）", Modifier.weight(1f), singleLine = true)
            WeilanField(characterVersion, { characterVersion = it }, "卡版本", Modifier.weight(0.45f), singleLine = true)
        }
        localError?.let {
            Text(it, color = ErrorInk, fontSize = 12.sp, modifier = Modifier.padding(top = 8.dp))
        }
        Spacer(Modifier.height(12.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            PrimaryButton("保存并收起", enabled = !state.busy, modifier = Modifier.weight(1f), onClick = {
                val ageText = age.trim()
                val ageNumber = ageText.toLongOrNull()
                if (ageText.isNotEmpty() && (ageNumber == null || ageNumber < 0 || ageNumber > 150)) {
                    localError = "年龄请填写 0–150 的整数，或留空"
                    return@PrimaryButton
                }
                if (name.trim().isEmpty()) {
                    localError = "名称不能为空"
                    return@PrimaryButton
                }
                localError = null
                val greetings = alternateGreetings.split(Regex("(?m)^---\\s*$"))
                    .map { it.trim() }.filter { it.isNotEmpty() }
                val patch = jObj(
                    "name" to jStr(name.trim()),
                    "age" to if (ageText.isEmpty()) J.Null else J.N(ageNumber!!.toDouble()),
                    "description" to jStr(description.trim()),
                    "personality" to jStr(personality.trim()),
                    "scenario" to jStr(scenario.trim()),
                    "first_mes" to jStr(firstMes.trim()),
                    "mes_example" to jStr(mesExample.trim()),
                    "system_prompt" to jStr(systemPrompt.trim()),
                    "post_history_instructions" to jStr(postHistory.trim()),
                    "creator_notes" to jStr(creatorNotes.trim()),
                    "alternate_greetings" to J.A(greetings.map { jStr(it) }),
                    "character_version" to jStr(characterVersion.trim()),
                    "tags" to J.A(splitTags(tags).map { jStr(it) }),
                )
                state.saveCardDetail(cardId, patch) { onClose() }
            })
            SmallButton("放弃修改") { onClose() }
        }
        Spacer(Modifier.height(8.dp))
        SmallButton("卸载并彻底删除", destructive = true) { onDelete() }
    }
}

// ------------------------------ 世界书 ------------------------------

@Composable
private fun LorebookTab(state: WeilanState) {
    var expandedBook by remember { mutableStateOf<String?>(null) }
    var expandedEntry by remember { mutableStateOf<String?>(null) }
    var pendingDelete by remember { mutableStateOf<Triple<String, String, String>?>(null) }

    if (state.loreBooks.isEmpty()) {
        WeilanCard(Modifier.fillMaxWidth()) {
            Column(Modifier.padding(18.dp)) {
                Text("还没有世界书", fontWeight = FontWeight.SemiBold, fontSize = 15.sp, color = Ink)
                Text(
                    "导入带 character_book 的角色卡，或导入独立世界书 JSON 后，这里会按书列出条目。点开任意一条即可改关键词、正文、递归、时效、位置深度、优先级与概率，也能新增或删除条目。",
                    fontSize = 13.sp, color = Muted, lineHeight = 20.sp, modifier = Modifier.padding(top = 6.dp),
                )
            }
        }
        return
    }

    Text(
        "哪些条目进入提示词由微澜统一判断：常驻、关键词、递归、时效、包含组、优先级与概率都会参考，不再一股脑全塞给模型。",
        fontSize = 12.sp, color = Muted, lineHeight = 18.sp,
        modifier = Modifier.padding(bottom = 4.dp),
    )
    state.loreBooks.forEach { book ->
        val cardId = book.str("card_id") ?: ""
        val loreId = book.str("lore_id") ?: ""
        val bookKey = "$cardId|$loreId"
        val entries = book.listOfObj("entries")
        val open = expandedBook == bookKey
        val cardName = book.str("name")?.ifBlank { null } ?: book.str("card_name")?.ifBlank { null } ?: book.str("card_id")?.ifBlank { null } ?: "未命名"
        WeilanCard(Modifier.fillMaxWidth().padding(vertical = 4.dp)) {
            Column {
                Row(
                    Modifier.fillMaxWidth().clickable {
                        expandedBook = if (open) null else bookKey
                        expandedEntry = null
                    }.padding(14.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Box(
                        Modifier.width(40.dp).height(40.dp).clip(RoundedCornerShape(13.dp)).background(Sand),
                        contentAlignment = Alignment.Center,
                    ) { Text("书", fontSize = 15.sp, fontWeight = FontWeight.Bold, color = Clay) }
                    Spacer(Modifier.width(12.dp))
                    Column(Modifier.weight(1f)) {
                        Text(cardName, fontSize = 15.sp, fontWeight = FontWeight.SemiBold, color = Ink)
                        Text(
                            "${book.str("scope") ?: "character"} · ${entries.size} 条条目 · 点开展开",
                            fontSize = 12.sp, color = Muted, modifier = Modifier.padding(top = 2.dp),
                        )
                    }
                    MetaChip(if (open) "收起" else "${entries.size} 条", active = open)
                }
                if (open) {
                    Box(Modifier.fillMaxWidth().height(1.dp).background(OutlineSoft))
                    Column(Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Text("条目", fontSize = 12.sp, color = Muted, modifier = Modifier.weight(1f))
                            SmallButton("＋ 添加条目", enabled = !state.busy) {
                                val newId = "entry_${System.currentTimeMillis().toString(36)}"
                                state.createLoreEntry(
                                    cardId, loreId,
                                    jObj(
                                        "id" to jStr(newId),
                                        "title" to jStr("新条目"),
                                        "keys" to J.A(emptyList()),
                                        "content" to jStr("（在这里写下微澜需要记住的设定，保存后下一回合生效）"),
                                        "priority" to jLong(0),
                                    ),
                                ) {
                                    expandedBook = bookKey
                                    expandedEntry = "$bookKey|$newId"
                                }
                            }
                        }
                        if (entries.isEmpty()) {
                            Text("这本世界书暂无条目", fontSize = 13.sp, color = Muted, modifier = Modifier.padding(8.dp))
                        }
                        entries.forEachIndexed { index, entry ->
                            val entryId = entry.str("id") ?: ""
                            val entryKey = "$bookKey|$entryId"
                            val entryOpen = expandedEntry == entryKey
                            val conditions = entry.obj("conditions")
                            val enabled = conditions?.bool("enabled") != false
                            val constant = conditions?.bool("constant") == true
                            val timed = entry.obj("timed")
                            val recursion = entry.obj("recursion")
                            val keys = uiStrings(entry, "keys") + uiStrings(entry, "aliases")
                            val title = entry.str("title")?.ifBlank { null }
                                ?: entry.str("comment")?.ifBlank { null }
                                ?: "条目 ${index + 1}"
                            val content = entry.str("content").orEmpty()
                            Column(
                                Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp))
                                    .background(if (entryOpen) SurfaceMuted else Surface)
                                    .border(1.dp, if (entryOpen) Teal.copy(alpha = 0.45f) else OutlineSoft, RoundedCornerShape(12.dp)),
                            ) {
                                Column(
                                    Modifier.fillMaxWidth().clickable { expandedEntry = if (entryOpen) null else entryKey }.padding(11.dp),
                                ) {
                                    Row(verticalAlignment = Alignment.CenterVertically) {
                                        Box(
                                            Modifier.width(24.dp).height(24.dp).clip(RoundedCornerShape(8.dp)).background(TealSoft),
                                            contentAlignment = Alignment.Center,
                                        ) { Text("${index + 1}", fontSize = 11.sp, color = Teal, fontWeight = FontWeight.SemiBold) }
                                        Spacer(Modifier.width(8.dp))
                                        Text(
                                            title, fontSize = 14.sp, fontWeight = FontWeight.SemiBold, color = Ink,
                                            maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f),
                                        )
                                        Spacer(Modifier.width(6.dp))
                                        if (constant) MetaChip("常驻")
                                        if (recursion?.bool("enabled") == true) {
                                            Spacer(Modifier.width(4.dp)); MetaChip("递归")
                                        }
                                        if (timed != null) {
                                            Spacer(Modifier.width(4.dp)); MetaChip("时效")
                                        }
                                        if (!enabled) {
                                            Spacer(Modifier.width(4.dp)); MetaChip("停用", active = false, warn = true)
                                        }
                                    }
                                    if (keys.isNotEmpty()) {
                                        Text(
                                            keys.joinToString(" · "), fontSize = 12.sp, color = Teal,
                                            maxLines = 2, overflow = TextOverflow.Ellipsis,
                                            modifier = Modifier.padding(top = 6.dp),
                                        )
                                    }
                                    if (content.isNotBlank()) {
                                        Text(
                                            content.replace('\n', ' '), fontSize = 12.sp, color = Muted,
                                            maxLines = if (entryOpen) 1 else 2, overflow = TextOverflow.Ellipsis, lineHeight = 17.sp,
                                            modifier = Modifier.padding(top = 4.dp),
                                        )
                                    }
                                    Text(
                                        if (entryOpen) "编辑中 · 点此处或下方取消可收回" else "点开修改关键词、正文与触发规则",
                                        fontSize = 11.sp, color = if (entryOpen) Teal else Muted,
                                        modifier = Modifier.padding(top = 7.dp),
                                    )
                                }
                                if (entryOpen) {
                                    Box(Modifier.fillMaxWidth().height(1.dp).background(OutlineSoft))
                                    LoreEntryEditor(
                                        state = state,
                                        cardId = cardId,
                                        loreId = loreId,
                                        entry = entry,
                                        onClose = { expandedEntry = null },
                                        onDelete = { pendingDelete = Triple(cardId, loreId, entryId) },
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    pendingDelete?.let { (cid, lid, eid) ->
        ConfirmDialog(
            title = "删除这条世界书条目？",
            message = "删掉后微澜不会再读取它；世界书至少要保留一条条目，不能全部删空。",
            confirmLabel = "删除条目",
            destructive = true,
            onConfirm = {
                pendingDelete = null
                expandedEntry = null
                state.deleteLoreEntry(cid, lid, eid)
            },
            onDismiss = { pendingDelete = null },
        )
    }
}

@Composable
private fun LoreEntryEditor(
    state: WeilanState,
    cardId: String,
    loreId: String,
    entry: J.O,
    onClose: () -> Unit,
    onDelete: () -> Unit,
) {
    val entryId = entry.str("id") ?: ""
    val conditions = entry.obj("conditions")
    val recursion = entry.obj("recursion")
    val timed = entry.obj("timed")
    var title by remember(entry) { mutableStateOf(entry.str("title") ?: "") }
    var comment by remember(entry) { mutableStateOf(entry.str("comment") ?: "") }
    var keysText by remember(entry) { mutableStateOf(uiStrings(entry, "keys").joinToString("，")) }
    var aliasesText by remember(entry) { mutableStateOf(uiStrings(entry, "aliases").joinToString("，")) }
    var content by remember(entry) { mutableStateOf(entry.str("content").orEmpty()) }
    var priority by remember(entry) { mutableStateOf((entry.long("priority") ?: 0L).toString()) }
    var probability by remember(entry) {
        mutableStateOf(entry.num("probability")?.let { (it * 100).roundToInt().toString() } ?: "")
    }
    var enabled by remember(entry) { mutableStateOf(conditions?.bool("enabled") != false) }
    var constant by remember(entry) { mutableStateOf(conditions?.bool("constant") == true) }
    var regexKeys by remember(entry) { mutableStateOf(entry.bool("regex_keys") == true) }
    var recursionOn by remember(entry) { mutableStateOf(recursion?.bool("enabled") == true) }
    var recursionHops by remember(entry) { mutableStateOf((recursion?.long("max_hops") ?: 1L).toString()) }
    var sticky by remember(entry) { mutableStateOf((timed?.long("sticky") ?: 0L).toString()) }
    var cooldown by remember(entry) { mutableStateOf((timed?.long("cooldown") ?: 0L).toString()) }
    var delay by remember(entry) { mutableStateOf((timed?.long("delay") ?: 0L).toString()) }
    var inclusionGroup by remember(entry) { mutableStateOf(entry.str("inclusion_group") ?: "") }
    var position by remember(entry) { mutableStateOf(entry.str("position") ?: "") }
    var depth by remember(entry) { mutableStateOf(entry.long("depth")?.toString() ?: "") }
    var localError by remember(entry) { mutableStateOf<String?>(null) }

    Column(Modifier.padding(12.dp)) {
        Text("编辑条目", fontSize = 12.sp, fontWeight = FontWeight.SemiBold, color = Teal)
        Text("entry_id：$entryId", fontSize = 11.sp, color = Muted, modifier = Modifier.padding(top = 2.dp, bottom = 8.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            WeilanField(title, { title = it }, "标题", Modifier.weight(1f), singleLine = true, placeholder = "留空则显示条目编号")
            WeilanField(comment, { comment = it }, "备注", Modifier.weight(1f), singleLine = true, placeholder = "可选")
        }
        Spacer(Modifier.height(8.dp))
        WeilanField(keysText, { keysText = it }, "触发关键词（逗号分隔）", singleLine = true, placeholder = "例如：微澜，墨滴，书页")
        Spacer(Modifier.height(8.dp))
        WeilanField(aliasesText, { aliasesText = it }, "别名 / 同义词（逗号分隔）", singleLine = true)
        Spacer(Modifier.height(8.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            WeilanField(priority, { priority = it }, "优先级", Modifier.weight(1f), singleLine = true, placeholder = "-1000–1000")
            WeilanField(probability, { probability = it }, "触发概率 %", Modifier.weight(1f), singleLine = true, placeholder = "留空=100%")
        }
        Spacer(Modifier.height(8.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            WeilanField(inclusionGroup, { inclusionGroup = it }, "包含组", Modifier.weight(1f), singleLine = true, placeholder = "同组只取优先级最高")
            WeilanField(position, { position = it }, "插入位置", Modifier.weight(1f), singleLine = true, placeholder = "如 after_history")
        }
        Spacer(Modifier.height(8.dp))
        WeilanField(depth, { depth = it }, "深度（留空=默认）", singleLine = true, placeholder = "非负整数")
        Spacer(Modifier.height(8.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
            SmallButton(if (enabled) "启用：开" else "启用：关", selected = enabled) { enabled = !enabled }
            SmallButton(if (constant) "常驻：开" else "常驻：关", selected = constant) { constant = !constant }
            SmallButton(if (regexKeys) "正则关键词：开" else "正则关键词：关", selected = regexKeys) { regexKeys = !regexKeys }
        }
        Spacer(Modifier.height(8.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
            SmallButton(if (recursionOn) "递归：开" else "递归：关", selected = recursionOn) { recursionOn = !recursionOn }
            if (recursionOn) {
                WeilanField(recursionHops, { recursionHops = it }, "最多跳数（0–2）", Modifier.width(120.dp), singleLine = true)
            }
        }
        Spacer(Modifier.height(8.dp))
        Text("时效窗口（按已提交消息数计；0 表示不限制）", fontSize = 12.sp, color = Muted)
        Spacer(Modifier.height(6.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            WeilanField(sticky, { sticky = it }, "Sticky", Modifier.weight(1f), singleLine = true)
            WeilanField(cooldown, { cooldown = it }, "Cooldown", Modifier.weight(1f), singleLine = true)
            WeilanField(delay, { delay = it }, "Delay", Modifier.weight(1f), singleLine = true)
        }
        Spacer(Modifier.height(8.dp))
        WeilanField(content, { content = it }, "条目正文", minLines = 5, maxLines = 10)
        localError?.let {
            Text(it, color = ErrorInk, fontSize = 12.sp, modifier = Modifier.padding(top = 8.dp))
        }
        Spacer(Modifier.height(12.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            PrimaryButton("保存并收起", enabled = !state.busy, modifier = Modifier.weight(1f), onClick = {
                val priorityNumber = priority.trim().toIntOrNull()
                if (priorityNumber == null || priorityNumber !in -1000..1000) {
                    localError = "优先级请填写 -1000–1000 的整数"
                    return@PrimaryButton
                }
                val probabilityText = probability.trim()
                val probabilityNumber = if (probabilityText.isEmpty()) null else probabilityText.toIntOrNull()
                if (probabilityText.isNotEmpty() && (probabilityNumber == null || probabilityNumber !in 0..100)) {
                    localError = "触发概率请填写 0–100 的整数，或留空"
                    return@PrimaryButton
                }
                val hops = recursionHops.trim().toIntOrNull()
                if (recursionOn && (hops == null || hops !in 0..2)) {
                    localError = "递归最多跳数请填写 0–2 的整数"
                    return@PrimaryButton
                }
                val stickyNumber = sticky.trim().toLongOrNull()
                val cooldownNumber = cooldown.trim().toLongOrNull()
                val delayNumber = delay.trim().toLongOrNull()
                if (listOf(stickyNumber, cooldownNumber, delayNumber).any { it != null && it < 0 }) {
                    localError = "Sticky / Cooldown / Delay 需为非负整数"
                    return@PrimaryButton
                }
                val depthText = depth.trim()
                val depthNumber = if (depthText.isEmpty()) null else depthText.toIntOrNull()
                if (depthText.isNotEmpty() && (depthNumber == null || depthNumber < 0)) {
                    localError = "深度请填写非负整数，或留空"
                    return@PrimaryButton
                }
                val keys = splitTags(keysText)
                val aliases = splitTags(aliasesText)
                if (enabled && !constant && keys.isEmpty() && aliases.isEmpty()) {
                    localError = "启用且非常驻时，至少填写一个关键词或别名"
                    return@PrimaryButton
                }
                if (content.isBlank()) {
                    localError = "条目正文不能为空"
                    return@PrimaryButton
                }
                localError = null
                val timedObj = if (listOfNotNull(stickyNumber, cooldownNumber, delayNumber).any { it > 0L }) {
                    jObj(
                        "sticky" to jLong(stickyNumber ?: 0L),
                        "cooldown" to jLong(cooldownNumber ?: 0L),
                        "delay" to jLong(delayNumber ?: 0L),
                    )
                } else J.Null
                val patch = jObj(
                    "title" to jStr(title.trim()),
                    "comment" to jStr(comment.trim()),
                    "keys" to J.A(keys.map { jStr(it) }),
                    "aliases" to J.A(aliases.map { jStr(it) }),
                    "content" to jStr(content.trim()),
                    "priority" to jLong(priorityNumber.toLong()),
                    "probability" to if (probabilityNumber == null) J.Null else J.N(probabilityNumber / 100.0),
                    "enabled" to jBool(enabled),
                    "constant" to jBool(constant),
                    "regex_keys" to jBool(regexKeys),
                    "recursion" to if (recursionOn) jObj("enabled" to jBool(true), "max_hops" to jLong((hops ?: 1).toLong())) else J.Null,
                    "timed" to timedObj,
                    "inclusion_group" to jStr(inclusionGroup.trim()),
                    "position" to jStr(position.trim()),
                    "depth" to if (depthNumber == null) J.Null else jLong(depthNumber.toLong()),
                )
                state.saveLoreEntry(cardId, loreId, entryId, patch) { onClose() }
            })
            SmallButton("取消") { onClose() }
        }
        Spacer(Modifier.height(8.dp))
        SmallButton("删除此条目", destructive = true) { onDelete() }
    }
}

// ------------------------------ 提示词 ------------------------------

@Composable
private fun PromptTab(state: WeilanState) {
    var expanded by remember { mutableStateOf<String?>(null) }
    var depth by remember(state.authorNoteDepth) { mutableStateOf(state.authorNoteDepth) }
    val slots = state.promptProfile?.obj("slots")
    val infos = listOf(
        Triple("main_prompt", "主提示词", "补充全局叙事规则与文风；适合简短、稳定的长期指令。"),
        Triple("author_note", "作者注记", "插入对话历史附近的临时导演指令，用来控制节奏、氛围或当前场景。"),
        Triple("post_history_instructions", "历史后指令", "贴在聊天历史之后，强约束下一段输出，适合防止抢话或跑题。"),
        Triple("group_nudge", "群聊推进", "仅群聊使用，提醒接下来该由谁推进；单人故事通常留空。"),
    )
    Column(Modifier.padding(vertical = 4.dp)) {
        WeilanCard(containerColor = InfoBg, borderColor = Teal.copy(alpha = 0.28f)) {
            Column(Modifier.padding(14.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text("提示词档案 · default", fontSize = 13.sp, fontWeight = FontWeight.SemiBold, color = InfoInk, modifier = Modifier.weight(1f))
                    MetaChip(if (state.promptProfile == null) "读取中" else "已载入")
                }
                Text(
                    "固定核心与输出协议不可关闭；下面 4 个槽位可逐项启用、编辑、保存后收回。修改在下一回合生效，不改写已提交历史。",
                    fontSize = 12.sp, color = InfoInk, lineHeight = 18.sp, modifier = Modifier.padding(top = 6.dp),
                )
                Spacer(Modifier.height(8.dp))
                SmallButton("刷新提示词") { state.refreshPrompt("default") }
            }
        }
        Spacer(Modifier.height(6.dp))
        infos.forEachIndexed { index, (key, title, description) ->
            val raw = slots?.get(key)
            val text = (raw as? J.S)?.v.orEmpty()
            val enabled = raw is J.S
            val open = expanded == key
            Spacer(Modifier.height(6.dp))
            WeilanCard(
                Modifier.fillMaxWidth(),
                containerColor = Surface,
                borderColor = if (open) Teal.copy(alpha = 0.5f) else OutlineSoft,
            ) {
                Column {
                    Row(
                        Modifier.fillMaxWidth().clickable { expanded = if (open) null else key }.padding(14.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Box(
                            Modifier.width(34.dp).height(34.dp).clip(RoundedCornerShape(11.dp))
                                .background(if (enabled) TealSoft else SurfaceMuted),
                            contentAlignment = Alignment.Center,
                        ) {
                            Text("0${index + 1}", fontSize = 11.sp, fontWeight = FontWeight.Bold, color = if (enabled) Teal else Muted)
                        }
                        Spacer(Modifier.width(10.dp))
                        Column(Modifier.weight(1f)) {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                Text(title, fontSize = 15.sp, fontWeight = FontWeight.SemiBold, color = Ink)
                                Spacer(Modifier.width(8.dp))
                                MetaChip(if (enabled) "已启用" else "关闭", active = enabled)
                            }
                            Text(description, fontSize = 12.sp, color = Muted, lineHeight = 17.sp, modifier = Modifier.padding(top = 3.dp))
                            if (text.isNotBlank()) {
                                Text(
                                    text.replace('\n', ' ').take(70) + if (text.length > 70) "…" else "",
                                    fontSize = 12.sp, color = Ink, maxLines = 1, overflow = TextOverflow.Ellipsis,
                                    modifier = Modifier.padding(top = 5.dp),
                                )
                            }
                            Text(
                                if (text.isBlank()) "未填写 · 点开添加" else "${text.length} 字 · 点开编辑",
                                fontSize = 11.sp, color = if (open) Teal else Muted,
                                modifier = Modifier.padding(top = 4.dp),
                            )
                        }
                        Spacer(Modifier.width(6.dp))
                        MetaChip(if (open) "收起" else "编辑", active = open)
                    }
                    if (open) {
                        Box(Modifier.fillMaxWidth().height(1.dp).background(OutlineSoft))
                        PromptSlotEditor(
                            state = state,
                            slotKey = key,
                            title = title,
                            initialText = text,
                            initialEnabled = enabled,
                            showDepth = key == "author_note",
                            depth = depth,
                            onDepthChange = { depth = it; state.authorNoteDepth = it },
                            onClose = { expanded = null },
                        )
                    }
                }
            }
        }
        Spacer(Modifier.height(24.dp))
    }
}

@Composable
private fun PromptSlotEditor(
    state: WeilanState,
    slotKey: String,
    title: String,
    initialText: String,
    initialEnabled: Boolean,
    showDepth: Boolean,
    depth: String,
    onDepthChange: (String) -> Unit,
    onClose: () -> Unit,
) {
    var text by remember(slotKey, initialText) { mutableStateOf(initialText) }
    var enabled by remember(slotKey, initialEnabled) { mutableStateOf(initialEnabled) }
    var localError by remember(slotKey) { mutableStateOf<String?>(null) }
    Column(Modifier.padding(14.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("编辑「$title」", fontSize = 13.sp, fontWeight = FontWeight.SemiBold, color = Teal, modifier = Modifier.weight(1f))
            SmallButton(if (enabled) "启用：开" else "启用：关", selected = enabled) { enabled = !enabled }
        }
        Spacer(Modifier.height(8.dp))
        WeilanField(
            value = text, onChange = { text = it }, label = "槽位内容",
            minLines = 7, maxLines = 14, placeholder = "输入这一槽位的提示词…",
        )
        if (showDepth) {
            Spacer(Modifier.height(10.dp))
            Text("作者注记插入深度（0 = 最靠近最新消息，最大 4）", fontSize = 12.sp, color = Muted)
            Spacer(Modifier.height(6.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                (0..4).forEach { value ->
                    SmallButton("$value", selected = depth.trim() == value.toString()) { onDepthChange(value.toString()) }
                }
            }
        }
        localError?.let { Text(it, color = ErrorInk, fontSize = 12.sp, modifier = Modifier.padding(top = 8.dp)) }
        Spacer(Modifier.height(12.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            PrimaryButton("保存并收起", enabled = !state.busy, modifier = Modifier.weight(1f), onClick = {
                if (enabled && text.isBlank()) {
                    localError = "启用该槽位时内容不能为空；也可以先关闭开关"
                    return@PrimaryButton
                }
                localError = null
                state.savePromptSlot("default", slotKey, text, enabled, depth) { onClose() }
            })
            SmallButton("取消") { onClose() }
        }
    }
}

// ------------------------------ 人物 Persona ------------------------------

@Composable
private fun PersonasTab(state: WeilanState) {
    var pid by remember { mutableStateOf("") }
    var name by remember { mutableStateOf("") }
    var age by remember { mutableStateOf("20") }
    var editJson by remember { mutableStateOf("") }
    var selected by remember { mutableStateOf<String?>(null) }
    var recastMode by remember { mutableStateOf<String?>(null) }

    Column(Modifier.padding(vertical = 4.dp)) {
        WeilanCard(containerColor = InfoBg, borderColor = Teal.copy(alpha = 0.28f)) {
            Column(Modifier.padding(14.dp)) {
                Text("人物（你的代入身份）", fontSize = 14.sp, fontWeight = FontWeight.SemiBold, color = InfoInk)
                Text(
                    "新建只需要姓名与年龄；展开档案可编辑完整 JSON。绑定后仅影响后续生成，不改写已提交历史。",
                    fontSize = 12.sp, color = InfoInk, lineHeight = 18.sp, modifier = Modifier.padding(top = 4.dp),
                )
            }
        }
        SectionTitle("新建人物")
        WeilanField(pid, { pid = it }, "persona_id", singleLine = true)
        Spacer(Modifier.height(8.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            WeilanField(name, { name = it }, "姓名", Modifier.weight(1f), singleLine = true)
            WeilanField(age, { age = it }, "年龄（成年）", Modifier.weight(0.45f), singleLine = true)
        }
        Spacer(Modifier.height(10.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            PrimaryButton("保存人物", onClick = { state.createPersonaMinimal(pid.trim(), name.trim(), age.toIntOrNull() ?: 20) })
            SmallButton("刷新") { state.refreshPersonas() }
        }
        SectionTitle("人物库（${state.personas.size}）")
        if (state.personas.isEmpty()) {
            WeilanCard(Modifier.fillMaxWidth(), containerColor = SurfaceMuted) {
                Text("还没有人物；你可以先不建，直接在故事里扮演自己。", Modifier.padding(14.dp), fontSize = 13.sp, color = Muted)
            }
        }
        state.personas.forEach { p ->
            val id = p.str("persona_id") ?: ""
            val opened = selected == id
            WeilanCard(Modifier.fillMaxWidth().padding(vertical = 3.dp)) {
                Column(Modifier.padding(12.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text("${p.str("name") ?: "?"}", fontWeight = FontWeight.SemiBold, fontSize = 15.sp, color = Ink, modifier = Modifier.weight(1f))
                        MetaChip(if (opened) "收起" else "点开编辑", active = opened)
                    }
                    Text("id=$id · 更新于 ${p.str("updated_at")?.take(16) ?: "未知"}", fontSize = 12.sp, color = Muted, modifier = Modifier.padding(top = 3.dp))
                    Row(
                        Modifier.padding(top = 8.dp).horizontalScroll(rememberScrollState()),
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        SmallButton("绑定当前故事") { state.bindPersona(id) }
                        SmallButton("重铸：迁移快照") { selected = id; recastMode = "migrate" }
                        SmallButton("重铸：另开分支") { selected = id; recastMode = "branch" }
                    }
                    if (opened) {
                        Spacer(Modifier.height(8.dp))
                        Box(Modifier.fillMaxWidth().height(1.dp).background(OutlineSoft))
                        Spacer(Modifier.height(8.dp))
                        WeilanField(editJson, { editJson = it }, "Persona 完整档案（JSON）", minLines = 8, maxLines = 14)
                        Spacer(Modifier.height(8.dp))
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            PrimaryButton("保存并收起", onClick = { state.savePersonaJson(editJson); selected = null })
                            SmallButton("取消") { selected = null }
                        }
                    }
                }
            }
        }
        recastMode?.let { mode ->
            ConfirmDialog(
                title = if (mode == "branch") "重铸人物并另开分支？" else "重铸人物并迁移快照？",
                message = if (mode == "branch") {
                    "会用所选人物从当前故事另开一条分支，原故事保留，不改写旧历史。"
                } else {
                    "会把当前故事的代入人物快照替换为所选人物，只影响后续生成，不改写旧历史。"
                },
                confirmLabel = "确认重铸",
                onConfirm = {
                    val target = selected
                    recastMode = null
                    if (target != null) state.recastPersona(target, mode, "")
                },
                onDismiss = { recastMode = null },
            )
        }
    }
}
