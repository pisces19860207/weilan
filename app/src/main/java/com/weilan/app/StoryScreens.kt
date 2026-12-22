// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 微澜（Weilan / ZG Kernel）第一方代码
// 本文件：故事首页（当前故事大卡 + 最近故事 + 空态）与全屏阅读页（正文、候选提交、输入区）。
// 口径：玩家只需要「接着读」或「按卡新开一段」；候选未提交前不写世界状态，提交后下一回合生效；阅读页不显示四底栏。
package com.weilan.app

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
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
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Surface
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
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties

/** 故事首页：有当前故事就放最上面；没有故事时给完整空态，不出现大片无意义空白。 */
@Composable
internal fun StoryHomeScreen(
    state: WeilanState,
    onOpenReading: () -> Unit,
    onGoLibrary: () -> Unit,
    onGoWorld: () -> Unit,
) {
    var pendingDelete by remember { mutableStateOf<J.O?>(null) }
    var filter by remember { mutableStateOf("all") }
    val sessions = state.sessions.sortedByDescending { it.str("created_at").orEmpty() }
    val filtered = sessions.filter { s ->
        val kind = s.str("card_kind") ?: "character"
        when (filter) {
            "character" -> kind != "world" && kind != "group"
            "world" -> kind == "world"
            "group" -> kind == "group" || kind == "ensemble"
            else -> true
        }
    }
    val scroll = rememberScrollState()

    Column(Modifier.fillMaxSize().verticalScroll(scroll).padding(horizontal = 14.dp).padding(bottom = 96.dp)) {
        Spacer(Modifier.height(8.dp))
        if (state.sessionId != null) {
            val meta = state.sessionMeta
            val linkedCard = state.cards.firstOrNull { it.str("card_id") == meta?.str("card_id") }
            val cardName = linkedCard?.str("name")?.ifBlank { null }
            // 同名时顶部只留角色标识，不再重复一次卡名；大号故事名只出现一次。
            val headerLabel = if (cardName != null && cardName == state.title) "当前故事" else (cardName ?: "当前故事")
            val bookCount = state.loreBooks.count { it.str("card_id") == meta?.str("card_id") }
            val lastLine = state.messages.lastOrNull { m ->
                val r = m.str("role") ?: ""
                r != "system" && r != "comment"
            }?.str("text")?.replace('\n', ' ')?.take(140).orEmpty()
            val kindText = if (state.cardKind == "world") "世界卡" else "角色卡"
            WeilanHeroCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        AvatarBadge(cardName ?: state.title.ifBlank { "故" }, state.cardKind)
                        Spacer(Modifier.width(9.dp))
                        Column(Modifier.weight(1f)) {
                            Text(headerLabel, style = WeilanType.UiTitleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Text(
                                "$kindText · 第 ${state.epoch} 段 · 世界书 $bookCount 本",
                                style = WeilanType.Meta, modifier = Modifier.padding(top = 2.dp),
                                maxLines = 1, overflow = TextOverflow.Ellipsis,
                            )
                        }
                        MetaChip("当前故事", active = true)
                        Spacer(Modifier.width(2.dp))
                        IconBtn("refresh", "刷新当前故事") { state.refreshCurrent() }
                    }
                    Text(
                        state.title.ifBlank { "未命名故事" },
                        style = WeilanType.HeroTitle,
                        maxLines = 2, overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.padding(top = 10.dp),
                    )
                    Text(
                        "最后一句",
                        style = WeilanType.Caption,
                        modifier = Modifier.padding(top = 8.dp),
                    )
                    Text(
                        lastLine.ifBlank { "还没有对白。点「继续阅读」，写下第一句行动或对白。" },
                        style = WeilanType.LastLine,
                        maxLines = 2, overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.padding(top = 2.dp),
                    )
                    Row(
                        Modifier.fillMaxWidth().padding(top = 12.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        PrimaryButton("继续阅读", modifier = Modifier.weight(1f), onClick = onOpenReading)
                    }
                    Row(
                        Modifier.fillMaxWidth().padding(top = 8.dp),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        SmallButton("世界状态", modifier = Modifier.weight(1f)) { onGoWorld() }
                        SmallButton("卡与设定", modifier = Modifier.weight(1f)) { onGoLibrary() }
                    }
                }
            }
        }

        if (sessions.isEmpty() && state.sessionId == null) {
            if (state.cards.isEmpty()) {
                EmptyBookshelf(onGoLibrary)
            } else {
                StartFromShelf(state, onOpenReading, onGoLibrary)
            }
        } else {
            SectionTitle("最近故事", trailing = "${filtered.size} 段")
            PillTabs(
                listOf("all" to "全部", "character" to "角色", "world" to "世界", "group" to "群像"),
                filter,
            ) { filter = it }
            if (filtered.isEmpty()) {
                Notice("这个筛选下还没有故事。切换「全部」查看其它故事，或去库开一段新的。")
            }
            filtered.forEach { s ->
                val sid = s.str("session_id") ?: ""
                val isCurrent = sid == state.sessionId
                val linkedCard = state.cards.firstOrNull { it.str("card_id") == s.str("card_id") }?.str("name")
                val kindRaw = s.str("card_kind") ?: "character"
                val kind = when (kindRaw) {
                    "world" -> "世界卡"
                    "group", "ensemble" -> "群像"
                    else -> "角色卡"
                }
                val title = s.str("title") ?: "未命名故事"
                val metaLine = listOfNotNull(
                    kind,
                    linkedCard ?: if (s.str("card_id").orEmpty().isNotBlank()) "卡片已卸载" else null,
                    s.str("created_at")?.take(10),
                ).joinToString(" · ")
                val rowShape = RoundedCornerShape(15.dp)
                Row(
                    Modifier.fillMaxWidth().padding(bottom = 7.dp).clip(rowShape)
                        .background(Surface)
                        .border(1.dp, if (isCurrent) Color(0xFFB8CFC7) else LineSoft, rowShape)
                        .clickable {
                            if (!isCurrent) state.openSession(sid)
                            onOpenReading()
                        }
                        .padding(start = 11.dp, end = 6.dp, top = 10.dp, bottom = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    AvatarBadge(title, kindRaw)
                    Spacer(Modifier.width(10.dp))
                    Column(Modifier.weight(1f)) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Text(
                                title, fontSize = 13.sp, fontWeight = FontWeight.SemiBold, color = Ink,
                                maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false),
                            )
                            if (isCurrent) {
                                Spacer(Modifier.width(6.dp))
                                MetaChip("当前", active = true)
                            }
                        }
                        Text(
                            metaLine, style = WeilanType.Meta, maxLines = 1,
                            overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(top = 3.dp),
                        )
                    }
                    Text(
                        "删除", color = Clay, fontSize = 11.sp,
                        modifier = Modifier.clickable { pendingDelete = s }.padding(8.dp),
                    )
                    LineGlyph("arrow", Muted, Modifier.size(16.dp))
                    Spacer(Modifier.width(4.dp))
                }
            }
        }
        Spacer(Modifier.height(24.dp))
    }

    pendingDelete?.let { s ->
        ConfirmDialog(
            title = "删除《${s.str("title") ?: "未命名故事"}》？",
            message = "只会删除这一段故事的聊天记录与存档，角色卡和世界书会保留。",
            confirmLabel = "删除故事",
            destructive = true,
            onConfirm = {
                pendingDelete = null
                state.deleteSession(s.str("session_id") ?: "")
            },
            onDismiss = { pendingDelete = null },
        )
    }
}

