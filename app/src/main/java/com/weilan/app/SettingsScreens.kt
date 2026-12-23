// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 微澜（Weilan / ZG Kernel）第一方代码
// 本文件：设置页及其子页——模型连接、外观主题、备份恢复、系统与关于/许可。
// 口径：设置不参与剧情；玩家配置集中在连接档案和本机加密保存的 API 密钥，主题兼容酒馆声明式主题包但不执行 CSS/JS。
package com.weilan.app

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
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
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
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
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** 设置首页：模型连接、阅读外观、数据、系统与关于四组卡片；低频配置不占主流程。 */
@Composable
internal fun SettingsScreen(state: WeilanState) {
    var page by remember { mutableStateOf<String?>(null) }
    when (page) {
        "connections" -> ConnectionsScreen(state) { page = null }
        "themes" -> ThemesScreen(state) { page = null }
        "backup" -> BackupScreen(state) { page = null }
        "system" -> SystemScreen(state, onOpenLicenses = { page = "licenses" }) { page = null }
        "licenses" -> LicenseScreen { page = "system" }
        else -> SettingsHome(state) { page = it }
    }
}

@Composable
private fun SettingsHome(state: WeilanState, onOpen: (String) -> Unit) {
    val conn = state.connections.firstOrNull()
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 14.dp)) {
        Spacer(Modifier.height(8.dp))
        SettingGroup("模型连接") {
            SettingRow(
                icon = "link",
                title = conn?.str("name")?.ifBlank { null } ?: "还没有模型连接",
                subtitle = if (conn != null) {
                    "${conn.str("api_base").orEmpty().take(28)} · ${conn.str("model").orEmpty()}"
                } else "配置模型接口（Chat Completions / Responses / Messages）；API 密钥加密保存在本机",
                trailing = { if (conn != null) MetaChip("已配置", active = true) else MetaChip("未配置", warn = true) },
                onClick = { onOpen("connections") },
            )
            SettingRow(
                icon = "plus",
                title = "管理连接档案",
                subtitle = "地址、模型、API Key 只存在本机",
                onClick = { onOpen("connections") },
            )
        }
        SettingGroup("阅读外观") {
            SettingRow(
                icon = "theme",
                title = "日光纸",
                subtitle = "暖纸底 · 深墨字 · 强光下仍清楚",
                trailing = { MetaChip("当前", active = true) },
                onClick = { onOpen("themes") },
            )
            ThemeSwatches()
            BodySizePreview()
            SettingRow(
                icon = "themeImport",
                title = "导入主题",
                subtitle = "兼容 SillyTavern CSS；只映射颜色与字体，不执行 JS",
                onClick = { onOpen("themes") },
            )
        }
        SettingGroup("数据") {
            SettingRow(
                icon = "download",
                title = "导出备份",
                subtitle = "当前故事聊天记录或整包备份（不含密钥）",
                onClick = { onOpen("backup") },
            )
            SettingRow(
                icon = "upload",
                title = "导入备份",
                subtitle = "从系统文件选择器恢复备份；覆盖前会先列出冲突项",
                onClick = { onOpen("backup") },
            )
            SettingRow(
                icon = "storage",
                title = "存储占用",
                subtitle = "本机 · 由系统管理（卡、世界书、会话、设置）",
                onClick = { onOpen("backup") },
            )
        }
        SettingGroup("系统与关于") {
            SettingRow(
                icon = "system",
                title = "系统与关于",
                subtitle = "系统挂件、内核契约版本与关于信息",
                onClick = { onOpen("system") },
            )
            SettingRow(
                icon = "license",
                title = "许可与第三方声明",
                subtitle = "安装包内随附的第一方许可与第三方依赖正文",
                onClick = { onOpen("licenses") },
            )
        }
        Notice(
            "微澜不运行任意脚本或 DOM 扩展；导入卡与主题只读取声明式字段。",
            modifier = Modifier.padding(top = 2.dp),
        )
        Text(
            "微澜 Weilan · 第一方代码保留所有权利；第三方依赖与许可证统一登记在仓库 licenses/ 与安装包内。",
            style = WeilanType.Meta, modifier = Modifier.padding(top = 8.dp, bottom = 28.dp),
        )
    }
}

