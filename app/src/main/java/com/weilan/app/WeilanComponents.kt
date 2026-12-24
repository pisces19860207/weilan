// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 微澜（Weilan / ZG Kernel）第一方代码
// 本文件：跨页面复用的 Compose 基础组件、线性图标与 JSON 读取小工具。
// 口径：组件只负责「好读、好点、点开即改」的呈现，不承载业务裁决；业务状态统一由 WeilanState 持有。
package com.weilan.app

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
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
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties

@Composable
internal fun WeilanCard(
    modifier: Modifier = Modifier,
    containerColor: Color = Surface,
    borderColor: Color = Line,
    content: @Composable () -> Unit,
) {
    Card(
        modifier = modifier,
        shape = RoundedCornerShape(18.dp),
        colors = CardDefaults.cardColors(containerColor = containerColor),
        border = BorderStroke(1.dp, borderColor),
        elevation = CardDefaults.cardElevation(defaultElevation = 2.dp),
    ) { content() }
}

/** 故事首页大卡：暖纸渐变 + 右上角淡青圆环，和普通列表卡区分开。 */
@Composable
internal fun WeilanHeroCard(
    modifier: Modifier = Modifier,
    borderColor: Color = Teal.copy(alpha = 0.32f),
    content: @Composable BoxScope.() -> Unit,
) {
    Box(
        modifier
            .shadow(6.dp, RoundedCornerShape(20.dp), clip = false)
            .clip(RoundedCornerShape(20.dp))
            .background(Brush.linearGradient(listOf(Surface, Color(0xFFF5EFE3))))
            .border(1.dp, borderColor, RoundedCornerShape(20.dp)),
    ) {
        Canvas(Modifier.matchParentSize()) {
            val radius = size.width * 0.21f
            drawCircle(
                color = Teal.copy(alpha = 0.07f),
                radius = radius,
                center = Offset(size.width - radius * 0.25f, -radius * 0.2f),
                style = Stroke(width = size.width * 0.065f),
            )
        }
        content()
    }
}

