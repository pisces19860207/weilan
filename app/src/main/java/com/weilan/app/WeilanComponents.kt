// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 微澜（Weilan / ZG Kernel）第一方代码
// 本文件：跨页面复用的 Compose 基础组件与 JSON 读取小工具。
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
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

@Composable
internal fun WeilanCard(
    modifier: Modifier = Modifier,
    containerColor: Color = Surface,
    borderColor: Color = OutlineSoft,
    content: @Composable () -> Unit,
) {
    Card(
        modifier = modifier,
        shape = RoundedCornerShape(16.dp),
        colors = CardDefaults.cardColors(containerColor = containerColor),
        border = BorderStroke(1.dp, borderColor),
    ) { content() }
}

@Composable
internal fun PrimaryButton(
    label: String,
    onClick: () -> Unit,
    enabled: Boolean = true,
    modifier: Modifier = Modifier,
    destructive: Boolean = false,
) {
    Button(
        onClick = onClick,
        enabled = enabled,
        modifier = modifier,
        shape = RoundedCornerShape(14.dp),
        contentPadding = PaddingValues(horizontal = 16.dp, vertical = 12.dp),
        colors = ButtonDefaults.buttonColors(
            containerColor = if (destructive) Clay else Teal,
            contentColor = Color.White,
            disabledContainerColor = OutlineSoft,
            disabledContentColor = Muted,
        ),
    ) {
        Text(label, fontSize = 14.sp, fontWeight = FontWeight.SemiBold)
    }
}

@Composable
internal fun SmallButton(
    label: String,
    enabled: Boolean = true,
    selected: Boolean = false,
    destructive: Boolean = false,
    onClick: () -> Unit,
) {
    val background = when {
        selected -> TealSoft
        destructive -> ErrorBg
        else -> Surface
    }
    val foreground = when {
        !enabled -> Muted.copy(alpha = 0.55f)
        selected -> Teal
        destructive -> ErrorInk
        else -> Ink
    }
    val borderColor = when {
        !enabled -> OutlineSoft.copy(alpha = 0.5f)
        selected -> Teal
        destructive -> ErrorInk.copy(alpha = 0.4f)
        else -> OutlineSoft
    }
    Box(
        Modifier.clip(RoundedCornerShape(999.dp))
            .background(background)
            .border(1.dp, borderColor, RoundedCornerShape(999.dp))
            .clickable(enabled = enabled) { onClick() }
            .padding(horizontal = 12.dp, vertical = 8.dp),
    ) {
        Text(label, color = foreground, fontSize = 12.sp, lineHeight = 16.sp)
    }
}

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
    OutlinedTextField(
        value = value,
        onValueChange = onChange,
        label = { Text(label, fontSize = 12.sp) },
        placeholder = if (placeholder.isBlank()) null else ({ Text(placeholder, fontSize = 13.sp, color = Muted.copy(alpha = 0.7f)) }),
        modifier = modifier.fillMaxWidth(),
        singleLine = singleLine,
        minLines = minLines,
        maxLines = maxLines,
        shape = RoundedCornerShape(12.dp),
        colors = OutlinedTextFieldDefaults.colors(
            focusedBorderColor = Teal,
            unfocusedBorderColor = OutlineSoft,
            focusedLabelColor = Teal,
            unfocusedLabelColor = Muted,
            focusedContainerColor = Surface,
            unfocusedContainerColor = Surface,
            cursorColor = Teal,
            focusedTextColor = Ink,
            unfocusedTextColor = Ink,
            disabledBorderColor = OutlineSoft.copy(alpha = 0.5f),
            disabledContainerColor = SurfaceMuted,
        ),
    )
}

@Composable
internal fun MessageBanner(text: String, container: Color, content: Color, onDismiss: () -> Unit) {
    Box(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 6.dp)) {
        Surface(color = container, shape = RoundedCornerShape(12.dp), modifier = Modifier.fillMaxWidth()) {
            Row(Modifier.padding(start = 12.dp, end = 4.dp, top = 4.dp, bottom = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(text, color = content, modifier = Modifier.weight(1f), fontSize = 13.sp, lineHeight = 18.sp)
                TextButton(onClick = onDismiss) { Text("关闭", color = content, fontSize = 12.sp) }
            }
        }
    }
}

@Composable
internal fun SectionTitle(text: String, trailing: String = "") {
    Row(
        Modifier.fillMaxWidth().padding(top = 14.dp, bottom = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.width(4.dp).height(16.dp).clip(RoundedCornerShape(2.dp)).background(Teal))
        Spacer(Modifier.width(8.dp))
        Text(text, fontWeight = FontWeight.SemiBold, fontSize = 16.sp, color = Ink, modifier = Modifier.weight(1f))
        if (trailing.isNotBlank()) Text(trailing, fontSize = 12.sp, color = Muted)
    }
}