@Composable
private fun SettingGroup(label: String, content: @Composable () -> Unit) {
    Column(Modifier.fillMaxWidth().padding(bottom = 12.dp)) {
        Text(
            label, fontSize = 10.5.sp, lineHeight = 15.sp, color = Muted,
            fontWeight = FontWeight.Bold, letterSpacing = 0.6.sp,
            modifier = Modifier.padding(start = 2.dp, bottom = 6.dp),
        )
        WeilanCard(Modifier.fillMaxWidth()) {
            Column {
                content()
            }
        }
    }
}

@Composable
private fun SettingRow(
    icon: String,
    title: String,
    subtitle: String,
    trailing: (@Composable () -> Unit)? = null,
    onClick: (() -> Unit)? = null,
) {
    Row(
        Modifier.fillMaxWidth().let { m -> if (onClick != null) m.clickable { onClick() } else m }
            .padding(horizontal = 11.dp, vertical = 11.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            Modifier.size(28.dp).clip(RoundedCornerShape(9.dp)).background(Paper),
            contentAlignment = Alignment.Center,
        ) { LineGlyph(icon, InkSoft, Modifier.size(16.dp)) }
        Spacer(Modifier.width(10.dp))
        Column(Modifier.weight(1f)) {
            Text(title, fontSize = 13.sp, lineHeight = 18.sp, fontWeight = FontWeight.SemiBold, color = Ink, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(subtitle, style = WeilanType.Meta, maxLines = 2, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(top = 2.dp))
        }
        if (trailing != null) {
            Spacer(Modifier.width(8.dp))
            trailing()
        }
        if (onClick != null) {
            Spacer(Modifier.width(6.dp))
            LineGlyph("arrow", Color(0xFFA89B89), Modifier.size(15.dp))
        }
    }
}

@Composable
private fun ThemeSwatches() {
    val colors = listOf(Paper, Color(0xFFF3EFE6), Color(0xFFE9EFEA), Color(0xFF2B2723))
    Row(
        Modifier.fillMaxWidth().padding(start = 49.dp, end = 12.dp, bottom = 11.dp),
        horizontalArrangement = Arrangement.spacedBy(7.dp),
    ) {
        colors.forEachIndexed { index, color ->
            Box(
                Modifier.weight(1f).height(34.dp).clip(RoundedCornerShape(10.dp)).background(color)
                    .border(if (index == 0) 2.dp else 1.dp, if (index == 0) Teal else LineSoft, RoundedCornerShape(10.dp)),
                contentAlignment = Alignment.TopEnd,
            ) {
                if (index == 0) {
                    Text("✓", color = Teal, fontSize = 10.sp, fontWeight = FontWeight.Bold, modifier = Modifier.padding(4.dp))
                }
            }
        }
    }
}

@Composable
private fun BodySizePreview() {
    Column(Modifier.fillMaxWidth().padding(start = 49.dp, end = 12.dp, bottom = 11.dp)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Text("正文大小", style = WeilanType.Caption, modifier = Modifier.weight(1f))
            Text("偏大 · 15sp", style = WeilanType.Caption)
        }
        Canvas(Modifier.fillMaxWidth().padding(top = 8.dp).height(16.dp)) {
            val cy = size.height / 2f
            drawLine(Line, Offset(0f, cy), Offset(size.width, cy), strokeWidth = 4.dp.toPx())
            drawLine(Teal, Offset(0f, cy), Offset(size.width * 0.58f, cy), strokeWidth = 4.dp.toPx())
            drawCircle(Teal, radius = 7.dp.toPx(), center = Offset(size.width * 0.58f, cy))
            drawCircle(Color.White, radius = 3.dp.toPx(), center = Offset(size.width * 0.58f, cy))
        }
        Text(
            "正文 15sp · 行高约 1.9；阳光下可读基线，主题包不覆盖此基线。",
            style = WeilanType.Meta, modifier = Modifier.padding(top = 5.dp),
        )
    }
}

@Composable
private fun SettingsSubHeader(title: String, subtitle: String, onBack: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().padding(top = 6.dp, bottom = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        IconBtn("back", "返回设置", onClick = onBack)
        Spacer(Modifier.width(4.dp))
        Column(Modifier.weight(1f)) {
            Text(title, style = WeilanType.AppBarTitle)
            Text(subtitle, style = WeilanType.Caption, maxLines = 2, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(top = 2.dp))
        }
    }
}

// ------------------------------ 模型连接 ------------------------------

