// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 微澜（Weilan / ZG Kernel）第一方代码
// 本文件：App 外壳——四底栏「故事 / 世界 / 库 / 设置」与全屏阅读页路由。
// 口径：阅读时收起底栏，只留返回与当前故事；世界页、库、设置不抢故事的主线阅读。
package com.weilan.app

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Scaffold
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

internal data class TabItem(val key: String, val label: String)

internal val WeilanMainTabs = listOf(
    TabItem("story", "故事"),
    TabItem("world", "世界"),
    TabItem("library", "库"),
    TabItem("settings", "设置"),
)

/**
 * 顶层导航：主界面 = Scaffold + 四底栏；阅读页 = 全屏推送页。
 * 这里只保存导航状态，不复制业务状态；故事、打开中的故事、草稿与连接配置都来自 WeilanState。
 */
@Composable
internal fun WeilanApp(state: WeilanState) {
    var tab by remember { mutableStateOf("story") }
    var readingOpen by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { state.bootstrap() }

    Box(Modifier.fillMaxSize().background(Paper)) {
        if (readingOpen) {
            ReadingScreen(
                state = state,
                onBack = { readingOpen = false },
                onGoLibrary = { readingOpen = false; tab = "library" },
            )
        } else {
            Scaffold(
                containerColor = Paper,
                // 顶栏/底栏自己处理状态栏与导航栏安全区，避免 Scaffold 重复内缩。
                contentWindowInsets = WindowInsets(0, 0, 0, 0),
                topBar = { WeilanTopBar(state, tab) },
                bottomBar = { WeilanBottomBar(tab) { tab = it } },
            ) { padding ->
                Column(Modifier.fillMaxSize().padding(padding).imePadding()) {
                    state.error?.let { msg -> MessageBanner(msg, ErrorBg, ErrorInk) { state.clearMessage() } }
                    state.info?.let { msg -> MessageBanner(msg, InfoBg, InfoInk) { state.clearMessage() } }
                    Box(Modifier.weight(1f).fillMaxWidth()) {
                        when (tab) {
                            "story" -> StoryHomeScreen(
                                state = state,
                                onOpenReading = { readingOpen = true },
                                onGoLibrary = { tab = "library" },
                            )
                            "world" -> WorldScreen(state, onGoLibrary = { tab = "library" })
                            "library" -> LibraryScreen(state, onStarted = { readingOpen = true })
                            else -> SettingsScreen(state)
                        }
                    }
                }
            }
            SystemWidget(state, onOpenWorld = { tab = "world" })
        }
    }
}

@Composable
private fun WeilanTopBar(state: WeilanState, tab: String) {
    val subtitle = when (tab) {
        "story" -> if (state.sessionId != null) {
            "${state.title.ifBlank { "未命名故事" }} · ${if (state.cardKind == "world") "世界卡" else "角色卡"}"
        } else "选一张卡开始故事，或接着上一段阅读"
        "world" -> "由微澜维护 · 时间、地点、事件与离线补算"
        "library" -> "角色卡、世界书、提示词、人物都可以点开微调"
        else -> "模型连接、外观主题、备份与关于"
    }
    Surface(color = Paper, modifier = Modifier.statusBarsPadding()) {
        Column {
            Row(
                Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = 10.dp, bottom = 9.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(Modifier.weight(1f)) {
                    Row(verticalAlignment = Alignment.Bottom) {
                        Text("微澜", fontSize = 22.sp, fontWeight = FontWeight.Bold, color = Ink, letterSpacing = 3.sp)
                        Spacer(Modifier.width(6.dp))
                        Text("ZG Kernel", fontSize = 11.sp, color = Muted, letterSpacing = 1.5.sp, modifier = Modifier.padding(bottom = 3.dp))
                    }
                    Text(subtitle, fontSize = 12.sp, color = Muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                if (state.sessionId != null) {
                    MetaChip(if (state.cardKind == "world") "世界卡" else "角色卡", active = true)
                } else {
                    MetaChip("日光纸", active = false)
                }
            }
            Box(Modifier.fillMaxWidth().height(1.dp).background(OutlineSoft))
        }
    }
}

@Composable
private fun WeilanBottomBar(current: String, onSelect: (String) -> Unit) {
    Surface(color = Surface, shadowElevation = 8.dp) {
        Column(Modifier.navigationBarsPadding()) {
            Box(Modifier.fillMaxWidth().height(1.dp).background(OutlineSoft))
            Row(
                Modifier.fillMaxWidth().height(64.dp).padding(horizontal = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                WeilanMainTabs.forEach { t ->
                    val selected = current == t.key
                    Column(
                        Modifier.weight(1f).padding(horizontal = 2.dp)
                            .clip(RoundedCornerShape(14.dp))
                            .background(if (selected) TealSoft else Color.Transparent)
                            .clickable { onSelect(t.key) }
                            .padding(vertical = 7.dp),
                        horizontalAlignment = Alignment.CenterHorizontally,
                    ) {
                        NavGlyph(t.key, if (selected) Teal else Muted)
                        Spacer(Modifier.height(3.dp))
                        Text(
                            t.label, fontSize = 11.sp, lineHeight = 14.sp,
                            fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal,
                            color = if (selected) Teal else Muted,
                        )
                    }
                }
            }
        }
    }
}
