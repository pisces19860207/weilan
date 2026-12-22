// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 微澜（Weilan / ZG Kernel）第一方代码
// 本文件：故事首页（当前故事 + 最近故事）与全屏阅读页（正文、候选区、输入区）。
// 口径：玩家只需要「接着读」或「按卡新开一段」；候选未提交前不写世界状态，提交后下一回合生效。
package com.weilan.app

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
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
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** 故事首页：有当前故事就把它放在最上面，没有就只给一条「从卡开始」的路。 */
@Composable
internal fun StoryHomeScreen(
    state: WeilanState,
    onOpenReading: () -> Unit,
    onGoLibrary: () -> Unit,
) {
    var pendingDelete by remember { mutableStateOf<J.O?>(null) }
    val sessions = state.sessions.sortedByDescending { it.str("created_at").orEmpty() }
    val scroll = rememberScrollState()

    Column(Modifier.fillMaxSize().verticalScroll(scroll).padding(horizontal = 14.dp)) {
        Spacer(Modifier.height(8.dp))
        if (state.sessionId != null) {
            val sid = state.sessionId!!
            val meta = state.sessionMeta
            val cardName = state.cards.firstOrNull { it.str("card_id") == meta?.str("card_id") }?.str("name")
            val bookCount = state.loreBooks.count { it.str("card_id") == meta?.str("card_id") }
            val lastLine = state.messages.lastOrNull()?.str("text")?.replace('\n', ' ')?.take(120).orEmpty()
            WeilanCard(Modifier.fillMaxWidth(), containerColor = Surface, borderColor = Teal.copy(alpha = 0.38f)) {
                Column(Modifier.padding(16.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        MetaChip("当前故事", active = true)
                        Spacer(Modifier.width(8.dp))
                        MetaChip(if (state.cardKind == "world") "世界卡" else "角色卡", active = false)
                        Spacer(Modifier.weight(1f))
                        Text("${state.messages.size} 句已读", fontSize = 12.sp, color = Muted)
                    }
                    Text(
                        state.title.ifBlank { "未命名故事" },
                        fontSize = 22.sp, fontWeight = FontWeight.Bold, color = Ink,
                        maxLines = 2, overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.padding(top = 10.dp),
                    )
                    Text(
                        "来自《${cardName?.ifBlank { "已卸载卡片" } ?: if (meta?.str("card_id").orEmpty().isNotBlank()) "已卸载卡片" else "未绑定卡片"}》 · 世界书 $bookCount 本",
                        fontSize = 13.sp, color = Muted, modifier = Modifier.padding(top = 4.dp),
                    )
                    Text(
                        lastLine.ifBlank { "还没有对白，点「继续阅读」写下第一句行动。" },
                        fontSize = 14.sp, color = Ink, lineHeight = 21.sp,
                        maxLines = 2, overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.padding(top = 10.dp),
                    )
                    Row(
                        Modifier.padding(top = 14.dp),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        PrimaryButton("继续阅读", modifier = Modifier.weight(1f), onClick = onOpenReading)
                        SmallButton("刷新") { state.refreshCurrent() }
                    }
                }
            }
        } else {
            WeilanCard(Modifier.fillMaxWidth().padding(top = 6.dp)) {
                Column(Modifier.padding(20.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                    Box(
                        Modifier.width(52.dp).height(52.dp).clip(RoundedCornerShape(18.dp)).background(TealSoft),
                        contentAlignment = Alignment.Center,
                    ) { Text("澜", fontSize = 22.sp, fontWeight = FontWeight.Bold, color = Teal) }
                    Text("从一张卡开始一段故事", fontSize = 18.sp, fontWeight = FontWeight.SemiBold, color = Ink, modifier = Modifier.padding(top = 12.dp))
                    Text(
                        "先去库导入角色卡或世界卡，点开可以改任何字段；准备好后点「用这张卡开始故事」，微澜会带着开场白直接开读。",
                        fontSize = 13.sp, color = Muted, lineHeight = 20.sp,
                        modifier = Modifier.padding(top = 6.dp, bottom = 14.dp),
                    )
                    PrimaryButton("去库选卡", onClick = onGoLibrary)
                }
            }
        }

        SectionTitle("最近的故事", trailing = "${sessions.size} 段")
        if (sessions.isEmpty()) {
            WeilanCard(Modifier.fillMaxWidth(), containerColor = SurfaceMuted) {
                Text(
                    "还没有故事。导入第一张角色卡后，从卡开始即可，不需要先填新建表单。",
                    Modifier.padding(14.dp), fontSize = 13.sp, color = Muted, lineHeight = 20.sp,
                )
            }
        }
        sessions.forEach { s ->
            val sid = s.str("session_id") ?: ""
            val isCurrent = sid == state.sessionId
            val linkedCard = state.cards.firstOrNull { it.str("card_id") == s.str("card_id") }?.str("name")
            val kind = if (s.str("card_kind") == "world") "世界卡" else "角色卡"
            val metaLine = listOfNotNull(
                kind,
                linkedCard ?: if (s.str("card_id").orEmpty().isNotBlank()) "卡片已卸载" else null,
                s.str("created_at")?.take(10),
            ).joinToString(" · ")
            WeilanCard(Modifier.fillMaxWidth().padding(vertical = 4.dp), containerColor = if (isCurrent) Color(0xFFF6FBF9) else Surface) {
                Column(Modifier.padding(13.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(
                            s.str("title") ?: "未命名故事", fontWeight = FontWeight.SemiBold, fontSize = 15.sp,
                            color = Ink, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f),
                        )
                        if (isCurrent) {
                            Spacer(Modifier.width(8.dp))
                            MetaChip("当前", active = true)
                        }
                    }
                    Text(metaLine, fontSize = 12.sp, color = Muted, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(top = 4.dp))
                    Row(
                        Modifier.padding(top = 10.dp),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        PrimaryButton(
                            if (isCurrent) "继续阅读" else "打开",
                            modifier = Modifier.weight(1f),
                            onClick = {
                                if (!isCurrent) state.openSession(sid)
                                onOpenReading()
                            },
                        )
                        SmallButton("删除", destructive = true) { pendingDelete = s }
                    }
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

/** 全屏阅读页：顶栏返回、可收起的消息操作、固定候选区与输入区；此页不显示四底栏。 */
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
                        Text("还没有打开故事", fontSize = 17.sp, fontWeight = FontWeight.SemiBold, color = Ink)
                        Text(
                            "去库选一张角色卡或世界卡，点开后就能直接开始或继续阅读。",
                            fontSize = 13.sp, color = Muted, lineHeight = 20.sp,
                            modifier = Modifier.padding(top = 6.dp, bottom = 14.dp),
                        )
                        PrimaryButton("去库选卡", onClick = onGoLibrary)
                    }
                }
            }
            return@Column
        }

        // 状态行：显示微澜的当前动作与已提交进度，不暴露技术术语。
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(Modifier.width(7.dp).height(7.dp).clip(RoundedCornerShape(4.dp)).background(if (state.busy) Clay else Teal))
            Spacer(Modifier.width(7.dp))
            Text(
                if (state.busy) state.statusText else "已提交 · 微澜已记住当前进度",
                fontSize = 12.sp, color = Muted, maxLines = 1, overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            if (state.statusText.isNotBlank() && !state.busy) {
                Text(state.statusText.take(24), fontSize = 11.sp, color = Muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }

        Column(
            Modifier.weight(1f).fillMaxWidth().verticalScroll(listState).padding(horizontal = 12.dp),
        ) {
            if (state.messages.isEmpty()) {
                WeilanCard(Modifier.fillMaxWidth().padding(top = 10.dp), containerColor = SurfaceMuted) {
                    Column(Modifier.padding(16.dp)) {
                        Text("故事还没开始", fontSize = 15.sp, fontWeight = FontWeight.SemiBold, color = Ink)
                        Text(
                            "写下第一句行动或对白；也可以点下方「代入玩家」让微澜先给一句草稿，改完再发送。",
                            fontSize = 13.sp, color = Muted, lineHeight = 20.sp, modifier = Modifier.padding(top = 4.dp),
                        )
                    }
                }
            }
            state.messages.forEach { m ->
                val mid = m.str("message_id") ?: ""
                val role = m.str("role") ?: "assistant"
                val isPlayer = role == "player" || role == "user"
                val visible = m.bool("included_in_context") != false
                val opened = openMessage == mid
                val bubbleColor = when (role) {
                    "player", "user" -> TealSoft
                    "narrator", "comment", "system" -> Sand
                    else -> Surface
                }
                Box(
                    Modifier.fillMaxWidth().padding(vertical = 5.dp),
                    contentAlignment = if (isPlayer) Alignment.CenterEnd else Alignment.CenterStart,
                ) {
                    Column(Modifier.fillMaxWidth(0.94f)) {
                        Text(
                            "${roleLabel(role)}${if (!visible) " · 已隐藏上下文" else ""}",
                            fontSize = 11.sp, color = Muted,
                            modifier = Modifier.padding(horizontal = 4.dp, vertical = 2.dp),
                        )
                        Card(
                            shape = RoundedCornerShape(
                                topStart = 16.dp, topEnd = 16.dp,
                                bottomStart = if (isPlayer) 16.dp else 4.dp,
                                bottomEnd = if (isPlayer) 4.dp else 16.dp,
                            ),
                            colors = CardDefaults.cardColors(containerColor = bubbleColor),
                            border = BorderStroke(1.dp, if (isPlayer) Teal.copy(alpha = 0.28f) else OutlineSoft),
                        ) {
                            Column(Modifier.clickable { openMessage = if (opened) null else mid }.padding(start = 13.dp, end = 13.dp, top = 11.dp, bottom = 9.dp)) {
                                Text(m.str("text") ?: "", fontSize = 15.sp, lineHeight = 23.sp, color = Ink)
                                if (opened) {
                                    Row(
                                        Modifier.padding(top = 8.dp).horizontalScroll(rememberScrollState()),
                                        horizontalArrangement = Arrangement.spacedBy(5.dp),
                                    ) {
                                        SmallButton("编辑显示") { draftEdit = m.str("text") ?: ""; editTarget = mid to (m.str("text") ?: "") }
                                        SmallButton(if (visible) "隐藏上下文" else "恢复上下文") { state.toggleInclusion(mid, !visible) }
                                        SmallButton("检查点") { state.checkpoint(mid) }
                                        SmallButton("分支") { state.branch(mid) }
                                        SmallButton("删除", destructive = true) { state.deleteMessage(mid) }
                                    }
                                } else {
                                    Text("点一下消息可编辑、分支或删除", fontSize = 11.sp, color = Muted, modifier = Modifier.padding(top = 5.dp))
                                }
                            }
                        }
                    }
                }
            }
            Spacer(Modifier.height(10.dp))
        }

        // 候选区：没提交前只显示候选，不写世界状态；采用后才刷新消息与世界视图。
        if (state.draftId != null) {
            Surface(color = Surface, shadowElevation = 4.dp) {
                Column(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        MetaChip("未提交", active = false)
                        Spacer(Modifier.width(8.dp))
                        Text(
                            if (state.variants.isEmpty()) "正在等待候选…" else "候选 ${state.variantIndex + 1}/${state.variants.size}",
                            fontSize = 13.sp, fontWeight = FontWeight.SemiBold, color = Teal, modifier = Modifier.weight(1f),
                        )
                        SmallButton(
                            "采用",
                            enabled = state.variants.isNotEmpty() && !state.busy,
                            selected = state.variants.isNotEmpty() && !state.busy,
                        ) { state.commitSelected() }
                        Spacer(Modifier.width(6.dp))
                        SmallButton("放弃", destructive = true) { state.discardDraft() }
                    }
                    val current = state.currentVariant()
                    if (current != null) {
                        Text(
                            (current.str("text_display") ?: current.str("text_raw") ?: "").replace('\n', ' '),
                            fontSize = 13.sp, color = Ink, maxLines = 2, overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.padding(top = 5.dp),
                        )
                    }
                    Row(
                        Modifier.padding(top = 7.dp).horizontalScroll(rememberScrollState()),
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        SmallButton("◀ 上一条", enabled = state.variantIndex > 0) { state.prevVariant() }
                        SmallButton("下一条 ▶", enabled = state.variantIndex + 1 < state.variants.size) { state.nextVariant() }
                        SmallButton("重生成", enabled = !state.busy) { state.regenerate() }
                        SmallButton("继续写", enabled = !state.busy) { state.continueSelected() }
                        SmallButton("重试", enabled = state.retryDraftId != null && !state.busy) { state.retryGenerate() }
                        SmallButton("取消生成") { state.cancelGeneration() }
                    }
                }
            }
        }

        // 输入区固定底部：一个输入框 + 发送；草稿相关操作收在小按钮行里。
        Surface(color = Surface, shadowElevation = 8.dp) {
            Column(Modifier.fillMaxWidth().navigationBarsPadding().padding(start = 10.dp, end = 10.dp, top = 8.dp, bottom = 8.dp)) {
                Row(verticalAlignment = Alignment.Bottom) {
                    WeilanField(
                        value = state.chatInput,
                        onChange = { state.chatInput = it },
                        label = "写下行动或对白…",
                        modifier = Modifier.weight(1f),
                        minLines = 1,
                        maxLines = 4,
                    )
                    Spacer(Modifier.width(8.dp))
                    PrimaryButton(
                        if (state.busy) "生成中" else "发送",
                        enabled = !state.busy,
                        onClick = { state.send() },
                    )
                }
                Row(
                    Modifier.padding(top = 6.dp).horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    SmallButton("代入玩家（草稿）") { state.impersonate() }
                    if (state.draftId != null) {
                        SmallButton("编辑草稿输入") { state.draftId?.let { state.editDraftInput(state.chatInput) } }
                    }
                }
            }
        }
    }

    editTarget?.let { (mid, old) ->
        AlertDialog(
            onDismissRequest = { editTarget = null },
            title = { Text("编辑显示文本", fontSize = 18.sp, fontWeight = FontWeight.SemiBold) },
            text = {
                Column {
                    Text("只改显示文本，不回溯世界状态。", fontSize = 12.sp, color = Muted)
                    Spacer(Modifier.height(6.dp))
                    OutlinedTextField(draftEdit, { draftEdit = it }, modifier = Modifier.fillMaxWidth())
                }
            },
            confirmButton = { TextButton(onClick = { state.editMessage(mid, draftEdit); editTarget = null }) { Text("保存", color = Teal) } },
            dismissButton = { TextButton(onClick = { editTarget = null }) { Text("取消", color = Teal) } },
        )
    }
}

