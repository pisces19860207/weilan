// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 微澜（Weilan / ZG Kernel）第一方代码
// 本文件：Android 端「日光纸」视觉令牌与 Material 主题装配。
// 口径：默认亮底高对比，优先保证户外阳光下的正文可读性；夜读配色交给主题包，不在第一方硬编码深色。
package com.weilan.app

import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp

internal val Paper = Color(0xFFF7F3EA)
internal val Surface = Color(0xFFFFFFFF)
internal val Ink = Color(0xFF142022)
internal val Muted = Color(0xFF3F4F50)
internal val Teal = Color(0xFF0B5F5B)
internal val TealSoft = Color(0xFFDCEEE9)
internal val Sand = Color(0xFFE7DFD2)
internal val Clay = Color(0xFF8F3E27)
internal val Outline = Color(0xFF7B7060)
internal val OutlineSoft = Color(0xFFD8D0C2)
internal val SurfaceMuted = Color(0xFFF1F4F2)
internal val ErrorBg = Color(0xFFFBE3DC)
internal val ErrorInk = Color(0xFF6E2415)
internal val InfoBg = Color(0xFFE1EFEC)
internal val InfoInk = Color(0xFF0D4A46)

private val WeilanColors = lightColorScheme(
    primary = Teal,
    onPrimary = Color.White,
    primaryContainer = TealSoft,
    onPrimaryContainer = Teal,
    secondary = Clay,
    onSecondary = Color.White,
    background = Paper,
    surface = Surface,
    onBackground = Ink,
    onSurface = Ink,
    surfaceVariant = Sand,
    onSurfaceVariant = Muted,
    outline = Outline,
    error = Clay,
    onError = Color.White,
    errorContainer = ErrorBg,
    onErrorContainer = ErrorInk,
)

private val WeilanShapes = Shapes(
    small = RoundedCornerShape(12.dp),
    medium = RoundedCornerShape(16.dp),
    large = RoundedCornerShape(22.dp),
)

/** 包住整个 App 的唯一主题入口；不要在子页面另起 colorScheme，避免主题割裂。 */
@Composable
internal fun WeilanTheme(content: @Composable () -> Unit) {
    MaterialTheme(colorScheme = WeilanColors, shapes = WeilanShapes, content = content)
}
