// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 微澜（Weilan / ZG Kernel）第一方代码
// 本文件：Android 端「日光纸」视觉令牌、字体层级与 Material 主题装配。
// 口径：默认亮底高对比，暖纸底 + 深墨字 + 深青主色；故事标题与正文优先系统衬线字体，正文 15sp 起、行高约 1.9；夜读配色交给主题包。
package com.weilan.app

import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

// 日光纸色板（与 docs/UIUX设计稿-v2-日光纸.md、docs/uiux-v2/weilan-uiux-v2.html 一致）
internal val Paper = Color(0xFFF7F3EA)
internal val PaperDeep = Color(0xFFEFE8DA)
internal val Surface = Color(0xFFFFFDF8)
internal val SurfaceMuted = Color(0xFFF2EDE2)
internal val Ink = Color(0xFF142022)
internal val InkSoft = Color(0xFF3F4F50)
internal val Muted = Color(0xFF665E53)
internal val Teal = Color(0xFF0B5F5B)
internal val TealDeep = Color(0xFF084744)
internal val TealSoft = Color(0xFFDCEEE9)
internal val Sand = Color(0xFFE7DFD2)
internal val Line = Color(0xFFD8CDBC)
internal val LineSoft = Color(0xFFE9E1D4)
internal val Clay = Color(0xFF8F3E27)
internal val ClaySoft = Color(0xFFF7E3DA)
internal val Gold = Color(0xFFA9772B)
internal val GoldSoft = Color(0xFFF5E9D3)

// 兼容既有调用名：描边与提示色统一指向设计稿 token。
internal val Outline = Line
internal val OutlineSoft = LineSoft
internal val ErrorBg = ClaySoft
internal val ErrorInk = Clay
internal val InfoBg = TealSoft
internal val InfoInk = TealDeep

internal val WeilanSerif = FontFamily.Serif
internal val WeilanSans = FontFamily.SansSerif

/** 统一字体层级；改字号只改这里，避免各页面各写一套。 */
internal object WeilanType {
    val StoryTitle = TextStyle(fontFamily = WeilanSerif, fontSize = 26.sp, lineHeight = 34.sp, fontWeight = FontWeight.Bold, color = Ink)
    val PageTitle = TextStyle(fontFamily = WeilanSerif, fontSize = 24.sp, lineHeight = 32.sp, fontWeight = FontWeight.Bold, color = Ink)
    val BrandTitle = TextStyle(fontFamily = WeilanSerif, fontSize = 19.sp, lineHeight = 22.sp, fontWeight = FontWeight.Bold, color = Ink, letterSpacing = 2.sp)
    val AppBarTitle = TextStyle(fontFamily = WeilanSerif, fontSize = 16.sp, lineHeight = 22.sp, fontWeight = FontWeight.Bold, color = Ink, letterSpacing = 0.3.sp)
    val HeroTitle = TextStyle(fontFamily = WeilanSerif, fontSize = 22.sp, lineHeight = 30.sp, fontWeight = FontWeight.Bold, color = Ink)
    val RoleName = TextStyle(fontFamily = WeilanSerif, fontSize = 16.sp, lineHeight = 22.sp, fontWeight = FontWeight.SemiBold, color = Ink)
    val Narrative = TextStyle(fontFamily = WeilanSerif, fontSize = 15.sp, lineHeight = 28.5.sp, color = Ink)
    val NarrativeSoft = Narrative.copy(color = InkSoft)
    val Bubble = TextStyle(fontFamily = WeilanSerif, fontSize = 15.sp, lineHeight = 28.5.sp, color = Ink)
    val Candidate = TextStyle(fontFamily = WeilanSerif, fontSize = 15.sp, lineHeight = 28.5.sp, color = InkSoft)
    val LastLine = TextStyle(fontFamily = WeilanSerif, fontSize = 13.sp, lineHeight = 23.5.sp, color = InkSoft)
    val DialogTitle = TextStyle(fontFamily = WeilanSerif, fontSize = 19.sp, lineHeight = 26.sp, fontWeight = FontWeight.Bold, color = Ink)
    val SheetTitle = TextStyle(fontFamily = WeilanSerif, fontSize = 19.sp, lineHeight = 26.sp, fontWeight = FontWeight.Bold, color = Ink)
    val EmptyTitle = TextStyle(fontFamily = WeilanSerif, fontSize = 21.sp, lineHeight = 28.sp, fontWeight = FontWeight.Bold, color = Ink)
    val UiTitle = TextStyle(fontFamily = WeilanSans, fontSize = 14.sp, lineHeight = 20.sp, fontWeight = FontWeight.SemiBold, color = Ink)
    val UiTitleSmall = TextStyle(fontFamily = WeilanSans, fontSize = 13.sp, lineHeight = 19.sp, fontWeight = FontWeight.SemiBold, color = Ink)
    val Body = TextStyle(fontFamily = WeilanSans, fontSize = 13.sp, lineHeight = 20.8.sp, color = InkSoft)
    val BodyInk = Body.copy(color = Ink)
    val Caption = TextStyle(fontFamily = WeilanSans, fontSize = 11.sp, lineHeight = 16.5.sp, color = Muted)
    val CaptionStrong = Caption.copy(fontWeight = FontWeight.SemiBold, color = InkSoft)
    val Meta = TextStyle(fontFamily = WeilanSans, fontSize = 10.5.sp, lineHeight = 15.sp, color = Muted)
}

private val WeilanColors = lightColorScheme(
    primary = Teal,
    onPrimary = Color.White,
    primaryContainer = TealSoft,
    onPrimaryContainer = TealDeep,
    secondary = Clay,
    onSecondary = Color.White,
    background = Paper,
    surface = Surface,
    onBackground = Ink,
    onSurface = Ink,
    surfaceVariant = Sand,
    onSurfaceVariant = InkSoft,
    outline = Line,
    error = Clay,
    onError = Color.White,
    errorContainer = ClaySoft,
    onErrorContainer = Clay,
)

private val WeilanShapes = Shapes(
    small = RoundedCornerShape(12.dp),
    medium = RoundedCornerShape(18.dp),
    large = RoundedCornerShape(22.dp),
)

/** 包住整个 App 的唯一主题入口；不要在子页面另起 colorScheme，避免主题割裂。 */
@Composable
internal fun WeilanTheme(content: @Composable () -> Unit) {
    MaterialTheme(colorScheme = WeilanColors, shapes = WeilanShapes, content = content)
}