@Composable
internal fun PrimaryButton(
    label: String,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    destructive: Boolean = false,
    onClick: () -> Unit,
) {
    Button(
        onClick = onClick,
        enabled = enabled,
        modifier = modifier.heightIn(min = 46.dp),
        shape = RoundedCornerShape(14.dp),
        contentPadding = PaddingValues(horizontal = 14.dp, vertical = 8.dp),
        colors = ButtonDefaults.buttonColors(
            containerColor = if (destructive) Clay else Teal,
            contentColor = Color.White,
            disabledContainerColor = LineSoft,
            disabledContentColor = Muted,
        ),
    ) {
        Text(label, fontFamily = WeilanSans, fontSize = 13.sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
internal fun SecondaryButton(
    label: String,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    onClick: () -> Unit,
) {
    val bg = if (enabled) Surface else SurfaceMuted
    val fg = if (enabled) InkSoft else Muted.copy(alpha = 0.55f)
    Box(
        modifier
            .heightIn(min = 46.dp)
            .clip(RoundedCornerShape(14.dp))
            .background(bg)
            .border(1.dp, if (enabled) Line else LineSoft, RoundedCornerShape(14.dp))
            .clickable(enabled = enabled) { onClick() }
            .padding(horizontal = 14.dp, vertical = 8.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(label, color = fg, fontSize = 13.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
internal fun SmallButton(
    label: String,
    enabled: Boolean = true,
    selected: Boolean = false,
    destructive: Boolean = false,
    modifier: Modifier = Modifier,
    onClick: () -> Unit,
) {
    val background = when {
        selected -> Teal
        destructive -> ClaySoft
        else -> Surface
    }
    val foreground = when {
        !enabled -> Muted.copy(alpha = 0.55f)
        selected -> Color.White
        destructive -> Clay
        else -> InkSoft
    }
    val borderColor = when {
        !enabled -> LineSoft
        selected -> Teal
        destructive -> Color(0xFFEAC3B4)
        else -> Line
    }
    Box(
        modifier.defaultMinSize(minHeight = 40.dp)
            .clip(RoundedCornerShape(12.dp))
            .background(background)
            .border(1.dp, borderColor, RoundedCornerShape(12.dp))
            .clickable(enabled = enabled) { onClick() }
            .padding(horizontal = 11.dp, vertical = 7.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            label, color = foreground, fontSize = 12.sp, lineHeight = 16.sp,
            fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis,
        )
    }
}

/** 轻量的文字链操作，用于输入栏下方不抢主按钮的次级入口。 */
@Composable
internal fun TextAction(
    label: String,
    color: Color = Teal,
    modifier: Modifier = Modifier,
    onClick: () -> Unit,
) {
    Text(
        label,
        color = color,
        fontSize = 11.sp,
        lineHeight = 16.sp,
        fontWeight = FontWeight.SemiBold,
        modifier = modifier.clickable { onClick() }.padding(horizontal = 4.dp, vertical = 4.dp),
    )
}

/** 输入框：标签放在框外，底色用 Paper，聚焦时变 Surface + 深青描边，贴近日光纸表单。 */
@Composable
internal fun WeilanField(
    value: String,
    onChange: (String) -> Unit,
    label: String,
    modifier: Modifier = Modifier,
    singleLine: Boolean = false,
    minLines: Int = 1,
    maxLines: Int = if (singleLine) 1 else 6,
    placeholder: String = "",
) {
    Column(modifier.fillMaxWidth()) {
        if (label.isNotBlank()) {
            Text(
                label, style = WeilanType.Caption,
                modifier = Modifier.padding(start = 2.dp, bottom = 4.dp),
            )
        }
        OutlinedTextField(
            value = value,
            onValueChange = onChange,
            placeholder = if (placeholder.isBlank()) null else ({
                Text(placeholder, style = WeilanType.Body, color = Muted.copy(alpha = 0.72f), maxLines = 1, overflow = TextOverflow.Ellipsis)
            }),
            modifier = Modifier.fillMaxWidth(),
            singleLine = singleLine,
            minLines = if (singleLine) 1 else minLines,
            maxLines = maxLines,
            textStyle = WeilanType.Body.copy(color = Ink, lineHeight = 21.sp),
            shape = RoundedCornerShape(12.dp),
            colors = OutlinedTextFieldDefaults.colors(
                focusedBorderColor = Teal,
                unfocusedBorderColor = Line,
                focusedContainerColor = Surface,
                unfocusedContainerColor = Paper,
                cursorColor = Teal,
                focusedTextColor = Ink,
                unfocusedTextColor = Ink,
                disabledBorderColor = LineSoft,
                disabledContainerColor = SurfaceMuted,
                disabledTextColor = Muted,
            ),
        )
    }
}

/** 阅读页输入栏的紧凑输入框（不显示外置标签，保持发送按钮在拇指可达处）。 */
@Composable
internal fun ComposerInput(
    value: String,
    onChange: (String) -> Unit,
    placeholder: String,
    modifier: Modifier = Modifier,
    maxLines: Int = 4,
) {
    Box(
        modifier
            .clip(RoundedCornerShape(14.dp))
            .background(Surface)
            .border(1.dp, Line, RoundedCornerShape(14.dp))
            .padding(horizontal = 12.dp, vertical = 10.dp),
    ) {
        if (value.isEmpty()) {
            Text(placeholder, style = WeilanType.Body, color = Muted.copy(alpha = 0.78f), maxLines = 2)
        }
        BasicTextField(
            value = value,
            onValueChange = onChange,
            textStyle = WeilanType.Body.copy(color = Ink),
            cursorBrush = SolidColor(Teal),
            maxLines = maxLines,
            modifier = Modifier.fillMaxWidth().heightIn(min = 21.dp),
        )
    }
}

@Composable
internal fun MessageBanner(text: String, container: Color, content: Color, onDismiss: () -> Unit) {
    Box(Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 6.dp)) {
        Box(
            Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(container)
                .padding(start = 12.dp, end = 4.dp, top = 6.dp, bottom = 6.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(text, color = content, modifier = Modifier.weight(1f), fontSize = 12.sp, lineHeight = 18.sp)
                TextButton(onClick = onDismiss) { Text("关闭", color = content, fontSize = 12.sp) }
            }
        }
    }
}

@Composable
internal fun Notice(
    text: String,
    modifier: Modifier = Modifier,
    tone: String = "neutral",
) {
    val bg = when (tone) {
        "teal" -> TealSoft
        "clay" -> ClaySoft
        "gold" -> GoldSoft
        else -> SurfaceMuted
    }
    val fg = when (tone) {
        "teal" -> TealDeep
        "clay" -> Clay
        "gold" -> Gold
        else -> Muted
    }
    Box(
        modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(bg)
            .padding(horizontal = 11.dp, vertical = 9.dp),
    ) {
        Text(text, fontSize = 11.sp, lineHeight = 18.sp, color = fg)
    }
}

@Composable
internal fun SectionTitle(text: String, trailing: String = "") {
    Row(
        Modifier.fillMaxWidth().padding(top = 15.dp, bottom = 7.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text, style = WeilanType.CaptionStrong, fontSize = 12.sp,
            modifier = Modifier.weight(1f),
        )
        if (trailing.isNotBlank()) {
            Text(trailing, fontSize = 11.sp, color = Teal, fontWeight = FontWeight.Medium)
        }
    }
}

@Composable
internal fun PillTabs(
    options: List<Pair<String, String>>,
    selected: String,
    onSelect: (String) -> Unit,
) {
    Row(
        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(bottom = 8.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        options.forEach { (key, label) ->
            val active = selected == key
            Box(
                Modifier.clip(RoundedCornerShape(999.dp))
                    .background(if (active) Teal else Surface)
                    .border(1.dp, if (active) Teal else Line, RoundedCornerShape(999.dp))
                    .clickable { onSelect(key) }
                    .padding(horizontal = 11.dp, vertical = 7.dp),
            ) {
                Text(
                    label, fontSize = 11.sp, lineHeight = 14.sp,
                    color = if (active) Color.White else InkSoft,
                    fontWeight = if (active) FontWeight.SemiBold else FontWeight.Normal,
                )
            }
        }
    }
}

/** 库页的四段等宽切换（角色卡 / 世界书 / 提示词 / 人物），避免横向滚动藏住入口。 */
@Composable
internal fun SegmentedTabs(
    options: List<Pair<String, String>>,
    selected: String,
    onSelect: (String) -> Unit,
) {
    Row(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp))
            .background(SurfaceMuted).border(1.dp, LineSoft, RoundedCornerShape(14.dp)).padding(3.dp),
        horizontalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        options.forEach { (key, label) ->
            val active = selected == key
            Box(
                Modifier.weight(1f).clip(RoundedCornerShape(11.dp))
                    .background(if (active) Surface else Color.Transparent)
                    .clickable { onSelect(key) }
                    .padding(vertical = 8.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    label,
                    fontSize = 11.sp,
                    fontWeight = if (active) FontWeight.Bold else FontWeight.Normal,
                    color = if (active) Teal else Muted,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@Composable
internal fun AvatarBadge(name: String, kind: String) {
    val initial = name.trim().take(1).ifBlank { "微" }
    val isWorld = kind == "world"
    Box(
        Modifier.size(38.dp).clip(CircleShape)
            .background(if (isWorld) Sand else TealSoft)
            .border(1.dp, if (isWorld) Color(0xFFCFC0AA) else Color(0xFFB9DAD2), CircleShape),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            initial,
            color = if (isWorld) Ink else TealDeep,
            fontSize = 16.sp,
            fontFamily = WeilanSerif,
            fontWeight = FontWeight.Bold,
        )
    }
}

@Composable
internal fun MetaChip(text: String, active: Boolean = true, warn: Boolean = false, tone: String? = null) {
    val resolved = tone ?: when {
        warn -> "clay"
        active -> "teal"
        else -> "neutral"
    }
    val bg = when (resolved) {
        "teal" -> TealSoft
        "clay" -> ClaySoft
        "gold" -> GoldSoft
        else -> SurfaceMuted
    }
    val fg = when (resolved) {
        "teal" -> Teal
        "clay" -> Clay
        "gold" -> Gold
        else -> InkSoft
    }
    val borderColor = when (resolved) {
        "teal" -> Color(0xFFB7D8D0)
        "clay" -> Color(0xFFEAC3B4)
        "gold" -> Color(0xFFE5D1AE)
        else -> LineSoft
    }
    Box(
        Modifier.clip(RoundedCornerShape(999.dp)).background(bg)
            .border(1.dp, borderColor, RoundedCornerShape(999.dp))
            .padding(horizontal = 8.dp, vertical = 3.dp),
    ) {
        Text(
            text, color = fg, fontSize = 10.5.sp, lineHeight = 14.sp,
            fontWeight = FontWeight.Medium, maxLines = 1,
        )
    }
}

/** 统一确认弹窗：圆角 22、衬线标题；危险操作逐项列出删除范围。 */
@Composable
internal fun ConfirmDialog(
    title: String,
    message: String,
    confirmLabel: String,
    dismissLabel: String = "取消",
    destructive: Boolean = false,
    dangerItems: List<String> = emptyList(),
    note: String = "",
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
) {
    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false),
    ) {
        Box(Modifier.fillMaxSize().padding(20.dp), contentAlignment = Alignment.Center) {
            Surface(
                modifier = Modifier.fillMaxWidth().widthIn(max = 380.dp),
                color = Surface,
                shape = RoundedCornerShape(22.dp),
                shadowElevation = 20.dp,
                border = BorderStroke(1.dp, LineSoft),
            ) {
                Column(Modifier.padding(18.dp)) {
                    Text(title, style = WeilanType.DialogTitle)
                    Spacer(Modifier.height(8.dp))
                    Text(message, style = WeilanType.Body)
                    if (dangerItems.isNotEmpty()) {
                        Spacer(Modifier.height(10.dp))
                        Box(
                            Modifier.fillMaxWidth().clip(RoundedCornerShape(11.dp))
                                .background(ClaySoft).padding(horizontal = 10.dp, vertical = 8.dp),
                        ) {
                            Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
                                dangerItems.forEach { item ->
                                    Text("· $item", fontSize = 11.sp, lineHeight = 17.sp, color = Clay)
                                }
                            }
                        }
                    }
                    if (note.isNotBlank()) {
                        Spacer(Modifier.height(10.dp))
                        Notice(note)
                    }
                    Spacer(Modifier.height(16.dp))
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                        SecondaryButton(dismissLabel, modifier = Modifier.weight(1f), onClick = onDismiss)
                        PrimaryButton(
                            confirmLabel, destructive = destructive,
                            modifier = Modifier.weight(1f), onClick = onConfirm,
                        )
                    }
                }
            }
        }
    }
}

@Composable
internal fun BackRow(label: String, onClick: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().clickable { onClick() }.padding(vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        LineGlyph("back", Teal, Modifier.size(18.dp))
        Spacer(Modifier.width(4.dp))
        Text(label, style = WeilanType.UiTitleSmall.copy(color = Teal))
    }
}

/** 统一线性图标按钮：视觉 34dp，热区 44dp；底色 Surface + Line 描边 + 12dp 圆角。 */
@Composable
internal fun IconBtn(
    key: String,
    contentDescription: String,
    modifier: Modifier = Modifier,
    onClick: () -> Unit,
) {
    Box(
        modifier.size(44.dp).clip(RoundedCornerShape(14.dp)).clickable { onClick() },
        contentAlignment = Alignment.Center,
    ) {
        Box(
            Modifier.size(34.dp).clip(RoundedCornerShape(12.dp))
                .background(Surface).border(1.dp, Line, RoundedCornerShape(12.dp)),
            contentAlignment = Alignment.Center,
        ) {
            LineGlyph(key, InkSoft, Modifier.size(18.dp))
        }
    }
}

/** 故事类页面（故事首页 / 阅读页）右上角统一的三点菜单：刷新当前故事 / 世界状态 / 卡与设定。 */
@Composable
internal fun StoryOverflowMenu(
    hasSession: Boolean,
    onRefresh: () -> Unit,
    onGoWorld: () -> Unit,
    onGoLibrary: () -> Unit,
) {
    var menuOpen by remember { mutableStateOf(false) }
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

@Composable
internal fun PrimaryIconButton(
    key: String,
    contentDescription: String,
    enabled: Boolean = true,
    modifier: Modifier = Modifier,
    onClick: () -> Unit,
) {
    Box(
        modifier.size(44.dp).clip(RoundedCornerShape(14.dp))
            .background(if (enabled) Teal else LineSoft)
            .clickable(enabled = enabled) { onClick() },
        contentAlignment = Alignment.Center,
    ) {
        LineGlyph(key, if (enabled) Color.White else Muted, Modifier.size(20.dp))
    }
}

/** 顶栏/弹层用线性图标：统一 1.8dp 圆头描边。 */
@Composable
internal fun LineGlyph(key: String, color: Color, modifier: Modifier = Modifier) {
    Canvas(modifier) {
        val stroke = Stroke(width = 1.8.dp.toPx(), cap = StrokeCap.Round)
        val sw = 1.8.dp.toPx()
        val w = size.width
        val h = size.height
        when (key) {
            "back" -> {
                val p = Path().apply {
                    moveTo(w * 0.62f, h * 0.2f); lineTo(w * 0.32f, h * 0.5f); lineTo(w * 0.62f, h * 0.8f)
                }
                drawPath(p, color, style = stroke)
            }
            "arrow" -> {
                val p = Path().apply {
                    moveTo(w * 0.38f, h * 0.22f); lineTo(w * 0.66f, h * 0.5f); lineTo(w * 0.38f, h * 0.78f)
                }
                drawPath(p, color, style = stroke)
            }
            "more" -> {
                repeat(3) { i ->
                    drawCircle(color, radius = 1.35.dp.toPx(), center = Offset(w * (0.24f + i * 0.26f), h * 0.5f))
                }
            }
            "plus" -> {
                drawLine(color, Offset(w * 0.5f, h * 0.2f), Offset(w * 0.5f, h * 0.8f), sw, StrokeCap.Round)
                drawLine(color, Offset(w * 0.2f, h * 0.5f), Offset(w * 0.8f, h * 0.5f), sw, StrokeCap.Round)
            }
            "close" -> {
                drawLine(color, Offset(w * 0.26f, h * 0.26f), Offset(w * 0.74f, h * 0.74f), sw, StrokeCap.Round)
                drawLine(color, Offset(w * 0.74f, h * 0.26f), Offset(w * 0.26f, h * 0.74f), sw, StrokeCap.Round)
            }
            "search" -> {
                drawCircle(color, radius = w * 0.25f, center = Offset(w * 0.43f, h * 0.43f), style = stroke)
                drawLine(color, Offset(w * 0.62f, h * 0.62f), Offset(w * 0.82f, h * 0.82f), sw, StrokeCap.Round)
            }
            "refresh" -> {
                drawArc(
                    color = color, startAngle = -55f, sweepAngle = 285f, useCenter = false,
                    topLeft = Offset(w * 0.2f, h * 0.2f), size = Size(w * 0.6f, h * 0.6f), style = stroke,
                )
                val p = Path().apply {
                    moveTo(w * 0.66f, h * 0.12f); lineTo(w * 0.76f, h * 0.3f); lineTo(w * 0.56f, h * 0.31f)
                }
                drawPath(p, color, style = stroke)
            }
            "send" -> {
                val p = Path().apply {
                    moveTo(w * 0.16f, h * 0.48f); lineTo(w * 0.84f, h * 0.18f); lineTo(w * 0.58f, h * 0.84f)
                    lineTo(w * 0.46f, h * 0.56f); close()
                }
                drawPath(p, color, style = stroke)
                drawLine(color, Offset(w * 0.46f, h * 0.56f), Offset(w * 0.84f, h * 0.18f), sw, StrokeCap.Round)
            }
            "check" -> {
                val p = Path().apply {
                    moveTo(w * 0.2f, h * 0.52f); lineTo(w * 0.42f, h * 0.74f); lineTo(w * 0.82f, h * 0.28f)
                }
                drawPath(p, color, style = stroke)
            }
            "edit" -> {
                val p = Path().apply {
                    moveTo(w * 0.2f, h * 0.8f); lineTo(w * 0.28f, h * 0.56f); lineTo(w * 0.68f, h * 0.16f)
                    lineTo(w * 0.84f, h * 0.32f); lineTo(w * 0.44f, h * 0.72f); close()
                }
                drawPath(p, color, style = stroke)
            }
            "link" -> {
                // 链接：两个相扣的环
                drawArc(color, 35f, 270f, false, Offset(w * 0.10f, h * 0.30f), Size(w * 0.42f, h * 0.42f), style = stroke)
                drawArc(color, 215f, 270f, false, Offset(w * 0.48f, h * 0.30f), Size(w * 0.42f, h * 0.42f), style = stroke)
                drawLine(color, Offset(w * 0.38f, h * 0.5f), Offset(w * 0.62f, h * 0.5f), sw, StrokeCap.Round)
            }
            "theme" -> {
                // 半明半暗圆：主题
                drawCircle(color, radius = w * 0.32f, center = Offset(w * 0.5f, h * 0.5f), style = stroke)
                drawArc(color, 90f, 180f, true, Offset(w * 0.18f, h * 0.18f), Size(w * 0.64f, h * 0.64f))
                drawLine(color, Offset(w * 0.5f, h * 0.18f), Offset(w * 0.5f, h * 0.82f), sw, StrokeCap.Round)
            }
            "themeImport" -> {
                // 色 palette + 向下箭头：导入主题
                drawCircle(color, radius = w * 0.30f, center = Offset(w * 0.5f, h * 0.5f), style = stroke)
                drawCircle(color, radius = w * 0.055f, center = Offset(w * 0.40f, h * 0.42f))
                drawCircle(color, radius = w * 0.055f, center = Offset(w * 0.60f, h * 0.42f))
                drawCircle(color, radius = w * 0.055f, center = Offset(w * 0.5f, h * 0.62f))
            }
            "download" -> {
                drawLine(color, Offset(w * 0.5f, h * 0.18f), Offset(w * 0.5f, h * 0.64f), sw, StrokeCap.Round)
                drawLine(color, Offset(w * 0.32f, h * 0.48f), Offset(w * 0.5f, h * 0.66f), sw, StrokeCap.Round)
                drawLine(color, Offset(w * 0.68f, h * 0.48f), Offset(w * 0.5f, h * 0.66f), sw, StrokeCap.Round)
                drawLine(color, Offset(w * 0.22f, h * 0.82f), Offset(w * 0.78f, h * 0.82f), sw, StrokeCap.Round)
            }
            "upload" -> {
                drawLine(color, Offset(w * 0.5f, h * 0.66f), Offset(w * 0.5f, h * 0.20f), sw, StrokeCap.Round)
                drawLine(color, Offset(w * 0.32f, h * 0.38f), Offset(w * 0.5f, h * 0.20f), sw, StrokeCap.Round)
                drawLine(color, Offset(w * 0.68f, h * 0.38f), Offset(w * 0.5f, h * 0.20f), sw, StrokeCap.Round)
                drawLine(color, Offset(w * 0.22f, h * 0.82f), Offset(w * 0.78f, h * 0.82f), sw, StrokeCap.Round)
            }
            "storage" -> {
                drawRoundRect(color, topLeft = Offset(w * 0.18f, h * 0.18f), size = Size(w * 0.64f, h * 0.64f), cornerRadius = CornerRadius(w * 0.08f), style = stroke)
                drawLine(color, Offset(w * 0.18f, h * 0.5f), Offset(w * 0.82f, h * 0.5f), sw, StrokeCap.Round)
                drawLine(color, Offset(w * 0.5f, h * 0.18f), Offset(w * 0.5f, h * 0.82f), sw, StrokeCap.Round)
            }
            "system" -> {
                drawCircle(color, radius = w * 0.30f, center = Offset(w * 0.5f, h * 0.5f), style = stroke)
                drawCircle(color, radius = w * 0.09f, center = Offset(w * 0.5f, h * 0.5f))
            }
            "license" -> {
                // 文档：折角 + 三行正文
                val p = Path().apply {
                    moveTo(w * 0.26f, h * 0.14f); lineTo(w * 0.60f, h * 0.14f); lineTo(w * 0.76f, h * 0.30f)
                    lineTo(w * 0.76f, h * 0.86f); lineTo(w * 0.26f, h * 0.86f); close()
                }
                drawPath(p, color, style = stroke)
                drawLine(color, Offset(w * 0.60f, h * 0.14f), Offset(w * 0.60f, h * 0.30f), sw, StrokeCap.Round)
                drawLine(color, Offset(w * 0.60f, h * 0.30f), Offset(w * 0.76f, h * 0.30f), sw, StrokeCap.Round)
                for (i in 0..2) {
                    val y = h * (0.48f + i * 0.12f)
                    drawLine(color, Offset(w * 0.36f, y), Offset(w * 0.66f, y), sw, StrokeCap.Round)
                }
            }
            else -> {
                drawCircle(color, radius = w * 0.28f, style = stroke)
            }
        }
    }
}

/** 顶栏与底栏的轻量线性图标；key 与四底栏 story/world/library/settings 一一对应。 */
@Composable
internal fun NavGlyph(key: String, color: Color) {
    Canvas(Modifier.size(20.dp)) {
        val stroke = Stroke(width = 1.7.dp.toPx(), cap = StrokeCap.Round)
        val w = size.width
        val h = size.height
        when (key) {
            "story" -> {
                // 打开的书：左页 + 右页 + 中缝
                drawLine(color, Offset(w * 0.5f, h * 0.22f), Offset(w * 0.5f, h * 0.82f), strokeWidth = 1.7.dp.toPx(), cap = StrokeCap.Round)
                val left = Path().apply {
                    moveTo(w * 0.5f, h * 0.22f); lineTo(w * 0.16f, h * 0.30f)
                    lineTo(w * 0.16f, h * 0.82f); lineTo(w * 0.5f, h * 0.82f)
                }
                val right = Path().apply {
                    moveTo(w * 0.5f, h * 0.22f); lineTo(w * 0.84f, h * 0.30f)
                    lineTo(w * 0.84f, h * 0.82f); lineTo(w * 0.5f, h * 0.82f)
                }
                drawPath(left, color, style = stroke)
                drawPath(right, color, style = stroke)
            }
            "world" -> {
                drawCircle(color, radius = w * 0.38f, style = stroke)
                drawCircle(color, radius = w * 0.07f)
                val needle = Path().apply {
                    moveTo(w * 0.66f, h * 0.28f); lineTo(w * 0.55f, h * 0.55f)
                    lineTo(w * 0.32f, h * 0.70f); lineTo(w * 0.44f, h * 0.44f); close()
                }
                drawPath(needle, color, style = Stroke(width = 1.4.dp.toPx(), cap = StrokeCap.Round))
            }
            "library" -> {
                val back = Path().apply {
                    moveTo(w * 0.30f, h * 0.18f); lineTo(w * 0.82f, h * 0.18f); lineTo(w * 0.82f, h * 0.70f)
                }
                val front = Path().apply {
                    moveTo(w * 0.18f, h * 0.32f); lineTo(w * 0.68f, h * 0.32f)
                    lineTo(w * 0.68f, h * 0.84f); lineTo(w * 0.18f, h * 0.84f); close()
                }
                drawPath(back, color.copy(alpha = 0.45f), style = stroke)
                drawPath(front, color, style = stroke)
                drawLine(color, Offset(w * 0.32f, h * 0.50f), Offset(w * 0.54f, h * 0.50f), strokeWidth = 1.6.dp.toPx(), cap = StrokeCap.Round)
                drawLine(color, Offset(w * 0.32f, h * 0.65f), Offset(w * 0.48f, h * 0.65f), strokeWidth = 1.6.dp.toPx(), cap = StrokeCap.Round)
            }
            else -> {
                // 设置：圆环 + 刻度
                drawCircle(color, radius = w * 0.23f, style = stroke)
                drawCircle(color, radius = w * 0.06f)
                repeat(3) { i ->
                    val y = h * (0.25f + i * 0.25f)
                    drawLine(color, Offset(w * 0.14f, y), Offset(w * 0.26f, y), strokeWidth = 1.6.dp.toPx(), cap = StrokeCap.Round)
                    drawLine(color, Offset(w * 0.74f, y), Offset(w * 0.86f, y), strokeWidth = 1.6.dp.toPx(), cap = StrokeCap.Round)
                }
            }
        }
    }
}

internal fun uiPath(root: J?, vararg path: String): J? {
    var cur: J? = root
    for (key in path) cur = (cur as? J.O)?.get(key)
    return cur
}

internal fun uiText(root: J?, vararg path: String): String = when (val value = uiPath(root, *path)) {
    is J.S -> value.v
    is J.N -> if (value.v == value.v.toLong().toDouble()) value.v.toLong().toString() else value.v.toString()
    else -> ""
}

internal fun uiStrings(root: J?, key: String): List<String> {
    val array = (root as? J.O)?.get(key) as? J.A ?: return emptyList()
    return array.v.mapNotNull { (it as? J.S)?.v }.filter { it.isNotBlank() }
}

internal fun splitTags(text: String): List<String> =
    text.split(',', '，', '\n').map { it.trim() }.filter { it.isNotEmpty() }