@Composable
private fun ConnectionsScreen(state: WeilanState, onBack: () -> Unit) {
    var id by remember { mutableStateOf("") }
    var name by remember { mutableStateOf("") }
    var base by remember { mutableStateOf("https://api.openai.com/v1") }
    var model by remember { mutableStateOf("") }
    var ctx by remember { mutableStateOf("8192") }
    var maxOut by remember { mutableStateOf("1024") }
    var secretRef by remember { mutableStateOf("main") }
    var temp by remember { mutableStateOf("") }
    var protocol by remember { mutableStateOf(LlmProtocol.OPENAI_CHAT) }
    var bind by remember { mutableStateOf(true) }
    var pendingDelete by remember { mutableStateOf<J.O?>(null) }
    var pendingSecretDelete by remember { mutableStateOf<String?>(null) }

    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 14.dp)) {
        SettingsSubHeader("模型连接", "密钥按 secret_ref 加密保存在本机，重启/换游戏/换会话都有效，直到你主动更换或删除", onBack)
        WeilanCard(Modifier.fillMaxWidth(), containerColor = InfoBg, borderColor = Teal.copy(alpha = 0.28f)) {
            Text(
                "云端接口要求 https，本地回环地址可用 http。默认 OpenAI Chat Completions（兼容 DeepSeek、Kimi、通义、Gemini 兼容端等），也可切到 OpenAI Responses 或 Anthropic Messages 原生协议。保存后点「测试连接」确认模型可用；新连接会绑定到当前故事，只影响下一回合。",
                Modifier.padding(13.dp), fontSize = 12.sp, color = InfoInk, lineHeight = 18.sp,
            )
        }
        SectionTitle("连接档案（${state.connections.size}）", trailing = "")
        if (state.connections.isEmpty()) {
            WeilanCard(Modifier.fillMaxWidth(), containerColor = SurfaceMuted) {
                Text("还没有连接档案。填写下方表单并保存一个即可。", Modifier.padding(14.dp), fontSize = 13.sp, color = Muted)
            }
        }
        state.connections.forEach { p ->
            val pid = p.str("profile_id") ?: ""
            WeilanCard(Modifier.fillMaxWidth().padding(vertical = 3.dp)) {
                Column(Modifier.padding(13.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(p.str("name") ?: "未命名连接", fontWeight = FontWeight.SemiBold, fontSize = 15.sp, color = Ink, modifier = Modifier.weight(1f))
                        MetaChip("secret: ${p.str("secret_ref") ?: "无"}")
                    }
                    Text(
                        "${LlmProtocol.label(p.str("protocol"))} · ${p.str("api_base").orEmpty()} · model=${p.str("model").orEmpty()} · ctx=${p.long("context_window")} · max=${p.long("max_output_tokens")}",
                        fontSize = 12.sp, color = Muted, lineHeight = 17.sp, modifier = Modifier.padding(top = 5.dp),
                    )
                    Row(
                        Modifier.padding(top = 9.dp).horizontalScroll(rememberScrollState()),
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        SmallButton("载入编辑") {
                            id = pid
                            name = p.str("name") ?: ""
                            base = p.str("api_base") ?: ""
                            model = p.str("model") ?: ""
                            ctx = (p.long("context_window") ?: 8192L).toString()
                            maxOut = (p.long("max_output_tokens") ?: 1024L).toString()
                            secretRef = p.str("secret_ref") ?: ""
                            temp = p.num("temperature")?.toString() ?: ""
                            protocol = LlmProtocol.normalize(p.str("protocol"))
                        }
                        SmallButton("测试连接") { state.testConnection(p.str("api_base") ?: "", p.str("model") ?: "", p.str("secret_ref") ?: "", LlmProtocol.normalize(p.str("protocol"))) }
                        SmallButton("删除", destructive = true) { pendingDelete = p }
                    }
                }
            }
        }
        if (state.profileTestResult.isNotBlank()) {
            Text("测试结果：${state.profileTestResult}", fontSize = 12.sp, color = Teal, modifier = Modifier.padding(vertical = 6.dp))
        }

        SectionTitle("编辑 / 新建档案")
        WeilanField(id, { id = it }, "profile_id", singleLine = true)
        Spacer(Modifier.height(8.dp))
        WeilanField(name, { name = it }, "显示名", singleLine = true)
        Spacer(Modifier.height(8.dp))
        Text("连接协议", style = WeilanType.Caption, modifier = Modifier.padding(start = 2.dp, bottom = 4.dp))
        PillTabs(
            listOf(
                LlmProtocol.OPENAI_CHAT to "Chat Completions",
                LlmProtocol.OPENAI_RESPONSES to "Responses",
                LlmProtocol.ANTHROPIC_MESSAGES to "Messages",
            ),
            protocol,
        ) { next ->
            val knownDefaults = setOf("", "https://api.openai.com/v1", "https://api.anthropic.com/v1")
            if (base.trim() in knownDefaults) {
                base = if (next == LlmProtocol.ANTHROPIC_MESSAGES) "https://api.anthropic.com/v1" else "https://api.openai.com/v1"
            }
            protocol = next
        }
        Text(
            "Chat Completions 兼容面最广（DeepSeek / Kimi / 通义 / Gemini 兼容端）；Responses 是 OpenAI 新接口；Messages 是 Claude 原生接口（api_base 填到 /v1）。",
            style = WeilanType.Caption, lineHeight = 17.sp,
            modifier = Modifier.padding(bottom = 8.dp),
        )
        WeilanField(base, { base = it }, "api_base（云端必须 https；本地回环可 http）", singleLine = true, placeholder = "https://api.openai.com/v1")
        Spacer(Modifier.height(8.dp))
        WeilanField(model, { model = it }, "model", singleLine = true, placeholder = "例如 deepseek-flash")
        Spacer(Modifier.height(8.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            WeilanField(ctx, { ctx = it }, "context_window", Modifier.weight(1f), singleLine = true)
            WeilanField(maxOut, { maxOut = it }, "max_output_tokens", Modifier.weight(1f), singleLine = true)
            WeilanField(temp, { temp = it }, "temperature", Modifier.weight(1f), singleLine = true, placeholder = "可选")
        }
        Spacer(Modifier.height(8.dp))
        WeilanField(secretRef, { secretRef = it }, "secret_ref（引用名，不是密钥本身）", singleLine = true)
        Spacer(Modifier.height(10.dp))
        SmallButton(if (bind) "保存后绑定当前故事：开" else "保存后绑定当前故事：关", selected = bind) { bind = !bind }
        Spacer(Modifier.height(10.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            PrimaryButton("保存档案", enabled = !state.busy, modifier = Modifier.weight(1f), onClick = {
                state.saveConnection(id, name, base, model, ctx.toIntOrNull() ?: 8192, maxOut.toIntOrNull() ?: 1024, secretRef, temp, bind, protocol)
            })
            SmallButton("刷新") { state.refreshConnections() }
            SmallButton("清空表单") {
                id = ""; name = ""; model = ""; temp = ""
            }
        }

        SectionTitle("API 密钥（全局 · 加密保存在本机）")
        WeilanCard(Modifier.fillMaxWidth(), containerColor = SurfaceMuted) {
            Column(Modifier.padding(13.dp)) {
                Text(
                    "密钥按「密钥引用名（secret_ref）」加密保存在本机，重启 App、换游戏、换会话都一直有效，直到你在这里更换或删除。密钥不进日志、不进导出备份；下方填写的是「${secretRef.ifBlank { "secret_ref" }}」对应的真实密钥。",
                    fontSize = 12.sp, color = Muted, lineHeight = 18.sp,
                )
                Spacer(Modifier.height(8.dp))
                WeilanField(
                    value = state.apiKeyInput,
                    onChange = { state.apiKeyInput = it },
                    label = "API 密钥",
                    singleLine = true,
                    placeholder = "粘贴密钥（保存后长期有效）",
                )
                Spacer(Modifier.height(8.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    PrimaryButton("保存 / 更换密钥", onClick = { state.saveSecret(secretRef, state.apiKeyInput) })
                    SmallButton("清除输入") { state.apiKeyInput = "" }
                }
                val missingRefs = state.connections
                    .mapNotNull { it.str("secret_ref")?.takeIf { r -> r.isNotBlank() } }
                    .distinct()
                    .filter { it !in state.secretRefs }
                if (missingRefs.isNotEmpty()) {
                    Text(
                        "尚未保存密钥的引用：${missingRefs.joinToString("、")}",
                        fontSize = 12.sp, color = Clay, modifier = Modifier.padding(top = 8.dp),
                    )
                }
                if (state.secretRefs.isEmpty()) {
                    Text("已保存密钥：无", fontSize = 12.sp, color = Muted, modifier = Modifier.padding(top = 8.dp))
                } else {
                    Text("已保存密钥的引用：", fontSize = 12.sp, color = Muted, modifier = Modifier.padding(top = 8.dp))
                    state.secretRefs.forEach { ref ->
                        Row(Modifier.fillMaxWidth().padding(top = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                            Text("「$ref」", fontSize = 12.sp, color = Ink, modifier = Modifier.weight(1f))
                            SmallButton("删除密钥", destructive = true) { pendingSecretDelete = ref }
                        }
                    }
                }
            }
        }
        Spacer(Modifier.height(28.dp))
    }

    pendingSecretDelete?.let { ref ->
        ConfirmDialog(
            title = "删除密钥「$ref」？",
            message = "删除后，使用这个密钥引用的连接档案在重新填写密钥前无法调用模型；连接档案、故事、卡和世界书不受影响。",
            confirmLabel = "删除密钥",
            destructive = true,
            onConfirm = {
                pendingSecretDelete = null
                state.deleteSecret(ref)
            },
            onDismiss = { pendingSecretDelete = null },
        )
    }

    pendingDelete?.let { p ->
        ConfirmDialog(
            title = "删除连接「${p.str("name") ?: p.str("profile_id") ?: ""}」？",
            message = "只删除这条连接档案，不会删除故事、卡或世界书。若当前故事正绑定它，需要重新指定连接。",
            confirmLabel = "确认删除",
            destructive = true,
            onConfirm = {
                pendingDelete = null
                state.deleteConnection(p.str("profile_id") ?: "")
            },
            onDismiss = { pendingDelete = null },
        )
    }
}

// ------------------------------ 外观主题 ------------------------------

@Composable
private fun ThemesScreen(state: WeilanState, onBack: () -> Unit) {
    val ctx = LocalContext.current
    var themeJson by remember { mutableStateOf("") }
    val openTheme = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri != null) {
            val text = runCatching {
                ctx.contentResolver.openInputStream(uri)?.bufferedReader(Charsets.UTF_8)?.use { it.readText() }
            }.getOrNull()
            if (text != null) themeJson = text else state.error = "读取主题文件失败"
        }
    }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 14.dp)) {
        SettingsSubHeader("外观主题", "默认日光纸为亮底高对比；主题包只做声明式 token 与素材替换", onBack)
        WeilanCard(Modifier.fillMaxWidth(), containerColor = InfoBg, borderColor = Teal.copy(alpha = 0.28f)) {
            Column(Modifier.padding(13.dp)) {
                Text("日光纸（默认）", fontSize = 14.sp, fontWeight = FontWeight.SemiBold, color = InfoInk)
                Text(
                    "当前界面保持日光纸（默认）。已登记主题：${state.activeTheme?.ifBlank { "无" } ?: "无"}。主题包只保存声明式 token 与素材，不改写角色卡、世界书或提示词，也不会覆盖默认的高对比与字号基线。",
                    fontSize = 12.sp, color = InfoInk, lineHeight = 18.sp, modifier = Modifier.padding(top = 4.dp),
                )
            }
        }
        SectionTitle("导入主题包")
        Text(
            "支持酒馆风格的声明式主题 JSON（颜色/字体/素材 token）；不执行 CSS/JS。可粘贴内容，或从文件选择 theme.json。",
            fontSize = 12.sp, color = Muted, lineHeight = 18.sp, modifier = Modifier.padding(bottom = 6.dp),
        )
        WeilanField(
            value = themeJson, onChange = { themeJson = it }, label = "theme.json 内容",
            minLines = 5, maxLines = 10, placeholder = "粘贴主题包 JSON…",
        )
        Spacer(Modifier.height(9.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            PrimaryButton("导入主题", enabled = !state.busy && themeJson.isNotBlank(), modifier = Modifier.weight(1f), onClick = {
                runCatching { state.importThemeJson(themeJson) }.onFailure { state.error = "主题 JSON 非法" }
            })
            SmallButton("选主题文件") { openTheme.launch(arrayOf("*/*")) }
            SmallButton("刷新") { state.refreshThemes() }
        }
        SectionTitle("已装主题（${state.themes.size}）", trailing = "当前：${state.activeTheme ?: "默认"}")
        if (state.themes.isEmpty()) {
            WeilanCard(Modifier.fillMaxWidth(), containerColor = SurfaceMuted) {
                Text("目前只有默认日光纸，还没有导入额外主题包。", Modifier.padding(14.dp), fontSize = 13.sp, color = Muted)
            }
        }
        state.themes.forEach { t ->
            val tid = t.str("theme_id") ?: ""
            val active = state.activeTheme == tid
            WeilanCard(
                Modifier.fillMaxWidth().padding(vertical = 3.dp),
                borderColor = if (active) Teal.copy(alpha = 0.5f) else OutlineSoft,
            ) {
                Column(Modifier.padding(13.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(
                            t.str("name") ?: "未命名主题", fontWeight = FontWeight.SemiBold, fontSize = 15.sp,
                            color = Ink, modifier = Modifier.weight(1f),
                        )
                        MetaChip(if (active) "使用中" else "v${t.str("version") ?: "?"}", active = active)
                    }
                    Text("theme_id=$tid · extends=${t.str("extends")?.ifBlank { "无" } ?: "无"}", fontSize = 12.sp, color = Muted, modifier = Modifier.padding(top = 4.dp))
                    Row(Modifier.padding(top = 9.dp), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        SmallButton(if (active) "当前主题" else "设为当前主题") { state.applyTheme(tid) }
                        SmallButton("移除", destructive = true) { state.removeTheme(tid) }
                    }
                }
            }
        }
        Spacer(Modifier.height(28.dp))
    }
}