@Composable
private fun EmptyBookshelf(onGoLibrary: () -> Unit) {
    Column(
        Modifier.fillMaxWidth().padding(start = 6.dp, end = 6.dp, top = 26.dp, bottom = 12.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Box(
            Modifier.size(112.dp)
                .shadow(14.dp, RoundedCornerShape(38.dp), clip = false)
                .clip(RoundedCornerShape(38.dp)),
        ) {
            Canvas(Modifier.matchParentSize()) {
                drawRoundRect(
                    brush = Brush.radialGradient(
                        colors = listOf(Color.White, TealSoft, Teal),
                        center = Offset(size.width * 0.36f, size.height * 0.28f),
                        radius = size.width * 1.02f,
                    ),
                    cornerRadius = CornerRadius(38.dp.toPx()),
                    size = size,
                )
            }
        }
        Text("书架还是空的", style = WeilanType.EmptyTitle, modifier = Modifier.padding(top = 17.dp))
        Text(
            "先导入一张角色卡或世界卡。点开可以微调所有字段，准备好后从卡直接开始故事，开场白会进入阅读页。",
            style = WeilanType.Body, textAlign = TextAlign.Center,
            modifier = Modifier.padding(top = 7.dp, start = 10.dp, end = 10.dp).widthIn(max = 300.dp),
        )
        Row(
            Modifier.fillMaxWidth().padding(top = 16.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            PrimaryButton("导入角色卡 / 世界卡", modifier = Modifier.weight(1f), onClick = onGoLibrary)
            SecondaryButton("去库看看", modifier = Modifier.weight(0.65f), onClick = onGoLibrary)
        }
        Row(
            Modifier.padding(top = 14.dp),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            listOf("1 导入卡", "2 微调设定", "3 开始故事").forEach { step ->
                Box(
                    Modifier.clip(RoundedCornerShape(999.dp)).background(Surface)
                        .border(1.dp, Line, RoundedCornerShape(999.dp))
                        .padding(horizontal = 8.dp, vertical = 5.dp),
                ) { Text(step, fontSize = 10.sp, color = Muted) }
            }
        }
        Notice(
            "微澜不提供空壳新建表单：故事总是从一张卡开始，导入后先在库里微调，再直接开读。",
            modifier = Modifier.padding(top = 14.dp), tone = "teal",
        )
    }
}

/** 已导入卡但还没有会话时，直接从书架上的卡开路，避免把「有卡无会话」误显示成空书架。 */
@Composable
private fun StartFromShelf(
    state: WeilanState,
    onOpenReading: () -> Unit,
    onGoLibrary: () -> Unit,
) {
    val allCards = state.cards.filter { it.str("kind") != "lorebook" }
    val shelfCards = allCards.take(4)
    SectionTitle("从书架开始", trailing = "共 ${allCards.size} 张卡")
    shelfCards.forEach { card ->
        val name = card.str("name")?.ifBlank { null } ?: "未命名卡"
        val kind = card.str("kind") ?: "character"
        val cid = card.str("card_id") ?: ""
        val bookCount = state.loreBooks.count { it.str("card_id") == cid }
        val shape = RoundedCornerShape(15.dp)
        Row(
            Modifier.fillMaxWidth().padding(bottom = 7.dp).clip(shape)
                .background(Surface).border(1.dp, LineSoft, shape)
                .clickable(enabled = !state.busy) {
                    val promptProfileId = state.promptProfile?.str("profile_id")?.ifBlank { "default" } ?: "default"
                    state.startStory(card, promptProfileId) { onOpenReading() }
                }
                .padding(horizontal = 11.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            AvatarBadge(name, kind)
            Spacer(Modifier.width(10.dp))
            Column(Modifier.weight(1f)) {
                Text(name, fontSize = 13.sp, fontWeight = FontWeight.SemiBold, color = Ink, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(
                    "${if (kind == "world") "世界卡" else "角色卡"} · 世界书 $bookCount 本 · 点按从开场白开始",
                    style = WeilanType.Meta, maxLines = 1, overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.padding(top = 3.dp),
                )
            }
            Spacer(Modifier.width(6.dp))
            MetaChip("开始", active = true)
        }
    }
    SecondaryButton("去库导入 / 微调卡与设定", modifier = Modifier.fillMaxWidth().padding(top = 2.dp), onClick = onGoLibrary)
    Notice(
        "点一张卡就会从开场白进入阅读；卡、世界书和提示词都能在库里随时微调，下次打开会回到当前故事。",
        modifier = Modifier.padding(top = 11.dp), tone = "teal",
    )
}

/** 全屏阅读页：顶栏返回、状态胶囊、正文、候选底部弹层与固定输入栏；不显示四底栏。 */
@Composable
internal fun ReadingScreen(
    state: WeilanState,
    onBack: () -> Unit,
    onGoLibrary: () -> Unit,
) {
    var editTarget by remember { mutableStateOf<Pair<String, String>?>(null) }
    var draftEdit by remember { mutableStateOf("") }
    var openMessage by remember { mutableStateOf<String?>(null) }
    val listState = rememberScrollState()
    LaunchedEffect(state.messages.size) { listState.scrollTo(listState.maxValue) }

    Column(Modifier.fillMaxSize().background(Paper).imePadding()) {
        ReadingTopBar(state, onBack = onBack)
        state.error?.let { msg -> MessageBanner(msg, ErrorBg, ErrorInk) { state.clearMessage() } }
        state.info?.let { msg -> MessageBanner(msg, InfoBg, InfoInk) { state.clearMessage() } }

        if (state.sessionId == null) {
            Box(Modifier.fillMaxSize().padding(20.dp), contentAlignment = Alignment.Center) {
                WeilanCard(Modifier.fillMaxWidth()) {
                    Column(Modifier.padding(22.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                        Text("还没有打开故事", style = WeilanType.RoleName)
                        Text(
                            "去库选一张角色卡或世界卡，点开后就能直接开始或继续阅读。",
                            style = WeilanType.Body, textAlign = TextAlign.Center,
                            modifier = Modifier.padding(top = 6.dp, bottom = 14.dp),
                        )
                        PrimaryButton("去库选卡", onClick = onGoLibrary)
                    }
                }
            }
            return@Column
        }

        // 状态胶囊：只说明「已提交 / 正在生成」，不把技术术语抛给玩家。
        Box(
            Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 7.dp)
                .clip(RoundedCornerShape(12.dp)).background(SurfaceMuted)
                .border(1.dp, LineSoft, RoundedCornerShape(12.dp))
                .padding(horizontal = 10.dp, vertical = 7.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(
                    Modifier.size(6.dp).clip(CircleShape).background(if (state.busy) Clay else Teal),
                )
                Spacer(Modifier.width(6.dp))
                Text(
                    if (state.busy) state.statusText.ifBlank { "正在生成候选…" }
                    else "状态：已提交 · 第 ${state.messages.size} 句 · rev ${state.worldView?.long("rev") ?: 0}",
                    fontSize = 10.5.sp, color = Muted, maxLines = 1, overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                if (state.statusText.isNotBlank() && !state.busy) {
                    Text(
                        state.statusText.take(18), fontSize = 10.sp, color = Muted,
                        maxLines = 1, overflow = TextOverflow.Ellipsis,
                    )
                }
            }
        }

        Column(
            Modifier.weight(1f).fillMaxWidth().verticalScroll(listState).padding(horizontal = 14.dp),
        ) {
            if (state.messages.isEmpty()) {
                Notice(
                    "故事还没开始。写下第一句行动或对白；也可以点下方「代入玩家」，让微澜先给一句草稿，改完再发送。",
                    modifier = Modifier.padding(top = 6.dp),
                )
            }
            state.messages.forEach { m ->
                val mid = m.str("message_id") ?: ""
                val role = m.str("role") ?: "assistant"
                val isPlayer = role == "player" || role == "user"
                val isNarrator = role == "narrator"
                val isSystem = role == "system" || role == "comment"
                val visible = m.bool("included_in_context") != false
                val opened = openMessage == mid
                val text = m.str("text") ?: ""
                val nameLine = roleLabel(role) + if (!visible) " · 已隐藏上下文" else ""
                val actions: @Composable () -> Unit = {
                    MessageActions(
                        visible = visible,
                        onEdit = { draftEdit = text; editTarget = mid to text },
                        onToggle = { state.toggleInclusion(mid, !visible) },
                        onCheckpoint = { state.checkpoint(mid) },
                        onBranch = { state.branch(mid) },
                        onDelete = { state.deleteMessage(mid) },
                    )
                }
                if (isNarrator) {
                    Column(Modifier.fillMaxWidth().padding(vertical = 6.dp)) {
                        Text(nameLine, style = WeilanType.Caption, modifier = Modifier.padding(horizontal = 4.dp))
                        Text(
                            text, style = WeilanType.NarrativeSoft,
                            modifier = Modifier.fillMaxWidth()
                                .clickable { openMessage = if (opened) null else mid }
                                .padding(horizontal = 4.dp, vertical = 3.dp),
                        )
                        if (opened) actions()
                        else Text(
                            "点按消息可编辑、分支或删除", style = WeilanType.Caption,
                            color = Muted.copy(alpha = 0.65f), modifier = Modifier.padding(start = 4.dp, top = 3.dp),
                        )
                    }
                } else if (isSystem) {
                    Column(
                        Modifier.fillMaxWidth().padding(vertical = 5.dp).clip(RoundedCornerShape(12.dp))
                            .background(Sand.copy(alpha = 0.55f))
                            .clickable { openMessage = if (opened) null else mid }
                            .padding(horizontal = 12.dp, vertical = 10.dp),
                    ) {
                        Text(nameLine, style = WeilanType.Caption)
                        Text(text, style = WeilanType.NarrativeSoft, modifier = Modifier.padding(top = 3.dp))
                        if (opened) actions()
                    }
                } else {
                    val bubbleColor = if (isPlayer) TealSoft else Surface
                    val borderColor = if (isPlayer) Color(0xFFB6D8D0) else Line
                    val shape = RoundedCornerShape(
                        topStart = 16.dp, topEnd = 16.dp,
                        bottomStart = if (isPlayer) 16.dp else 4.dp,
                        bottomEnd = if (isPlayer) 4.dp else 16.dp,
                    )
                    Box(
                        Modifier.fillMaxWidth().padding(vertical = 6.dp),
                        contentAlignment = if (isPlayer) Alignment.CenterEnd else Alignment.CenterStart,
                    ) {
                        Column(
                            Modifier.fillMaxWidth(0.90f),
                            horizontalAlignment = if (isPlayer) Alignment.End else Alignment.Start,
                        ) {
                            Text(
                                nameLine, style = WeilanType.Caption,
                                modifier = Modifier.padding(horizontal = 4.dp, vertical = 2.dp),
                            )
                            Box(
                                Modifier.clip(shape).background(bubbleColor).border(1.dp, borderColor, shape)
                                    .clickable { openMessage = if (opened) null else mid }
                                    .padding(horizontal = 14.dp, vertical = 11.dp),
                            ) {
                                Column {
                                    Text(text, style = WeilanType.Bubble)
                                    if (opened) actions()
                                    else Text(
                                        "点按消息可编辑、分支或删除", style = WeilanType.Caption,
                                        color = Muted.copy(alpha = 0.65f), modifier = Modifier.padding(top = 6.dp),
                                    )
                                }
                            }
                        }
                    }
                }
            }
            Spacer(Modifier.height(12.dp))
        }

        // 候选底部弹层：未提交前只读候选，不写世界状态；采用后才刷新消息与世界视图。
        if (state.draftId != null) {
            val rev = state.worldView?.long("rev") ?: 0
            Surface(
                color = Surface,
                shape = RoundedCornerShape(topStart = 24.dp, topEnd = 24.dp),
                shadowElevation = 12.dp,
                border = BorderStroke(1.dp, LineSoft),
            ) {
                Column(Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = 10.dp, bottom = 12.dp)) {
                    Box(
                        Modifier.align(Alignment.CenterHorizontally).width(38.dp).height(4.dp)
                            .clip(RoundedCornerShape(999.dp)).background(Color(0xFFD5C7B2)),
                    )
                    Spacer(Modifier.height(10.dp))
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(
                            if (state.variants.isEmpty()) "正在等待候选…" else "候选 ${state.variantIndex + 1} / ${state.variants.size}",
                            style = WeilanType.SheetTitle, modifier = Modifier.weight(1f),
                        )
                        MetaChip("未提交", tone = "gold")
                    }
                    Text(
                        "左右切换；采用后单事务提交，不可改选。",
                        style = WeilanType.Caption, modifier = Modifier.padding(top = 4.dp, bottom = 10.dp),
                    )
                    val current = state.currentVariant()
                    Box(
                        Modifier.fillMaxWidth().heightIn(min = 56.dp).clip(RoundedCornerShape(16.dp))
                            .background(Paper).border(1.dp, Line, RoundedCornerShape(16.dp))
                            .padding(12.dp),
                    ) {
                        Text(
                            (current?.str("text_display") ?: current?.str("text_raw") ?: "正在生成…").replace('\n', ' '),
                            style = WeilanType.Candidate,
                            maxLines = 5, overflow = TextOverflow.Ellipsis,
                        )
                    }
                    if (state.variants.isNotEmpty()) {
                        Row(
                            Modifier.fillMaxWidth().padding(vertical = 9.dp),
                            horizontalArrangement = Arrangement.Center,
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            state.variants.indices.forEach { i ->
                                val on = i == state.variantIndex
                                Box(
                                    Modifier.padding(horizontal = 2.5.dp).height(6.dp)
                                        .width(if (on) 18.dp else 6.dp)
                                        .clip(RoundedCornerShape(999.dp))
                                        .background(if (on) Teal else Color(0xFFD6C8B3)),
                                )
                            }
                        }
                    } else {
                        Spacer(Modifier.height(9.dp))
                    }
                    Row(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(7.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        SecondaryButton("重生成", enabled = !state.busy, modifier = Modifier.weight(1f)) { state.regenerate() }
                        SecondaryButton("继续写", enabled = !state.busy, modifier = Modifier.weight(1f)) { state.continueSelected() }
                        PrimaryButton(
                            "采用这条",
                            enabled = state.variants.isNotEmpty() && !state.busy,
                            modifier = Modifier.weight(1f),
                        ) { state.commitSelected() }
                    }
                    Row(
                        Modifier.fillMaxWidth().padding(top = 8.dp).horizontalScroll(rememberScrollState()),
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        SmallButton("上一条", enabled = state.variantIndex > 0) { state.prevVariant() }
                        SmallButton("下一条", enabled = state.variantIndex + 1 < state.variants.size) { state.nextVariant() }
                        SmallButton("重试", enabled = state.retryDraftId != null && !state.busy) { state.retryGenerate() }
                        if (state.busy) SmallButton("取消生成") { state.cancelGeneration() }
                        SmallButton("放弃草稿", destructive = true) { state.discardDraft() }
                    }
                    Notice(
                        "状态仍停在 rev $rev。采用候选后才会写入世界；放弃草稿不会留下痕迹。",
                        modifier = Modifier.padding(top = 10.dp),
                    )
                }
            }
        }

        // 输入区固定底部：加号（代入玩家草稿）+ 输入框 + 发送；草稿操作收在下方小入口。
        Surface(color = Paper) {
            Column(Modifier.fillMaxWidth().navigationBarsPadding()) {
                Box(Modifier.fillMaxWidth().height(1.dp).background(LineSoft))
                Column(Modifier.padding(start = 10.dp, end = 10.dp, top = 8.dp, bottom = 10.dp)) {
                    Row(verticalAlignment = Alignment.Bottom) {
                        IconBtn("plus", "代入玩家草稿") { state.impersonate() }
                        Spacer(Modifier.width(8.dp))
                        ComposerInput(
                            value = state.chatInput,
                            onChange = { state.chatInput = it },
                            placeholder = "说点什么，或写一个行动…",
                            modifier = Modifier.weight(1f),
                            maxLines = 4,
                        )
                        Spacer(Modifier.width(8.dp))
                        PrimaryIconButton("send", "发送", enabled = !state.busy) { state.send() }
                    }
                    Text(
                        if (state.busy) "正在生成候选…采用前不会写入世界" else "发送后先出候选；采用前不会写入世界",
                        fontSize = 10.5.sp, lineHeight = 14.sp, color = Muted, textAlign = TextAlign.Center,
                        modifier = Modifier.fillMaxWidth().padding(top = 6.dp),
                    )
                    Row(
                        Modifier.fillMaxWidth().padding(top = 2.dp),
                        horizontalArrangement = Arrangement.Center,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        TextAction("代入玩家（草稿）") { state.impersonate() }
                        if (state.draftId != null) {
                            Text("·", color = Muted, fontSize = 11.sp)
                            TextAction("编辑草稿输入") { state.draftId?.let { state.editDraftInput(state.chatInput) } }
                        }
                    }
                }
            }
        }
    }

    editTarget?.let { (mid, _) ->
        Dialog(
            onDismissRequest = { editTarget = null },
            properties = DialogProperties(usePlatformDefaultWidth = false),
        ) {
            Box(Modifier.fillMaxSize().padding(20.dp), contentAlignment = Alignment.Center) {
                Surface(
                    modifier = Modifier.fillMaxWidth(),
                    color = Surface,
                    shape = RoundedCornerShape(22.dp),
                    shadowElevation = 20.dp,
                    border = BorderStroke(1.dp, LineSoft),
                ) {
                    Column(Modifier.padding(18.dp)) {
                        Text("编辑显示文本", style = WeilanType.DialogTitle)
                        Text(
                            "只改显示文本，不回溯世界状态。",
                            style = WeilanType.Body, modifier = Modifier.padding(top = 4.dp, bottom = 10.dp),
                        )
                        WeilanField(
                            value = draftEdit,
                            onChange = { draftEdit = it },
                            label = "显示文本",
                            minLines = 4, maxLines = 10,
                        )
                        Spacer(Modifier.height(14.dp))
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            SecondaryButton("取消", modifier = Modifier.weight(1f)) { editTarget = null }
                            PrimaryButton("保存", modifier = Modifier.weight(1f)) {
                                state.editMessage(mid, draftEdit)
                                editTarget = null
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun MessageActions(
    visible: Boolean,
    onEdit: () -> Unit,
    onToggle: () -> Unit,
    onCheckpoint: () -> Unit,
    onBranch: () -> Unit,
    onDelete: () -> Unit,
) {
    Row(
        Modifier.padding(top = 9.dp).horizontalScroll(rememberScrollState()),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        SmallButton("编辑显示", onClick = onEdit)
        SmallButton(if (visible) "隐藏上下文" else "恢复上下文", onClick = onToggle)
        SmallButton("检查点", onClick = onCheckpoint)
        SmallButton("分支", onClick = onBranch)
        SmallButton("删除", destructive = true, onClick = onDelete)
    }
}

@Composable
private fun ReadingTopBar(state: WeilanState, onBack: () -> Unit) {
    val cardName = state.cards.firstOrNull { it.str("card_id") == state.sessionMeta?.str("card_id") }?.str("name")
    Surface(color = Paper, modifier = Modifier.statusBarsPadding()) {
        Column {
            Row(
                Modifier.fillMaxWidth().padding(start = 6.dp, end = 10.dp, top = 6.dp, bottom = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                IconBtn("back", "返回故事", onClick = onBack)
                Column(Modifier.weight(1f).padding(start = 4.dp)) {
                    Text(
                        state.title.ifBlank { if (state.sessionId == null) "阅读" else "未命名故事" },
                        style = WeilanType.AppBarTitle,
                        maxLines = 1, overflow = TextOverflow.Ellipsis,
                    )
                    Text(
                        if (state.sessionId != null) {
                            val roleName = cardName?.takeIf { it.isNotBlank() }
                                ?: if (state.cardKind == "world") "世界卡" else "角色卡"
                            "$roleName · 第 ${state.messages.size} 回合 · rev ${state.worldView?.long("rev") ?: 0}"
                        } else "还没有打开故事",
                        style = WeilanType.Caption, maxLines = 1, overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.padding(top = 2.dp),
                    )
                }
                if (state.sessionId != null) {
                    IconBtn("more", "刷新当前故事") { state.refreshCurrent() }
                }
            }
            Box(Modifier.fillMaxWidth().height(1.dp).background(LineSoft))
        }
    }
}

private fun roleLabel(role: String): String = when (role) {
    "player", "user" -> "玩家"
    "character", "assistant" -> "角色"
    "narrator" -> "旁白"
    "comment" -> "批注"
    "system" -> "系统"
    else -> role
}