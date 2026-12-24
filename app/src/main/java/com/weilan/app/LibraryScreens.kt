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
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.roundToInt

/** 离开世界书页签 / 制卡页世界书分段前的守卫：父级在切换前调用，由页内先处理未保存编辑。 */
internal fun interface LoreLeaveGuard {
    fun run(action: () -> Unit)
}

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
    var leaveLoreGuard by remember { mutableStateOf<LoreLeaveGuard?>(null) }
    LaunchedEffect(Unit) {
        if (state.loreBooks.isEmpty()) state.refreshLorebooks()
    }

    val onSectionSelected: (String) -> Unit = { target ->
        if (target != section) {
            val guard = if (section == "lore" || section == "forge") leaveLoreGuard else null
            if (guard != null) {
                guard.run { section = target }
            } else {
                section = target
            }
        }
    }

    if (section == "lore" || section == "forge") {
        // 世界书页签 / 制卡页自己持有 LazyColumn 或按需组合，不能套在 verticalScroll 里。
        if (section == "lore") {
            LorebookTab(
                state = state,
                header = {
                    LibraryTopHeader(state, section, onSectionSelected) {
                        if (!state.busy) picker.launch(arrayOf("*/*"))
                    }
                },
                footer = { ImportReportFooter(state) },
                onRegisterLeaveGuard = { leaveLoreGuard = it },
            )
        } else {
            CardForgeTab(
                state = state,
                header = {
                    LibraryTopHeader(state, section, onSectionSelected) {
                        if (!state.busy) picker.launch(arrayOf("*/*"))
                    }
                },
                footer = { ImportReportFooter(state) },
                onRegisterLeaveGuard = { leaveLoreGuard = it },
            )
        }
    } else {
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 14.dp)) {
            LibraryTopHeader(state, section, onSectionSelected) {
                if (!state.busy) picker.launch(arrayOf("*/*"))
            }
            when (section) {
                "cards" -> {
                    Text(
                        "点开卡片可改所有字段，保存并收起；「卸载并彻底删除」等于不想玩了，会连同该卡的存档一起删除。",
                        style = WeilanType.Caption, lineHeight = 17.sp,
                        modifier = Modifier.padding(bottom = 6.dp),
                    )
                    CardLibraryTab(state, onOpenLore = { section = "lore" }, onStarted = onStarted)
                }
                "prompt" -> PromptTab(state)
                else -> PersonasTab(state)
            }
            ImportReportFooter(state)
        }
    }
}

