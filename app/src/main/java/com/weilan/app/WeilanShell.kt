// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 微澜（Weilan / ZG Kernel）第一方代码
// 本文件：App 外壳——四底栏「故事 / 世界 / 库 / 设置」、分页面头部与全屏阅读页路由。
// 口径：阅读时收起底栏，只留返回与当前故事；故事、世界、库、设置各有自己的头部，不共用同一张大标题。
package com.weilan.app

import androidx.compose.foundation.BorderStroke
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
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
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
                topBar = { WeilanTopBar(state, tab, onGoTab = { tab = it }) },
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
            if (tab != "settings") {
                SystemWidget(state, onOpenWorld = { tab = "world" })
            }
        }
    }
}

@Composable
private fun WeilanTopBar(state: WeilanState, tab: String, onGoTab: (String) -> Unit) {
    Surface(color = Paper, modifier = Modifier.statusBarsPadding()) {
        Column {
            when (tab) {
                "story" -> StoryHeader(
                    hasSession = state.sessionId != null,
                    onRefresh = { state.refreshCurrent() },
                    onGoWorld = { onGoTab("world") },
                    onGoLibrary = { onGoTab("library") },
                )
                "world" -> WorldHeader(state)
                "library" -> LibraryHeader(state)
                else -> SettingsHeader()
            }
            Box(Modifier.fillMaxWidth().height(1.dp).background(LineSoft))
        }
    }
}

/**
 * 故事页头部：右上角三个点收纳本页动作（刷新当前故事 / 世界状态 / 卡与设定）。
 * 不再从右上角跳设置——设置有自己的底栏页签，这里只放故事本身的操作。
 */
@Composable
private fun StoryHeader(
    hasSession: Boolean,
    onRefresh: () -> Unit,
    onGoWorld: () -> Unit,
    onGoLibrary: () -> Unit,
) {
    var menuOpen by remember { mutableStateOf(false) }
    Row(
        Modifier.fillMaxWidth().padding(start = 16.dp, end = 10.dp, top = 8.dp, bottom = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            Modifier.width(32.dp).height(32.dp).clip(RoundedCornerShape(10.dp)).background(Teal),
            contentAlignment = Alignment.Center,
        ) {
            Text("澜", fontFamily = WeilanSerif, fontSize = 17.sp, fontWeight = FontWeight.Bold, color = Color(0xFFF8F2E6))
        }
        Spacer(Modifier.width(9.dp))
        Column(Modifier.weight(1f)) {
            Text("微澜", style = WeilanType.BrandTitle)
            Text("ZG Kernel · 日光纸", style = WeilanType.Meta, letterSpacing = 0.6.sp, modifier = Modifier.padding(top = 3.dp))
        }
        Box {
            IconBtn("more", "故事菜单") { menuOpen = true }
            DropdownMenu(
                expanded = menuOpen,
                onDismissRequest = { menuOpen = false },
                containerColor = Surface,
                shape = RoundedCornerShape(16.dp),
                border = BorderStroke(1.dp, Line),
            ) {
                if (hasSession) {
                    DropdownMenuItem(
                        text = { Text("刷新当前故事", style = WeilanType.UiTitleSmall) },
                        onClick = { menuOpen = false; onRefresh() },
                    )
                }
                DropdownMenuItem(
                    text = { Text("世界状态", style = WeilanType.UiTitleSmall) },
                    onClick = { menuOpen = false; onGoWorld() },
                )
                DropdownMenuItem(
                    text = { Text("卡与设定", style = WeilanType.UiTitleSmall) },
                    onClick = { menuOpen = false; onGoLibrary() },
                )
            }
        }
    }
}

@Composable
private fun WorldHeader(state: WeilanState) {
    val subtitle = if (state.sessionId != null) {
        "${state.title.ifBlank { "未命名故事" }} · 由微澜维护 · 日光纸"
    } else "由微澜维护 · 日光纸"
    Row(
        Modifier.fillMaxWidth().padding(start = 16.dp, end = 14.dp, top = 8.dp, bottom = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text("世界", style = WeilanType.AppBarTitle)
            Text(subtitle, style = WeilanType.Caption, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(top = 2.dp))
        }
        if (state.sessionId != null) {
            MetaChip("rev ${state.worldView?.long("rev") ?: 0}", active = true)
        } else {
            MetaChip("日光纸", active = false)
        }
    }
}

@Composable
private fun LibraryHeader(state: WeilanState) {
    Row(
        Modifier.fillMaxWidth().padding(start = 16.dp, end = 10.dp, top = 8.dp, bottom = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text("库", style = WeilanType.AppBarTitle)
            Text(
                "角色卡 · 世界书 · 提示词 · 人物 · 日光纸",
                style = WeilanType.Caption, maxLines = 1, overflow = TextOverflow.Ellipsis,
                modifier = Modifier.padding(top = 2.dp),
            )
        }
        IconBtn("refresh", "刷新库内容") {
            state.refreshCards()
            state.refreshLorebooks()
            state.refreshPrompt("default")
            state.refreshPersonas()
        }
    }
}

@Composable
private fun SettingsHeader() {
    Column(Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = 8.dp, bottom = 9.dp)) {
        Text("设置", style = WeilanType.AppBarTitle)
        Text("模型连接 · 阅读外观 · 数据 · 关于 · 日光纸", style = WeilanType.Caption, modifier = Modifier.padding(top = 2.dp))
    }
}

@Composable
private fun WeilanBottomBar(current: String, onSelect: (String) -> Unit) {
    Surface(color = Surface, shadowElevation = 6.dp) {
        Column(Modifier.navigationBarsPadding()) {
            Box(Modifier.fillMaxWidth().height(1.dp).background(Line))
            Row(
                Modifier.fillMaxWidth().height(64.dp).padding(horizontal = 8.dp, vertical = 5.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                WeilanMainTabs.forEach { t ->
                    val selected = current == t.key
                    Column(
                        Modifier.weight(1f).padding(horizontal = 2.dp)
                            .clip(RoundedCornerShape(12.dp))
                            .background(if (selected) TealSoft else Color.Transparent)
                            .clickable { onSelect(t.key) }
                            .padding(vertical = 6.dp),
                        horizontalAlignment = Alignment.CenterHorizontally,
                    ) {
                        NavGlyph(t.key, if (selected) Teal else Muted)
                        Spacer(Modifier.height(2.dp))
                        Text(
                            t.label, fontSize = 10.sp, lineHeight = 13.sp,
                            fontWeight = if (selected) FontWeight.Bold else FontWeight.Normal,
                            color = if (selected) Teal else Muted,
                        )
                    }
                }
            }
        }
    }
}