@Composable
internal fun PillTabs(
    options: List<Pair<String, String>>,
    selected: String,
    onSelect: (String) -> Unit,
) {
    Row(
        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        options.forEach { (key, label) ->
            SmallButton(label, selected = selected == key) { onSelect(key) }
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
            .background(SurfaceMuted).border(1.dp, OutlineSoft, RoundedCornerShape(14.dp)).padding(3.dp),
        horizontalArrangement = Arrangement.spacedBy(3.dp),
    ) {
        options.forEach { (key, label) ->
            val active = selected == key
            Box(
                Modifier.weight(1f).clip(RoundedCornerShape(11.dp))
                    .background(if (active) Surface else Color.Transparent)
                    .clickable { onSelect(key) }
                    .padding(vertical = 9.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    label,
                    fontSize = 12.sp,
                    fontWeight = if (active) FontWeight.SemiBold else FontWeight.Normal,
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
    Box(
        Modifier.size(44.dp).clip(RoundedCornerShape(14.dp))
            .background(if (kind == "world") Sand else TealSoft),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            initial,
            color = if (kind == "world") Clay else Teal,
            fontSize = 19.sp,
            fontWeight = FontWeight.Bold,
        )
    }
}

@Composable
internal fun MetaChip(text: String, active: Boolean = true, warn: Boolean = false) {
    val bg = when {
        warn -> ErrorBg
        active -> TealSoft
        else -> SurfaceMuted
    }
    val fg = when {
        warn -> ErrorInk
        active -> Teal
        else -> Muted
    }
    Box(
        Modifier.clip(RoundedCornerShape(999.dp)).background(bg)
            .padding(horizontal = 8.dp, vertical = 4.dp),
    ) {
        Text(text, color = fg, fontSize = 11.sp, lineHeight = 14.sp, fontWeight = FontWeight.Medium)
    }
}

/** 统一确认弹窗：卸载、删除条目、删除故事等不可逆操作都走这里，避免误触。 */
@Composable
internal fun ConfirmDialog(
    title: String,
    message: String,
    confirmLabel: String,
    dismissLabel: String = "取消",
    destructive: Boolean = false,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title, fontSize = 18.sp, fontWeight = FontWeight.SemiBold, color = Ink) },
        text = { Text(message, fontSize = 14.sp, color = Muted, lineHeight = 21.sp) },
        confirmButton = { PrimaryButton(confirmLabel, destructive = destructive, onClick = onConfirm) },
        dismissButton = { TextButton(onClick = onDismiss) { Text(dismissLabel, color = Teal) } },
    )
}

@Composable
internal fun BackRow(label: String, onClick: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().clickable { onClick() }.padding(vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text("‹", fontSize = 22.sp, color = Teal, modifier = Modifier.padding(end = 6.dp))
        Text(label, fontSize = 14.sp, color = Teal, fontWeight = FontWeight.Medium)
    }
}

/** 顶栏与底栏的轻量线性图标；key 与四底栏 story/world/library/settings 一一对应。 */
@Composable
internal fun NavGlyph(key: String, color: Color) {
    Canvas(Modifier.size(20.dp)) {
        val stroke = Stroke(width = 1.8.dp.toPx(), cap = StrokeCap.Round)
        val w = size.width
        val h = size.height
        when (key) {
            "story" -> {
                // 打开的书：左页 + 右页 + 中缝
                drawLine(color, Offset(w * 0.5f, h * 0.22f), Offset(w * 0.5f, h * 0.82f), strokeWidth = 1.8.dp.toPx(), cap = StrokeCap.Round)
                val left = Path().apply {
                    moveTo(w * 0.5f, h * 0.22f)
                    lineTo(w * 0.16f, h * 0.30f)
                    lineTo(w * 0.16f, h * 0.82f)
                    lineTo(w * 0.5f, h * 0.82f)
                }
                val right = Path().apply {
                    moveTo(w * 0.5f, h * 0.22f)
                    lineTo(w * 0.84f, h * 0.30f)
                    lineTo(w * 0.84f, h * 0.82f)
                    lineTo(w * 0.5f, h * 0.82f)
                }
                drawPath(left, color, style = stroke)
                drawPath(right, color, style = stroke)
            }
            "world" -> {
                drawCircle(color, radius = w * 0.38f, style = stroke)
                drawCircle(color, radius = w * 0.07f)
                val needle = Path().apply {
                    moveTo(w * 0.66f, h * 0.28f)
                    lineTo(w * 0.55f, h * 0.55f)
                    lineTo(w * 0.32f, h * 0.70f)
                    lineTo(w * 0.44f, h * 0.44f)
                    close()
                }
                drawPath(needle, color, style = Stroke(width = 1.4.dp.toPx(), cap = StrokeCap.Round))
            }
            "library" -> {
                val back = Path().apply {
                    moveTo(w * 0.30f, h * 0.18f)
                    lineTo(w * 0.82f, h * 0.18f)
                    lineTo(w * 0.82f, h * 0.70f)
                }
                val front = Path().apply {
                    moveTo(w * 0.18f, h * 0.32f)
                    lineTo(w * 0.68f, h * 0.32f)
                    lineTo(w * 0.68f, h * 0.84f)
                    lineTo(w * 0.18f, h * 0.84f)
                    close()
                }
                drawPath(back, color.copy(alpha = 0.45f), style = stroke)
                drawPath(front, color, style = stroke)
                drawLine(color, Offset(w * 0.32f, h * 0.50f), Offset(w * 0.54f, h * 0.50f), strokeWidth = 1.6.dp.toPx(), cap = StrokeCap.Round)
                drawLine(color, Offset(w * 0.32f, h * 0.65f), Offset(w * 0.48f, h * 0.65f), strokeWidth = 1.6.dp.toPx(), cap = StrokeCap.Round)
            }
            else -> {
                // 设置：圆环 + 三个刻度点
                drawCircle(color, radius = w * 0.25f, style = stroke)
                drawCircle(color, radius = w * 0.07f)
                repeat(3) { i ->
                    val y = h * (0.25f + i * 0.25f)
                    drawLine(color, Offset(w * 0.14f, y), Offset(w * 0.28f, y), strokeWidth = 1.6.dp.toPx(), cap = StrokeCap.Round)
                    drawLine(color, Offset(w * 0.72f, y), Offset(w * 0.86f, y), strokeWidth = 1.6.dp.toPx(), cap = StrokeCap.Round)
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