@Composable
private fun LibraryTopHeader(
    state: WeilanState,
    section: String,
    onSectionSelected: (String) -> Unit,
    onImport: () -> Unit,
) {
    Column {
        Spacer(Modifier.height(8.dp))
        SegmentedTabs(
            listOf(
                "cards" to "角色卡",
                "lore" to "世界书",
                "prompt" to "提示词",
                "personas" to "人物",
                "forge" to "制卡",
            ),
            section,
            onSectionSelected,
        )
        Spacer(Modifier.height(10.dp))
        if (section == "cards" || section == "lore") {
            Row(
                Modifier.fillMaxWidth().padding(bottom = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                SmallButton("＋ 导入卡 / 世界书", enabled = !state.busy, onClick = onImport)
                Text("V2/V3 JSON · PNG 角色卡", style = WeilanType.Caption, modifier = Modifier.weight(1f))
            }
        }
    }
}

@Composable
internal fun ImportReportFooter(state: WeilanState) {
    if (state.lastImportReport.isNotBlank()) {
        SectionTitle("最近导入 / 清理报告")
        WeilanCard(containerColor = SurfaceMuted) {
            Text(state.lastImportReport, Modifier.padding(12.dp), fontSize = 12.sp, lineHeight = 18.sp, color = InkSoft)
        }
    }
    Spacer(Modifier.height(28.dp))
}

// ------------------------------ 角色卡 / 世界卡 ------------------------------

@Composable
private fun CardLibraryTab(state: WeilanState, onOpenLore: () -> Unit, onStarted: () -> Unit) {
    var expandedId by remember { mutableStateOf<String?>(null) }
    var pendingNewChat by remember { mutableStateOf<J.O?>(null) }
    var pendingDelete by remember { mutableStateOf<J.O?>(null) }
    val editable = state.cards.filter { it.str("kind") != "lorebook" }

    if (editable.isEmpty()) {
        Column(Modifier.fillMaxWidth().padding(top = 6.dp), horizontalAlignment = Alignment.CenterHorizontally) {
            Box(
                Modifier.size(68.dp).clip(RoundedCornerShape(22.dp)).background(TealSoft),
                contentAlignment = Alignment.Center,
            ) { Text("卡", fontFamily = WeilanSerif, fontSize = 26.sp, fontWeight = FontWeight.Bold, color = TealDeep) }
            Text("还没有角色卡或世界卡", style = WeilanType.RoleName, modifier = Modifier.padding(top = 12.dp))
            Text(
                "点上方「＋ 导入卡 / 世界书」，选一张 SillyTavern 角色卡（V2/V3 JSON 或 PNG）或微澜世界卡。导入后点开卡片即可改任何字段，改完从卡直接开始故事。",
                style = WeilanType.Body, textAlign = TextAlign.Center,
                modifier = Modifier.padding(top = 6.dp, start = 8.dp, end = 8.dp, bottom = 10.dp),
            )
            Notice("导入后先微调设定，再开始故事；开场白会直接作为第一条角色消息进入阅读。", tone = "teal")
        }
        return
    }

    editable.forEach { card ->
        val cid = card.str("card_id") ?: ""
        val name = card.str("name") ?: "未命名"
        val kind = card.str("kind") ?: "card"
        val expanded = expandedId == cid
        val bookCount = state.loreBooks.count { it.str("card_id") == cid }
        val cardSessions = state.sessions.filter { it.str("card_id") == cid }
            .sortedByDescending { it.str("created_at").orEmpty() }
        WeilanCard(
            Modifier.fillMaxWidth().padding(vertical = 5.dp),
            borderColor = if (expanded) Color(0xFFB8CFC7) else Line,
        ) {
            Column {
                Row(
                    Modifier.fillMaxWidth().clickable {
                        if (expanded) {
                            expandedId = null
                        } else {
                            expandedId = cid
                            state.loadCardDetail(cid)
                        }
                    }.padding(13.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    AvatarBadge(name, kind)
                    Spacer(Modifier.width(10.dp))
                    Column(Modifier.weight(1f)) {
                        Text(
                            name, fontSize = 14.sp, fontWeight = FontWeight.SemiBold, color = Ink,
                            maxLines = 1, overflow = TextOverflow.Ellipsis,
                        )
                        Text(
                            "${if (kind == "world") "世界卡" else "角色卡"} · 世界书 $bookCount 本 · 会话 ${cardSessions.size} 段",
                            style = WeilanType.Meta, modifier = Modifier.padding(top = 3.dp),
                            maxLines = 1, overflow = TextOverflow.Ellipsis,
                        )
                    }
                    Spacer(Modifier.width(8.dp))
                    MetaChip(if (expanded) "收起" else "展开", active = expanded)
                }
                Row(
                    Modifier.fillMaxWidth().padding(start = 13.dp, end = 13.dp, bottom = 13.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    if (cardSessions.isNotEmpty()) {
                        SmallButton("继续故事", selected = true, modifier = Modifier.weight(1f), enabled = !state.busy) {
                            val promptProfileId = state.promptProfile?.str("profile_id")?.ifBlank { "default" } ?: "default"
                            state.startStory(card, promptProfileId) { onStarted() }
                        }
                        SmallButton("＋ 新开一段", enabled = !state.busy) { pendingNewChat = card }
                    } else {
                        PrimaryButton(
                            if (state.busy) "准备故事中…" else "用这张卡开始故事",
                            enabled = !state.busy,
                            modifier = Modifier.weight(1f),
                            onClick = {
                                val promptProfileId = state.promptProfile?.str("profile_id")?.ifBlank { "default" } ?: "default"
                                state.startStory(card, promptProfileId) { onStarted() }
                            },
                        )
                    }
                }
                if (expanded) {
                    Box(Modifier.fillMaxWidth().height(1.dp).background(LineSoft))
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
            message = "旧会话会保留，新会话从角色卡开场白开始。",
            note = "提示词预设与随卡世界书仍跟随当前卡片；本段故事专属世界书不会带走。",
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
        val books = state.loreBooks.count { it.str("card_id") == cid }
        val sessions = state.sessions.count { it.str("card_id") == cid }
        ConfirmDialog(
            title = "彻底卸载《$name》？",
            message = "卸载就是不想再玩了。下面这些会一起删除，不能恢复。",
            dangerItems = listOf(
                "角色卡本身",
                "随卡世界书与条目（$books 本）",
                "所有会话存档（$sessions 段）与关联数据",
            ),
            dismissLabel = "保留",
            confirmLabel = "彻底卸载",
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
    var showMore by remember(detail) { mutableStateOf(false) }

    Column(Modifier.padding(13.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("所有字段可编辑", style = WeilanType.CaptionStrong, color = Teal, modifier = Modifier.weight(1f))
            if (bookCount > 0) SmallButton("世界书 $bookCount 本") { onOpenLore() }
        }
        Spacer(Modifier.height(8.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            WeilanField(name, { name = it }, "名称", Modifier.weight(1f), singleLine = true)
            WeilanField(age, { age = it }, "年龄", Modifier.weight(0.42f), singleLine = true, placeholder = "可留空")
        }
        Spacer(Modifier.height(8.dp))
        WeilanField(description, { description = it }, "角色描述", minLines = 3, maxLines = 6)
        Spacer(Modifier.height(8.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            WeilanField(personality, { personality = it }, "性格", Modifier.weight(1f), minLines = 2, maxLines = 4)
            WeilanField(scenario, { scenario = it }, "场景", Modifier.weight(1f), minLines = 2, maxLines = 4)
        }
        Spacer(Modifier.height(8.dp))
        WeilanField(firstMes, { firstMes = it }, "开场白 first_mes", minLines = 3, maxLines = 7)
        Spacer(Modifier.height(8.dp))
        Row(
            Modifier.fillMaxWidth().clip(RoundedCornerShape(11.dp)).background(Paper)
                .border(1.dp, Line, RoundedCornerShape(11.dp))
                .clickable { showMore = !showMore }
                .padding(horizontal = 9.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                "更多字段：备选开场白 · 示例对话 · 角色注释 · 扩展",
                fontSize = 11.sp, color = InkSoft, maxLines = 1, overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            Text(if (showMore) "收起" else "展开 ›", color = Teal, fontSize = 11.sp, fontWeight = FontWeight.SemiBold)
        }
        if (showMore) {
            Spacer(Modifier.height(8.dp))
            WeilanField(alternateGreetings, { alternateGreetings = it }, "备选开场白（用单独一行 --- 分隔）", minLines = 2, maxLines = 7)
            Spacer(Modifier.height(8.dp))
            WeilanField(mesExample, { mesExample = it }, "示例对话", minLines = 2, maxLines = 6)
            Spacer(Modifier.height(8.dp))
            WeilanField(systemPrompt, { systemPrompt = it }, "角色卡系统提示词", minLines = 2, maxLines = 5)
            Spacer(Modifier.height(8.dp))
            WeilanField(postHistory, { postHistory = it }, "角色注释 / 历史后指令", minLines = 2, maxLines = 5)
            Spacer(Modifier.height(8.dp))
            WeilanField(creatorNotes, { creatorNotes = it }, "作者备注", minLines = 2, maxLines = 5)
            Spacer(Modifier.height(8.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                WeilanField(tags, { tags = it }, "标签（逗号分隔）", Modifier.weight(1f), singleLine = true)
                WeilanField(characterVersion, { characterVersion = it }, "卡版本", Modifier.weight(0.45f), singleLine = true)
            }
        }
        localError?.let {
            Text(it, color = ErrorInk, fontSize = 12.sp, modifier = Modifier.padding(top = 8.dp))
        }
        Spacer(Modifier.height(12.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            SecondaryButton("取消", modifier = Modifier.weight(1f), onClick = onClose)
            PrimaryButton("保存并收起", enabled = !state.busy, modifier = Modifier.weight(1.5f), onClick = {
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
        }
        Notice(
            "所有字段可编辑、删除、新增，导入的扩展字段不被锁死；保存后下一回合生效，不改写已提交历史。",
            modifier = Modifier.padding(top = 10.dp),
        )
        TextAction("卸载并彻底删除", color = Clay, modifier = Modifier.padding(top = 4.dp)) { onDelete() }
    }
}

// ------------------------------ 世界书 ------------------------------

/** 展开世界书时每组每页渲染的条目数：千条级世界书（如 4K/10K）不能一次性全部 Compose。 */
private const val LORE_ENTRY_PAGE = 20
private const val LORE_PREVIEW_CHARS = 80
private const val LORE_UNGROUPED_ID = ""
private const val LORE_UNGROUPED_LABEL = "未分组"

/**
 * 条目预览：只扫描正文前缀并压缩换行，避免对超大正文做全量 String.replace。
 */
internal fun lorePreview(content: String, maxChars: Int = LORE_PREVIEW_CHARS): String {
    if (content.isEmpty()) return ""
    val scan = minOf(content.length, maxChars * 3)
    val sb = StringBuilder(maxChars + 8)
    for (i in 0 until scan) {
        val c = content[i]
        if (c == '\n' || c == '\r' || c == '\t') {
            if (sb.isNotEmpty() && sb[sb.length - 1] != ' ') sb.append(' ')
        } else {
            sb.append(c)
        }
        if (sb.length > maxChars) break
    }
    return sb.toString().trim()
}

internal data class LoreGroupUi(
    val id: String,
    val label: String,
    val entries: List<J.O>,
    val enabledCount: Int,
)

internal data class LoreBookUi(
    val entries: List<J.O>,
    val enabledCount: Int,
    val displayName: String,
    val groups: List<LoreGroupUi>,
)

private fun loreEntryEnabled(entry: J.O): Boolean = entry.obj("conditions")?.bool("enabled") != false

/** 纯函数：把一本世界书按展示分组 group 折叠成界面缓存模型；空/缺失 group 归入「未分组」。 */
internal fun buildLoreBookUi(book: J.O): LoreBookUi {
    val entries = book.listOfObj("entries")
    val grouped = LinkedHashMap<String, MutableList<J.O>>()
    entries.forEach { entry ->
        val groupId = entry.str("group")?.trim().orEmpty()
        grouped.getOrPut(groupId) { mutableListOf() }.add(entry)
    }
    val groups = grouped.map { (id, list) ->
        LoreGroupUi(
            id = id,
            label = if (id == LORE_UNGROUPED_ID) LORE_UNGROUPED_LABEL else id,
            entries = list,
            enabledCount = list.count(::loreEntryEnabled),
        )
    }
    val displayName = book.str("name")?.ifBlank { null }
        ?: book.str("card_name")?.ifBlank { null }
        ?: book.str("card_id")?.ifBlank { null }
        ?: "未命名"
    return LoreBookUi(
        entries = entries,
        enabledCount = entries.count(::loreEntryEnabled),
        displayName = displayName,
        groups = groups,
    )
}

/** 按书缓存派生模型：书对象结构相等（内容没变）时复用同一份读取结果与分组计数。 */
internal class LoreBookUiCache {
    private val data = HashMap<String, Pair<J.O, LoreBookUi>>()

    fun get(bookKey: String, book: J.O): LoreBookUi {
        val hit = data[bookKey]
        if (hit != null && hit.first == book) return hit.second
        val built = buildLoreBookUi(book)
        data[bookKey] = book to built
        return built
    }
}

/** 按分组缓存搜索过滤结果：条目列表身份与搜索词都没变时复用同一份结果。 */
internal class LoreGroupFilterCache {
    private data class Hit(val entries: List<J.O>, val query: String, val result: List<J.O>)

    private val data = HashMap<String, Hit>()

    fun filter(cacheKey: String, entries: List<J.O>, query: String): List<J.O> {
        val q = query.trim().lowercase()
        if (q.isEmpty()) return entries
        val hit = data[cacheKey]
        if (hit != null && hit.entries === entries && hit.query == q) return hit.result
        val result = entries.filter { e ->
            val keys = uiStrings(e, "keys") + uiStrings(e, "aliases")
            (e.str("title") ?: "").lowercase().contains(q) ||
                (e.str("comment") ?: "").lowercase().contains(q) ||
                keys.any { it.lowercase().contains(q) }
        }
        data[cacheKey] = Hit(entries, q, result)
        return result
    }
}

private data class LoreEditing(
    val cardId: String,
    val loreId: String,
    val entryId: String,
    val key: String,
    val draft: LoreEntryDraft,
)

internal data class LoreDraftSnapshot(
    val title: String,
    val comment: String,
    val group: String,
    val keysText: String,
    val aliasesText: String,
    val secondaryText: String,
    val logic: String,
    val content: String,
    val priority: String,
    val probability: String,
    val enabled: Boolean,
    val constant: Boolean,
    val recursionOn: Boolean,
    val recursionHops: String,
    val sticky: String,
    val cooldown: String,
    val delay: String,
    val inclusionGroup: String,
)

/**
 * 世界书条目编辑草稿：校验与保存 patch 只有这一份实现。
 * 手动保存、切换分组/书/页签前的自动保存都走同一套 validate() + buildPatch()。
 */
internal class LoreEntryDraft(entry: J.O) {
    private val conditions = entry.obj("conditions")
    private val recursion = entry.obj("recursion")
    private val timed = entry.obj("timed")
    val entryId: String = entry.str("id") ?: ""
    val legacyPosition: String = entry.str("position").orEmpty()
    val legacyDepth: String = entry.long("depth")?.toString().orEmpty()
    val legacyRegexKeys: Boolean = entry.bool("regex_keys") == true

    var title by mutableStateOf(entry.str("title") ?: "")
    var comment by mutableStateOf(entry.str("comment") ?: "")
    var group by mutableStateOf(entry.str("group")?.trim().orEmpty())
    var keysText by mutableStateOf(uiStrings(entry, "keys").joinToString("，"))
    var aliasesText by mutableStateOf(uiStrings(entry, "aliases").joinToString("，"))
    var secondaryText by mutableStateOf(uiStrings(entry, "keysecondary").joinToString("，"))
    var logic by mutableStateOf(entry.str("logic") ?: "AND_ANY")
    var content by mutableStateOf(entry.str("content").orEmpty())
    var priority by mutableStateOf((entry.long("priority") ?: 0L).toString())
    var probability by mutableStateOf(
        entry.num("probability")?.let { (it * 100).roundToInt().toString() } ?: "",
    )
    var enabled by mutableStateOf(conditions?.bool("enabled") != false)
    var constant by mutableStateOf(conditions?.bool("constant") == true)
    var recursionOn by mutableStateOf(recursion?.bool("enabled") == true)
    var recursionHops by mutableStateOf((recursion?.long("max_hops") ?: 1L).toString())
    var sticky by mutableStateOf((timed?.long("sticky") ?: 0L).toString())
    var cooldown by mutableStateOf((timed?.long("cooldown") ?: 0L).toString())
    var delay by mutableStateOf((timed?.long("delay") ?: 0L).toString())
    var inclusionGroup by mutableStateOf(entry.str("inclusion_group") ?: "")
    var localError by mutableStateOf<String?>(null)
    var saving by mutableStateOf(false)
    var showMore by mutableStateOf(false)

    private val initial = snapshot()

    fun snapshot(): LoreDraftSnapshot = LoreDraftSnapshot(
        title = title,
        comment = comment,
        group = group,
        keysText = keysText,
        aliasesText = aliasesText,
        secondaryText = secondaryText,
        logic = logic,
        content = content,
        priority = priority,
        probability = probability,
        enabled = enabled,
        constant = constant,
        recursionOn = recursionOn,
        recursionHops = recursionHops,
        sticky = sticky,
        cooldown = cooldown,
        delay = delay,
        inclusionGroup = inclusionGroup,
    )

    fun isDirty(): Boolean = snapshot() != initial

    fun validate(): String? {
        val priorityNumber = priority.trim().toIntOrNull()
        if (priorityNumber == null || priorityNumber !in -1000..1000) {
            return "优先级请填写 -1000–1000 的整数"
        }
        val probabilityText = probability.trim()
        val probabilityNumber = if (probabilityText.isEmpty()) null else probabilityText.toIntOrNull()
        if (probabilityText.isNotEmpty() && (probabilityNumber == null || probabilityNumber !in 0..100)) {
            return "触发概率请填写 0–100 的整数，或留空"
        }
        val hops = recursionHops.trim().toIntOrNull()
        if (recursionOn && (hops == null || hops !in 0..2)) {
            return "递归最多跳数请填写 0–2 的整数"
        }
        val stickyNumber = sticky.trim().toLongOrNull()
        val cooldownNumber = cooldown.trim().toLongOrNull()
        val delayNumber = delay.trim().toLongOrNull()
        if (listOf(stickyNumber, cooldownNumber, delayNumber).any { it != null && it < 0 }) {
            return "Sticky / Cooldown / Delay 需为非负整数"
        }
        val keys = splitTags(keysText)
        val aliases = splitTags(aliasesText)
        if (enabled && !constant && keys.isEmpty() && aliases.isEmpty()) {
            return "启用且非常驻时，至少填写一个关键词或别名"
        }
        if (content.isBlank()) return "条目正文不能为空"
        return null
    }

    fun buildPatch(): J.O {
        val priorityNumber = priority.trim().toIntOrNull() ?: 0
        val probabilityText = probability.trim()
        val probabilityNumber = if (probabilityText.isEmpty()) null else probabilityText.toIntOrNull()
        val hops = recursionHops.trim().toIntOrNull() ?: 1
        val stickyNumber = sticky.trim().toLongOrNull() ?: 0L
        val cooldownNumber = cooldown.trim().toLongOrNull() ?: 0L
        val delayNumber = delay.trim().toLongOrNull() ?: 0L
        val keys = splitTags(keysText)
        val aliases = splitTags(aliasesText)
        val secondary = splitTags(secondaryText)
        val timedObj = if (listOf(stickyNumber, cooldownNumber, delayNumber).any { it > 0L }) {
            jObj(
                "sticky" to jLong(stickyNumber),
                "cooldown" to jLong(cooldownNumber),
                "delay" to jLong(delayNumber),
            )
        } else J.Null
        return jObj(
            "title" to jStr(title.trim()),
            "comment" to jStr(comment.trim()),
            "group" to jStr(group.trim()),
            "keys" to J.A(keys.map { jStr(it) }),
            "aliases" to J.A(aliases.map { jStr(it) }),
            "keysecondary" to J.A(secondary.map { jStr(it) }),
            "logic" to jStr(logic),
            "content" to jStr(content.trim()),
            "priority" to jLong(priorityNumber.toLong()),
            "probability" to if (probabilityNumber == null) J.Null else J.N(probabilityNumber / 100.0),
            "enabled" to jBool(enabled),
            "constant" to jBool(constant),
            "recursion" to if (recursionOn) jObj("enabled" to jBool(true), "max_hops" to jLong(hops.toLong())) else J.Null,
            "timed" to timedObj,
            "inclusion_group" to jStr(inclusionGroup.trim()),
        )
    }
}

@Composable
internal fun LorebookTab(
    state: WeilanState,
    header: @Composable () -> Unit,
    footer: @Composable () -> Unit,
    onRegisterLeaveGuard: (LoreLeaveGuard?) -> Unit,
) {
    var expandedBook by remember { mutableStateOf<String?>(null) }
    var expandedGroup by remember { mutableStateOf<String?>(null) }
    var expandedEntry by remember { mutableStateOf<String?>(null) }
    var editing by remember { mutableStateOf<LoreEditing?>(null) }
    var scopeFilter by remember { mutableStateOf("all") }
    var pendingDelete by remember { mutableStateOf<Triple<String, String, String>?>(null) }
    var entryQuery by remember(expandedBook) { mutableStateOf("") }
    var groupLimits by remember { mutableStateOf<Map<String, Int>>(emptyMap()) }
    val bookCache = remember { LoreBookUiCache() }
    val filterCache = remember { LoreGroupFilterCache() }

    var loreScanText by remember(state.loreScanMessages) { mutableStateOf(state.loreScanMessages) }
    var loreBudgetText by remember(state.loreBudgetChars) { mutableStateOf(state.loreBudgetChars) }

    /** 切换前处理当前条目：没改动直接放行；有改动先校验并等待真实保存结果，成功后才执行 action。 */
    fun requestTransition(action: () -> Unit) {
        val current = editing
        val draft = current?.draft
        if (current == null || draft == null) {
            action()
            return
        }
        if (draft.saving) return
        if (!draft.isDirty()) {
            editing = null
            expandedEntry = null
            action()
            return
        }
        val validation = draft.validate()
        if (validation != null) {
            draft.localError = validation
            return
        }
        draft.localError = null
        draft.saving = true
        state.saveLoreEntry(
            current.cardId,
            current.loreId,
            current.entryId,
            draft.buildPatch(),
            onResult = { failure ->
                draft.saving = false
                if (failure != null) {
                    draft.localError = "保存失败：$failure"
                } else {
                    editing = null
                    expandedEntry = null
                    action()
                }
            },
        )
    }

    val latestRequest = rememberUpdatedState<((() -> Unit) -> Unit)>({ action -> requestTransition(action) })
    val latestRegister = rememberUpdatedState(onRegisterLeaveGuard)
    DisposableEffect(Unit) {
        latestRegister.value(LoreLeaveGuard { action -> latestRequest.value(action) })
        onDispose { latestRegister.value(null) }
    }

    LazyColumn(Modifier.fillMaxSize().padding(horizontal = 14.dp)) {
        item(key = "library-header") { header() }
        item(key = "lore-intro") {
            Text(
                "条目由微澜按策略筛选后带入，不是整本塞给模型；保存后下一回合生效，不改写已发生事实。",
                style = WeilanType.Caption, lineHeight = 17.sp,
                modifier = Modifier.padding(bottom = 6.dp),
            )
        }
        if (state.loreBooks.isEmpty()) {
            item(key = "lore-empty") {
                WeilanCard(Modifier.fillMaxWidth()) {
                    Column(Modifier.padding(18.dp)) {
                        Text("还没有世界书", style = WeilanType.RoleName)
                        Text(
                            "导入带 character_book 的角色卡，或导入独立世界书 JSON 后，这里会按书列出条目。点开任意一条即可改关键词、别名、正文、递归、时效、优先级与概率，也能新增或删除条目。",
                            style = WeilanType.Body, modifier = Modifier.padding(top = 6.dp),
                        )
                    }
                }
            }
        } else {
            item(key = "lore-notice") {
                Notice(
                    "世界书不是状态表。状态由微澜维护；条目按策略筛选后带入，不是整本塞给模型。可增删改。",
                    tone = "teal",
                )
            }
            item(key = "lore-settings") {
                Column {
                    Spacer(Modifier.height(8.dp))
                    WeilanCard(Modifier.fillMaxWidth()) {
                        Column(Modifier.padding(12.dp)) {
                            Text("世界书检索设置（全局）", style = WeilanType.CaptionStrong, color = Ink)
                            Text(
                                "扫描深度：生成候选时用最近多少条消息做关键词召回；单轮注入预算：带入世界的字符上限。",
                                style = WeilanType.Meta, modifier = Modifier.padding(top = 3.dp),
                            )
                            Spacer(Modifier.height(8.dp))
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                WeilanField(loreScanText, { loreScanText = it }, "扫描深度（1–20）", Modifier.weight(1f), singleLine = true)
                                WeilanField(loreBudgetText, { loreBudgetText = it }, "单轮预算字符（64–8000）", Modifier.weight(1f), singleLine = true)
                            }
                            Spacer(Modifier.height(8.dp))
                            SmallButton("保存世界书设置", enabled = !state.busy) {
                                state.saveLoreSettings(state.promptProfile?.str("profile_id")?.ifBlank { "default" } ?: "default", loreScanText, loreBudgetText)
                            }
                        }
                    }
                    Spacer(Modifier.height(8.dp))
                }
            }
            item(key = "lore-scope") {
                PillTabs(
                    listOf(
                        "all" to "全部",
                        "character" to "随卡",
                        "session" to "本段故事",
                        "global" to "全局",
                        "persona" to "人物",
                    ),
                    scopeFilter,
                ) { target -> requestTransition { scopeFilter = target } }
            }
            val visibleBooks = state.loreBooks.filter { book ->
                scopeFilter == "all" || (book.str("scope") ?: "character") == scopeFilter
            }
            if (visibleBooks.isEmpty()) {
                item(key = "lore-empty-scope") { Notice("这个作用域下还没有世界书。") }
            }
            visibleBooks.forEach { book ->
                val cardId = book.str("card_id") ?: ""
                val loreId = book.str("lore_id") ?: ""
                val bookKey = "$cardId|$loreId"
                val bookUi = bookCache.get(bookKey, book)
                val open = expandedBook == bookKey
                item(key = "book|$bookKey") {
                    WeilanCard(
                        Modifier.fillMaxWidth().padding(vertical = 5.dp),
                        borderColor = if (open) Color(0xFFB8CFC7) else Line,
                    ) {
                        Row(
                            Modifier.fillMaxWidth().clickable {
                                requestTransition {
                                    if (open) {
                                        expandedBook = null
                                        expandedGroup = null
                                    } else {
                                        expandedBook = bookKey
                                        expandedGroup = null
                                        groupLimits = emptyMap()
                                    }
                                }
                            }.padding(13.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Box(
                                Modifier.size(38.dp).clip(RoundedCornerShape(12.dp)).background(Sand),
                                contentAlignment = Alignment.Center,
                            ) { Text("书", fontFamily = WeilanSerif, fontSize = 16.sp, fontWeight = FontWeight.Bold, color = Ink) }
                            Spacer(Modifier.width(10.dp))
                            Column(Modifier.weight(1f)) {
                                Text(bookUi.displayName, fontSize = 14.sp, fontWeight = FontWeight.SemiBold, color = Ink, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                Text(
                                    "${loreScopeLabel(book.str("scope"))} · ${bookUi.entries.size} 个条目 · 启用 ${bookUi.enabledCount} 个 · 点开微调",
                                    style = WeilanType.Meta, modifier = Modifier.padding(top = 3.dp),
                                    maxLines = 1, overflow = TextOverflow.Ellipsis,
                                )
                            }
                            MetaChip(if (open) "收起" else "展开", active = open)
                        }
                    }
                }
                if (!open) return@forEach

                item(key = "toolbar|$bookKey") {
                    WeilanCard(Modifier.fillMaxWidth().padding(vertical = 3.dp), containerColor = SurfaceMuted) {
                        Column(Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(7.dp)) {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                Text("条目", style = WeilanType.CaptionStrong, modifier = Modifier.weight(1f))
                                SmallButton("＋ 添加条目", enabled = !state.busy) {
                                    if (!state.busy) {
                                        requestTransition {
                                            val newId = "entry_${System.currentTimeMillis().toString(36)}"
                                            val newEntry = jObj(
                                                "id" to jStr(newId),
                                                "title" to jStr("新条目"),
                                                "keys" to J.A(emptyList()),
                                                "content" to jStr("（在这里写下微澜需要记住的设定，保存后下一回合生效）"),
                                                "priority" to jLong(0),
                                            )
                                            state.createLoreEntry(cardId, loreId, newEntry) {
                                                val newKey = "$bookKey|$LORE_UNGROUPED_ID|$newId"
                                                expandedBook = bookKey
                                                expandedGroup = "$bookKey|$LORE_UNGROUPED_ID"
                                                expandedEntry = newKey
                                                editing = LoreEditing(cardId, loreId, newId, newKey, LoreEntryDraft(newEntry))
                                            }
                                        }
                                    }
                                }
                            }
                            WeilanField(
                                value = entryQuery,
                                onChange = { entryQuery = it },
                                label = "",
                                singleLine = true,
                                placeholder = "筛选条目（标题 / 关键词 / 别名）",
                            )
                        }
                    }
                }

                val searching = entryQuery.isNotBlank()
                if (!searching && bookUi.entries.isEmpty()) {
                    item(key = "no-entry|$bookKey") { Notice("这本世界书暂无条目。") }
                }
                var totalMatches = 0
                bookUi.groups.forEach { group ->
                    val filtered = filterCache.filter("$bookKey|${group.id}", group.entries, entryQuery)
                    if (searching && filtered.isEmpty()) return@forEach
                    if (searching) totalMatches += filtered.size
                    val groupKey = "$bookKey|${group.id}"
                    val groupOpen = searching || expandedGroup == groupKey
                    item(key = "group|$bookKey|${group.id}") {
                        WeilanCard(
                            Modifier.fillMaxWidth().padding(vertical = 3.dp),
                            containerColor = if (groupOpen) Paper else SurfaceMuted,
                            borderColor = if (groupOpen) Color(0xFFB8CFC7) else LineSoft,
                        ) {
                            Row(
                                Modifier.fillMaxWidth().clickable(enabled = !searching) {
                                    requestTransition {
                                        expandedGroup = if (expandedGroup == groupKey) null else groupKey
                                    }
                                }.padding(horizontal = 11.dp, vertical = 9.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Column(Modifier.weight(1f)) {
                                    Text(
                                        group.label,
                                        fontSize = 12.5.sp, fontWeight = FontWeight.SemiBold, color = Ink,
                                        maxLines = 1, overflow = TextOverflow.Ellipsis,
                                    )
                                    val countText = buildString {
                                        append("${group.entries.size} 条 · 启用 ${group.enabledCount} 条")
                                        if (searching) append(" · 匹配 ${filtered.size} 条")
                                    }
                                    Text(countText, style = WeilanType.Meta, modifier = Modifier.padding(top = 2.dp))
                                }
                                MetaChip(
                                    when {
                                        searching -> "匹配 ${filtered.size}"
                                        groupOpen -> "收起"
                                        else -> "展开"
                                    },
                                    active = groupOpen,
                                )
                            }
                        }
                    }
                    if (!groupOpen) return@forEach

                    val limitKey = "$bookKey|${group.id}|${entryQuery.trim().lowercase()}"
                    val storedLimit = groupLimits[limitKey] ?: LORE_ENTRY_PAGE
                    // 刚新增/正在编辑的条目如果排在分页之外，只自动扩到它所在的位置，其余仍手动分页。
                    val expandedIndex = if (!searching) {
                        filtered.indexOfFirst { "$bookKey|${group.id}|${it.str("id") ?: ""}" == expandedEntry }
                    } else {
                        -1
                    }
                    val shownLimit = if (expandedIndex >= 0) maxOf(storedLimit, expandedIndex + 1) else storedLimit
                    val shownEntries = filtered.take(shownLimit)
                    itemsIndexed(
                        items = shownEntries,
                        key = { _, entry -> "$bookKey|${group.id}|${entry.str("id") ?: ""}" },
                    ) { index, entry ->
                        val entryId = entry.str("id") ?: ""
                        val entryKey = "$bookKey|${group.id}|$entryId"
                        val editingNow = editing
                        val entryOpen = expandedEntry == entryKey && editingNow?.key == entryKey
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
                        val preview = lorePreview(content)
                        val priority = entry.long("priority") ?: 0L
                        val probability = entry.num("probability")?.let { "${(it * 100).roundToInt()}%" } ?: "100%"
                        val summary = buildString {
                            append(if (!enabled) "禁用" else if (constant) "固定带入" else "关键词命中")
                            append(" · 优先级 $priority · 概率 $probability")
                            if (recursion?.bool("enabled") == true) append(" · 递归")
                            if (timed != null) append(" · 时效")
                        }
                        if (entryOpen) {
                            val shape = RoundedCornerShape(14.dp)
                            Column(
                                Modifier.fillMaxWidth().padding(vertical = 3.dp).clip(shape).background(Paper)
                                    .border(1.dp, Color(0xFFB8CFC7), shape),
                            ) {
                                Row(
                                    Modifier.fillMaxWidth().clickable {
                                        requestTransition {
                                            editing = null
                                            expandedEntry = null
                                        }
                                    }.padding(11.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                ) {
                                    Column(Modifier.weight(1f)) {
                                        Text(title, fontSize = 12.5.sp, fontWeight = FontWeight.SemiBold, color = Ink, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                        Text(summary, style = WeilanType.Meta, modifier = Modifier.padding(top = 2.dp), maxLines = 1, overflow = TextOverflow.Ellipsis)
                                    }
                                    Text(
                                        "删除", color = Clay, fontSize = 10.5.sp, fontWeight = FontWeight.SemiBold,
                                        modifier = Modifier.clickable { pendingDelete = Triple(cardId, loreId, entryId) }.padding(7.dp),
                                    )
                                    MetaChip(if (enabled) "启用" else "停用", active = enabled, warn = !enabled)
                                }
                                Box(Modifier.fillMaxWidth().height(1.dp).background(LineSoft))
                                LoreEntryEditor(
                                    state = state,
                                    editing = editingNow!!,
                                    onClose = {
                                        editing = null
                                        expandedEntry = null
                                    },
                                    onDelete = { pendingDelete = Triple(cardId, loreId, entryId) },
                                )
                            }
                        } else {
                            val shape = RoundedCornerShape(12.dp)
                            Row(
                                Modifier.fillMaxWidth().padding(vertical = 3.dp).clip(shape).background(Surface)
                                    .border(1.dp, LineSoft, shape)
                                    .clickable {
                                        requestTransition {
                                            val draft = LoreEntryDraft(entry)
                                            val key = "$bookKey|${group.id}|$entryId"
                                            expandedEntry = key
                                            editing = LoreEditing(cardId, loreId, entryId, key, draft)
                                        }
                                    }
                                    .padding(horizontal = 11.dp, vertical = 10.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Column(Modifier.weight(1f)) {
                                    Text(title, fontSize = 12.5.sp, fontWeight = FontWeight.SemiBold, color = Ink, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                    val sub = listOfNotNull(
                                        if (!enabled) "禁用" else if (constant) "固定带入" else "关键词命中",
                                        if (keys.isNotEmpty()) "「${keys.take(3).joinToString("」「")}」" else null,
                                    ).joinToString(" · ")
                                    Text(
                                        sub, style = WeilanType.Meta,
                                        maxLines = 1, overflow = TextOverflow.Ellipsis,
                                        modifier = Modifier.padding(top = 2.dp),
                                    )
                                    if (preview.isNotEmpty()) {
                                        Text(
                                            preview, fontSize = 11.sp, color = Muted,
                                            maxLines = 1, overflow = TextOverflow.Ellipsis,
                                            modifier = Modifier.padding(top = 3.dp),
                                        )
                                    }
                                }
                                Spacer(Modifier.width(6.dp))
                                MetaChip(if (enabled) "启用" else "停用", active = enabled, warn = !enabled)
                            }
                        }
                    }
                    if (filtered.size > shownEntries.size) {
                        val remaining = filtered.size - shownEntries.size
                        item(key = "more|$bookKey|${group.id}") {
                            Column(Modifier.padding(vertical = 4.dp)) {
                                SmallButton("再显示 ${minOf(LORE_ENTRY_PAGE, remaining)} 条（已显示 ${shownEntries.size}/${filtered.size}）") {
                                    groupLimits = groupLimits + (limitKey to shownEntries.size + LORE_ENTRY_PAGE)
                                }
                            }
                        }
                    }
                }
                if (searching && totalMatches == 0) {
                    item(key = "no-match|$bookKey") {
                        Notice("没有匹配「${entryQuery.trim()}」的条目。")
                    }
                }
            }
        }
        item(key = "library-footer") { footer() }
    }

    pendingDelete?.let { (cid, lid, eid) ->
        ConfirmDialog(
            title = "删除这条世界书条目？",
            message = "删掉后微澜不会再读取它；世界书至少要保留一条条目，不能全部删空。",
            confirmLabel = "删除条目",
            destructive = true,
            onConfirm = {
                pendingDelete = null
                editing = null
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
    editing: LoreEditing,
    onClose: () -> Unit,
    onDelete: () -> Unit,
) {
    val draft = editing.draft
    Column(Modifier.padding(12.dp)) {
        Text("编辑条目", style = WeilanType.UiTitleSmall, color = Teal)
        Text("entry_id：${editing.entryId}", style = WeilanType.Meta, modifier = Modifier.padding(top = 2.dp, bottom = 8.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            WeilanField(draft.title, { draft.title = it }, "标题", Modifier.weight(1f), singleLine = true, placeholder = "留空则显示条目编号")
            WeilanField(draft.comment, { draft.comment = it }, "备注", Modifier.weight(1f), singleLine = true, placeholder = "可选")
        }
        Spacer(Modifier.height(8.dp))
        WeilanField(
            draft.group,
            { draft.group = it },
            "分组（仅展示，留空归入「未分组」）",
            singleLine = true,
            placeholder = "例如：场景 / 人物 / 规则",
        )
        Spacer(Modifier.height(8.dp))
        WeilanField(draft.keysText, { draft.keysText = it }, "触发关键词（逗号分隔）", singleLine = true, placeholder = "例如：微澜，墨滴，书页")
        val keyPreview = splitTags(draft.keysText)
        if (keyPreview.isNotEmpty()) {
            Row(
                Modifier.fillMaxWidth().padding(top = 6.dp).horizontalScroll(rememberScrollState()),
                horizontalArrangement = Arrangement.spacedBy(5.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                keyPreview.forEach { key ->
                    Box(
                        Modifier.clip(RoundedCornerShape(8.dp)).background(Surface)
                            .border(1.dp, Line, RoundedCornerShape(8.dp))
                            .padding(horizontal = 7.dp, vertical = 4.dp),
                    ) { Text(key, fontSize = 10.sp, color = InkSoft) }
                }
            }
        }
        Spacer(Modifier.height(8.dp))
        WeilanField(draft.content, { draft.content = it }, "条目正文", minLines = 5, maxLines = 10)
        Spacer(Modifier.height(8.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            WeilanField(draft.priority, { draft.priority = it }, "优先级", Modifier.weight(1f), singleLine = true, placeholder = "-1000–1000")
            WeilanField(draft.probability, { draft.probability = it }, "触发概率 %", Modifier.weight(1f), singleLine = true, placeholder = "留空=100%")
        }
        Spacer(Modifier.height(8.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
            SmallButton(if (draft.enabled) "启用：开" else "启用：关", selected = draft.enabled) { draft.enabled = !draft.enabled }
            SmallButton(if (draft.constant) "固定带入：开" else "固定带入：关", selected = draft.constant) { draft.constant = !draft.constant }
        }
        Spacer(Modifier.height(8.dp))
        Row(
            Modifier.fillMaxWidth().clip(RoundedCornerShape(11.dp)).background(Paper)
                .border(1.dp, Line, RoundedCornerShape(11.dp))
                .clickable { draft.showMore = !draft.showMore }
                .padding(horizontal = 9.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                "更多触发选项：别名 · 次级词逻辑 · 包含组 · 时效",
                fontSize = 11.sp, color = InkSoft, maxLines = 1, overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            Text(if (draft.showMore) "收起" else "展开 ›", color = Teal, fontSize = 11.sp, fontWeight = FontWeight.SemiBold)
        }
        if (draft.showMore) {
            Spacer(Modifier.height(8.dp))
            WeilanField(draft.aliasesText, { draft.aliasesText = it }, "别名（逗号分隔）", singleLine = true)
            Spacer(Modifier.height(8.dp))
            WeilanField(draft.secondaryText, { draft.secondaryText = it }, "次级词（逗号分隔，留空=不启用）", singleLine = true)
            Spacer(Modifier.height(6.dp))
            Text("次级词逻辑", style = WeilanType.Caption)
            Spacer(Modifier.height(6.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                SmallButton("任一命中（AND_ANY）", selected = draft.logic == "AND_ANY") { draft.logic = "AND_ANY" }
                SmallButton("全部命中（AND_ALL）", selected = draft.logic == "AND_ALL") { draft.logic = "AND_ALL" }
                SmallButton("全部未命中（NOT_ANY）", selected = draft.logic == "NOT_ANY") { draft.logic = "NOT_ANY" }
            }
            Spacer(Modifier.height(8.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                WeilanField(draft.inclusionGroup, { draft.inclusionGroup = it }, "包含组", Modifier.weight(1f), singleLine = true, placeholder = "同组只取优先级最高")
            }
            Spacer(Modifier.height(6.dp))
            Text(
                "插入位置：${draft.legacyPosition.ifBlank { "默认" }} · 深度：${draft.legacyDepth.ifBlank { "默认" }}（v1 不生效，兼容保留）",
                style = WeilanType.Meta, color = Muted,
            )
            Text(
                "正则关键词：${if (draft.legacyRegexKeys) "原条目标记为正则，v1 不支持，导入时记为忽略" else "v1 不支持（兼容保留）"}",
                style = WeilanType.Meta, color = Muted, modifier = Modifier.padding(top = 2.dp),
            )
            Spacer(Modifier.height(8.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                SmallButton(if (draft.recursionOn) "递归：开" else "递归：关", selected = draft.recursionOn) { draft.recursionOn = !draft.recursionOn }
            }
            if (draft.recursionOn) {
                Spacer(Modifier.height(8.dp))
                WeilanField(draft.recursionHops, { draft.recursionHops = it }, "最多跳数（0–2）", Modifier.width(120.dp), singleLine = true)
            }
            Spacer(Modifier.height(8.dp))
            Text("时效窗口（按已提交消息数计；0 表示不限制）", style = WeilanType.Caption)
            Spacer(Modifier.height(6.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                WeilanField(draft.sticky, { draft.sticky = it }, "Sticky", Modifier.weight(1f), singleLine = true)
                WeilanField(draft.cooldown, { draft.cooldown = it }, "Cooldown", Modifier.weight(1f), singleLine = true)
                WeilanField(draft.delay, { draft.delay = it }, "Delay", Modifier.weight(1f), singleLine = true)
            }
        }
        draft.localError?.let {
            Text(it, color = ErrorInk, fontSize = 12.sp, modifier = Modifier.padding(top = 8.dp))
        }
        Spacer(Modifier.height(12.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            SecondaryButton("取消", modifier = Modifier.weight(1f), onClick = onClose)
            PrimaryButton("保存并收起", enabled = !state.busy && !draft.saving, modifier = Modifier.weight(1.5f), onClick = {
                val validation = draft.validate()
                if (validation != null) {
                    draft.localError = validation
                    return@PrimaryButton
                }
                draft.localError = null
                draft.saving = true
                state.saveLoreEntry(
                    editing.cardId,
                    editing.loreId,
                    editing.entryId,
                    draft.buildPatch(),
                    onResult = { failure ->
                        draft.saving = false
                        if (failure == null) onClose() else draft.localError = "保存失败：$failure"
                    },
                )
            })
        }
        TextAction("删除此条目", color = Clay, modifier = Modifier.padding(top = 4.dp)) { onDelete() }
    }
}

// ------------------------------ 提示词 ------------------------------

@Composable
internal fun PromptTab(state: WeilanState) {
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
        Spacer(Modifier.height(2.dp))
        Notice(
            "核心提示词与槽位都可编辑、启停、增删或调深度；保存后收回并下一回合生效，不改写已提交历史。",
            tone = "teal",
        )
        Row(
            Modifier.fillMaxWidth().padding(top = 8.dp, bottom = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text("提示词档案 · default", style = WeilanType.CaptionStrong, modifier = Modifier.weight(1f))
            MetaChip(if (state.promptProfile == null) "读取中" else "已载入", active = state.promptProfile != null)
            Spacer(Modifier.width(6.dp))
            SmallButton("刷新") { state.refreshPrompt("default") }
        }
        infos.forEachIndexed { index, (key, title, description) ->
            val raw = slots?.get(key)
            val text = (raw as? J.S)?.v.orEmpty()
            val enabled = raw is J.S
            val open = expanded == key
            Spacer(Modifier.height(6.dp))
            WeilanCard(
                Modifier.fillMaxWidth(),
                containerColor = Surface,
                borderColor = if (open) Color(0xFFB8CFC7) else Line,
            ) {
                Column {
                    Row(
                        Modifier.fillMaxWidth().clickable { expanded = if (open) null else key }.padding(13.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Box(
                            Modifier.size(32.dp).clip(RoundedCornerShape(10.dp))
                                .background(if (enabled) TealSoft else SurfaceMuted),
                            contentAlignment = Alignment.Center,
                        ) {
                            Text("0${index + 1}", fontSize = 11.sp, fontWeight = FontWeight.Bold, color = if (enabled) Teal else Muted)
                        }
                        Spacer(Modifier.width(10.dp))
                        Column(Modifier.weight(1f)) {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                Text(title, fontSize = 14.sp, fontWeight = FontWeight.SemiBold, color = Ink)
                                Spacer(Modifier.width(8.dp))
                                MetaChip(if (enabled) "已启用" else "关闭", active = enabled)
                            }
                            Text(description, style = WeilanType.Caption, lineHeight = 17.sp, modifier = Modifier.padding(top = 3.dp))
                            if (text.isNotBlank()) {
                                Text(
                                    text.replace('\n', ' ').take(70) + if (text.length > 70) "…" else "",
                                    fontSize = 12.sp, color = InkSoft, maxLines = 1, overflow = TextOverflow.Ellipsis,
                                    modifier = Modifier.padding(top = 5.dp),
                                )
                            }
                            Text(
                                if (text.isBlank()) "未填写 · 点开添加" else "${text.length} 字 · 点开编辑",
                                style = WeilanType.Meta, color = if (open) Teal else Muted,
                                modifier = Modifier.padding(top = 4.dp),
                            )
                        }
                        Spacer(Modifier.width(6.dp))
                        MetaChip(if (open) "收起" else "展开", active = open)
                    }
                    if (open) {
                        Box(Modifier.fillMaxWidth().height(1.dp).background(LineSoft))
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
    Column(Modifier.padding(13.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("编辑「$title」", style = WeilanType.UiTitleSmall, color = Teal, modifier = Modifier.weight(1f))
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
            SecondaryButton("取消", modifier = Modifier.weight(1f), onClick = onClose)
            PrimaryButton("保存并收起", enabled = !state.busy, modifier = Modifier.weight(1.5f), onClick = {
                if (enabled && text.isBlank()) {
                    localError = "启用该槽位时内容不能为空；也可以先关闭开关"
                    return@PrimaryButton
                }
                localError = null
                state.savePromptSlot("default", slotKey, text, enabled, depth) { onClose() }
            })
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
    var showNew by remember { mutableStateOf(state.personas.isEmpty()) }
    val boundPersonaId = state.sessionMeta?.str("persona_id")?.ifBlank { null }

    Column(Modifier.padding(vertical = 4.dp)) {
        Notice(
            "人物只定义「我是谁」，不替角色做决定；体貌与生理分区可留空，未填写不会自动编造。",
            tone = "teal",
        )
        Row(
            Modifier.fillMaxWidth().padding(top = 10.dp, bottom = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text("人物库（${state.personas.size}）", style = WeilanType.CaptionStrong, modifier = Modifier.weight(1f))
            SmallButton(if (showNew) "收起新建" else "＋ 新建人物") { showNew = !showNew }
        }
        if (showNew) {
            WeilanCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(12.dp)) {
                    Text("新建人物", style = WeilanType.UiTitleSmall)
                    Text(
                        "新建只需要姓名与年龄；展开档案可编辑完整 JSON。绑定后仅影响后续生成，不改写已提交历史。",
                        style = WeilanType.Caption, modifier = Modifier.padding(top = 3.dp, bottom = 8.dp),
                    )
                    WeilanField(pid, { pid = it }, "persona_id", singleLine = true, placeholder = "留空自动生成")
                    Spacer(Modifier.height(8.dp))
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        WeilanField(name, { name = it }, "姓名", Modifier.weight(1f), singleLine = true)
                        WeilanField(age, { age = it }, "年龄（成年）", Modifier.weight(0.45f), singleLine = true)
                    }
                    Spacer(Modifier.height(10.dp))
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                        PrimaryButton("保存人物", enabled = !state.busy, onClick = {
                            state.createPersonaMinimal(pid.trim(), name.trim(), age.toIntOrNull() ?: 20)
                        })
                        SmallButton("刷新") { state.refreshPersonas() }
                    }
                }
            }
        }
        if (state.personas.isEmpty()) {
            Notice("还没有人物；你可以先不建，直接在故事里扮演自己。", modifier = Modifier.padding(top = 8.dp))
        }
        state.personas.forEach { p ->
            val id = p.str("persona_id") ?: ""
            val opened = selected == id
            val current = boundPersonaId == id
            val pname = p.str("name") ?: "?"
            val page = personaAgeOf(p)?.toString()
            WeilanCard(
                Modifier.fillMaxWidth().padding(top = 7.dp),
                borderColor = if (opened) Color(0xFFB8CFC7) else Line,
            ) {
                Column {
                    Row(
                        Modifier.fillMaxWidth().clickable {
                            if (opened) {
                                selected = null
                            } else {
                                selected = id
                                editJson = personaDraftJson(p)
                            }
                        }.padding(13.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        AvatarBadge(pname, if (current) "world" else "character")
                        Spacer(Modifier.width(10.dp))
                        Column(Modifier.weight(1f)) {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                Text(pname, fontSize = 14.sp, fontWeight = FontWeight.SemiBold, color = Ink, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
                                if (current) {
                                    Spacer(Modifier.width(6.dp))
                                    MetaChip("当前", active = true)
                                }
                            }
                            Text(
                                listOfNotNull(page?.let { "$it 岁" } ?: "年龄未填", "id=$id").joinToString(" · "),
                                style = WeilanType.Meta, maxLines = 1, overflow = TextOverflow.Ellipsis,
                                modifier = Modifier.padding(top = 3.dp),
                            )
                        }
                        Spacer(Modifier.width(6.dp))
                        MetaChip(if (opened) "收起" else "展开", active = opened)
                    }
                    Row(
                        Modifier.padding(start = 13.dp, end = 13.dp, bottom = 12.dp).horizontalScroll(rememberScrollState()),
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        SmallButton(if (current) "当前 Persona" else "切换 Persona", selected = current) { state.bindPersona(id) }
                        SmallButton("重铸：迁移快照") { selected = id; editJson = personaDraftJson(p); recastMode = "migrate" }
                        SmallButton("重铸：另开分支") { selected = id; editJson = personaDraftJson(p); recastMode = "branch" }
                    }
                    if (opened) {
                        Box(Modifier.fillMaxWidth().height(1.dp).background(LineSoft))
                        PersonaEditor(
                            editJson = editJson,
                            onChange = { editJson = it },
                            busy = state.busy,
                            onCancel = { selected = null },
                            onSave = {
                                state.savePersonaJson(editJson)
                                selected = null
                            },
                        )
                    }
                }
            }
        }
        Spacer(Modifier.height(8.dp))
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

private fun loreScopeLabel(scope: String?): String = when (scope) {
    "session" -> "本段故事"
    "global" -> "全局"
    "persona" -> "人物"
    else -> "随卡"
}

private fun cardFieldText(root: String, field: String): String = runCatching {
    val obj = JJson.parse(root) as? J.O ?: return ""
    obj.obj("card")?.get(field)?.json() ?: ""
}.getOrElse { "" }

private fun withCardField(root: String, field: String, raw: String): String {
    val parsed = JJson.parse(root) as? J.O ?: throw IllegalArgumentException("档案必须是 JSON 对象")
    val card = parsed.obj("card") ?: throw IllegalArgumentException("档案缺少 card 对象")
    val next = LinkedHashMap(card.v)
    val text = raw.trim()
    if (text.isEmpty()) next.remove(field) else next[field] = JJson.parse(text)
    val rootMap = LinkedHashMap(parsed.v)
    rootMap["card"] = J.O(next)
    return J.O(rootMap).json()
}

private fun rootFieldText(root: String, field: String): String = runCatching {
    val obj = JJson.parse(root) as? J.O ?: return ""
    val v = obj[field] ?: return ""
    if (v is J.A && v.v.isEmpty()) "" else v.json()
}.getOrElse { "" }

private fun withRootField(root: String, field: String, raw: String): String {
    val parsed = JJson.parse(root) as? J.O ?: throw IllegalArgumentException("档案必须是 JSON 对象")
    val next = LinkedHashMap(parsed.v)
    val text = raw.trim()
    if (text.isEmpty()) next.remove(field) else next[field] = JJson.parse(text)
    return J.O(next).json()
}

@Composable
private fun PersonaEditor(
    editJson: String,
    onChange: (String) -> Unit,
    busy: Boolean,
    onCancel: () -> Unit,
    onSave: () -> Unit,
) {
    var openSection by remember { mutableStateOf("body") }
    var errorText by remember { mutableStateOf<String?>(null) }
    var bodyText by remember(editJson) { mutableStateOf(cardFieldText(editJson, "body_profile")) }
    var privateText by remember(editJson) { mutableStateOf(rootFieldText(editJson, "private_fields")) }

    Column(Modifier.padding(12.dp)) {
        Text("分区编辑（点标题展开/收起）", style = WeilanType.CaptionStrong)
        Spacer(Modifier.height(6.dp))
        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            SmallButton("体貌与生理", selected = openSection == "body") {
                openSection = if (openSection == "body") "" else "body"
            }
            SmallButton("仅本地私密", selected = openSection == "private") {
                openSection = if (openSection == "private") "" else "private"
            }
            SmallButton("完整档案 JSON", selected = openSection == "json") {
                openSection = if (openSection == "json") "" else "json"
            }
        }
        errorText?.let {
            Text(it, style = WeilanType.Caption, color = Color(0xFFB3261E), modifier = Modifier.padding(top = 6.dp))
        }
        if (openSection == "body") {
            Text(
                "体貌与生理（可选）：第二性征、解剖、生殖/泌尿健康、敏感度等。未填写就留空，不会自动补造；不确定的字段请留空，不要按书本猜测。",
                style = WeilanType.Caption, color = InkSoft, modifier = Modifier.padding(top = 8.dp, bottom = 6.dp),
            )
            if (bodyText.isBlank()) {
                Text("当前未填写：保持空白即可，不会影响保存。", style = WeilanType.Meta, color = InkSoft)
            }
            WeilanField(bodyText, {
                bodyText = it
                errorText = null
                runCatching { withCardField(editJson, "body_profile", it) }
                    .onSuccess { updated -> onChange(updated) }
                    .onFailure { e -> errorText = "体貌与生理格式有误：${e.message ?: "请检查花括号与引号"}" }
            }, "体貌与生理（JSON 对象）", minLines = 5, maxLines = 10, placeholder = "留空表示未填写，不编造")
        }
        if (openSection == "private") {
            Text(
                "仅本地私密字段：填写要留在本机、不上传云端的字段路径（JSON 数组，例如 [\"card.anchor.genitals\"]）。留空表示没有额外的仅本地字段。",
                style = WeilanType.Caption, color = InkSoft, modifier = Modifier.padding(top = 8.dp, bottom = 6.dp),
            )
            if (privateText.isBlank()) {
                Text("当前未填写：没有额外的仅本地字段。", style = WeilanType.Meta, color = InkSoft)
            }
            WeilanField(privateText, {
                privateText = it
                errorText = null
                runCatching { withRootField(editJson, "private_fields", it) }
                    .onSuccess { updated -> onChange(updated) }
                    .onFailure { e -> errorText = "仅本地字段格式有误：${e.message ?: "应为 JSON 数组"}" }
            }, "仅本地字段路径（JSON 数组）", minLines = 3, maxLines = 6, placeholder = "留空表示无")
        }
        if (openSection == "json") {
            WeilanField(editJson, {
                onChange(it)
                errorText = null
                runCatching { JJson.parse(it) }
                    .onFailure { e -> errorText = "JSON 格式有误：${e.message ?: "请检查括号与引号"}" }
            }, "Persona 完整档案（JSON）", minLines = 8, maxLines = 14)
        }
        Spacer(Modifier.height(10.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            SecondaryButton("取消", modifier = Modifier.weight(1f)) { onCancel() }
            PrimaryButton("保存并收起", enabled = !busy, modifier = Modifier.weight(1.5f), onClick = {
                val ok = runCatching { JJson.parse(editJson) as? J.O ?: throw IllegalArgumentException("档案必须是 JSON 对象") }
                    .onFailure { e -> errorText = "中文校验：${e.message ?: "JSON 不完整"}" }.isSuccess
                if (ok) onSave()
            })
        }
    }
}