// ------------------------------ 备份与恢复 ------------------------------

@Composable
private fun BackupScreen(state: WeilanState, onBack: () -> Unit) {
    val ctx = LocalContext.current
    var pendingContent by remember { mutableStateOf("") }
    var pendingName by remember { mutableStateOf("weilan-export.json") }
    val saver = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { uri: Uri? ->
        if (uri != null) {
            val ok = runCatching {
                ctx.contentResolver.openOutputStream(uri)?.use { it.write(pendingContent.toByteArray(Charsets.UTF_8)) }
            }.isSuccess
            state.info = if (ok) "已通过系统文件选择器保存" else "保存失败：无法写入所选文件"
        }
    }
    val openBackup = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri != null) {
            val text = runCatching {
                ctx.contentResolver.openInputStream(uri)?.bufferedReader(Charsets.UTF_8)?.use { it.readText() }
            }.getOrNull()
            if (text != null) state.importBackupContent(text) else state.error = "读取备份文件失败"
        }
    }

    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 14.dp)) {
        SettingsSubHeader("备份与恢复", "导出只涉及你主动点击的文件；API 密钥不会进入备份", onBack)
        SectionTitle("导出当前故事聊天")
        WeilanCard(Modifier.fillMaxWidth()) {
            Column(Modifier.padding(13.dp)) {
                Text(
                    "为当前故事生成可读的 JSONL 或 TXT 文件；如果没有打开故事，会提示先生成失败报告。",
                    fontSize = 12.sp, color = Muted, lineHeight = 18.sp,
                )
                Row(Modifier.padding(top = 9.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    SmallButton("生成 JSONL") { state.exportChat("jsonl") }
                    SmallButton("生成 TXT") { state.exportChat("txt") }
                }
            }
        }
        SectionTitle("整包备份 / 恢复")
        WeilanCard(Modifier.fillMaxWidth()) {
            Column(Modifier.padding(13.dp)) {
                Text(
                    "整包备份含角色卡、世界书、提示词、连接（不含密钥）与故事存档；恢复会合并/覆盖到当前安装，请先做一次备份。",
                    fontSize = 12.sp, color = Muted, lineHeight = 18.sp,
                )
                Row(Modifier.padding(top = 9.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    SmallButton("生成整包备份") { state.exportBackup() }
                    SmallButton("从文件恢复备份") { openBackup.launch(arrayOf("*/*")) }
                }
            }
        }
        if (state.lastExportName.isNotBlank()) {
            SectionTitle("上次导出")
            WeilanCard(Modifier.fillMaxWidth(), containerColor = SurfaceMuted) {
                Column(Modifier.padding(13.dp)) {
                    Text("${state.lastExportName} · ${state.lastExportContent.length} 字符", fontSize = 13.sp, color = Ink, fontWeight = FontWeight.Medium)
                    Spacer(Modifier.height(8.dp))
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        PrimaryButton("通过系统文件选择器保存", onClick = {
                            pendingContent = state.lastExportContent
                            pendingName = state.lastExportName
                            saver.launch(pendingName)
                        })
                        SmallButton("清空导出缓存") { state.clearExportCache() }
                    }
                }
            }
        }
        if (state.info?.contains("导出") == true || state.info?.contains("备份") == true) {
            Text(state.info ?: "", fontSize = 12.sp, color = Teal, modifier = Modifier.padding(top = 6.dp))
        }
        Spacer(Modifier.height(28.dp))
    }
}