@Composable
private fun ReadingTopBar(state: WeilanState, onBack: () -> Unit) {
    Surface(color = Paper, modifier = Modifier.statusBarsPadding()) {
        Column {
            Row(
                Modifier.fillMaxWidth().padding(start = 10.dp, end = 14.dp, top = 8.dp, bottom = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Row(
                    Modifier.clip(RoundedCornerShape(999.dp)).clickable { onBack() }.padding(horizontal = 8.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text("‹", fontSize = 24.sp, color = Teal, modifier = Modifier.padding(end = 3.dp, bottom = 2.dp))
                    Text("故事", fontSize = 14.sp, color = Teal, fontWeight = FontWeight.Medium)
                }
                Column(Modifier.weight(1f).padding(start = 4.dp)) {
                    Text(
                        state.title.ifBlank { if (state.sessionId == null) "阅读" else "未命名故事" },
                        fontSize = 17.sp, fontWeight = FontWeight.SemiBold, color = Ink,
                        maxLines = 1, overflow = TextOverflow.Ellipsis,
                    )
                    Text(
                        if (state.sessionId != null) "${if (state.cardKind == "world") "世界卡" else "角色卡"} · 第 ${state.epoch} 段" else "还没有打开故事",
                        fontSize = 12.sp, color = Muted, maxLines = 1, overflow = TextOverflow.Ellipsis,
                    )
                }
                if (state.sessionId != null) {
                    SmallButton("刷新") { state.refreshCurrent() }
                }
            }
            Box(Modifier.fillMaxWidth().height(1.dp).background(OutlineSoft))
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