// ------------------------------ 系统与关于 / 许可 ------------------------------

@Composable
private fun SystemScreen(state: WeilanState, onOpenLicenses: () -> Unit, onBack: () -> Unit) {
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 14.dp)) {
        SettingsSubHeader("系统与关于", "系统挂件、内核契约与许可信息", onBack)
        SectionTitle("系统挂件（App 内）")
        WeilanCard(Modifier.fillMaxWidth()) {
            Column(Modifier.padding(14.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text("事件自动弹出", fontSize = 14.sp, fontWeight = FontWeight.SemiBold, color = Ink, modifier = Modifier.weight(1f))
                    SmallButton(if (state.widgetAutoPopup) "已开启" else "已关闭", selected = state.widgetAutoPopup) {
                        state.widgetAutoPopup = !state.widgetAutoPopup
                    }
                }
                Text(
                    "挂件只在微澜 App 内显示，不是系统悬浮窗。它按当前故事与时间线隔离，按事件编号去重；挂件按钮只登记你的选择，由微澜校验结算。",
                    fontSize = 12.sp, color = Muted, lineHeight = 18.sp, modifier = Modifier.padding(top = 6.dp),
                )
            }
        }
        SectionTitle("关于微澜")
        WeilanCard(Modifier.fillMaxWidth()) {
            Column(Modifier.padding(14.dp)) {
                Text("微澜 Weilan", fontSize = 16.sp, fontWeight = FontWeight.Bold, color = Ink)
                Text("由微澜维护的 Android 互动叙事 App", fontSize = 13.sp, color = Muted, modifier = Modifier.padding(top = 3.dp))
                Spacer(Modifier.height(10.dp))
                Text("微澜内核契约版本：${state.client.version()}", fontSize = 13.sp, color = Ink)
                Text("本地存储：微澜内核 SQLite（唯一事实权威）", fontSize = 12.sp, color = Muted, modifier = Modifier.padding(top = 4.dp))
                Text(
                    "第一方代码保留所有权利；第三方依赖与许可证正文统一登记。继续使用即表示你已阅读并同意仓库中的许可与贡献者条款。",
                    fontSize = 12.sp, color = Muted, lineHeight = 18.sp, modifier = Modifier.padding(top = 8.dp),
                )
                Spacer(Modifier.height(10.dp))
                PrimaryButton("查看开源许可与声明", onClick = onOpenLicenses)
            }
        }
        Spacer(Modifier.height(28.dp))
    }
}

@Composable
private fun LicenseScreen(onBack: () -> Unit) {
    val ctx = LocalContext.current
    val docs = remember {
        listOf(
            Triple("weilan", "微澜许可", "LICENSE-weilan.txt"),
            Triple("third", "第三方声明", "THIRD-PARTY-LICENSES.md"),
            Triple("apache", "Apache-2.0", "Apache-2.0.txt"),
        )
    }
    var selected by remember { mutableStateOf("weilan") }
    var cache by remember { mutableStateOf(mapOf<String, String>()) }
    LaunchedEffect(selected) {
        if (selected !in cache) {
            val name = docs.firstOrNull { it.first == selected }?.third ?: return@LaunchedEffect
            val text = runCatching {
                ctx.assets.open("licenses/$name").bufferedReader(Charsets.UTF_8).use { it.readText() }
            }.getOrElse { "未找到许可文本（assets/licenses/$name）。" }
            cache = cache + (selected to text)
        }
    }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 14.dp)) {
        SettingsSubHeader("许可与声明", "安装包内随附的许可文本，可在设备上直接查阅", onBack)
        SegmentedTabs(docs.map { it.first to it.second }, selected) { selected = it }
        Spacer(Modifier.height(10.dp))
        WeilanCard(Modifier.fillMaxWidth()) {
            SelectionContainer {
                Text(
                    cache[selected] ?: "正在读取许可文本…",
                    Modifier.padding(14.dp), fontSize = 12.sp, color = Ink, lineHeight = 19.sp,
                )
            }
        }
        Spacer(Modifier.height(28.dp))
    }
}
