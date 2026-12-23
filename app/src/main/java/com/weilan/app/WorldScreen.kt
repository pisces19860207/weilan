// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 微澜（Weilan / ZG Kernel）第一方代码
// 本文件：世界页——展示「由微澜维护」的时间、地点、在场者、系统事件、Canvas 地图占位与关系。
// 口径：页面不出现「世界模型」等实现术语；玩家只看当前故事里可见的信息，离线补算由微澜登记生效。
package com.weilan.app

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

@Composable
internal fun WorldScreen(state: WeilanState, onGoLibrary: () -> Unit) {
    if (state.sessionId == null) {
        Box(Modifier.fillMaxSize().padding(20.dp), contentAlignment = Alignment.Center) {
            WeilanCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(22.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                    Text("先打开一段故事", style = WeilanType.RoleName)
                    Text(
                        "世界页跟随当前故事。去库选一张角色卡或世界卡开始后，这里会显示由微澜记住的时间、地点与事件。",
                        style = WeilanType.Body, textAlign = TextAlign.Center,
                        modifier = Modifier.padding(top = 6.dp, bottom = 14.dp),
                    )
                    PrimaryButton("去库选卡", onClick = onGoLibrary)
                }
            }
        }
        return
    }

    val view = state.worldView
    val entities = ((view?.get("visible_entities") as? J.A)?.v?.mapNotNull { it as? J.O } ?: emptyList())
        .sortedBy { if (it.str("entity_id") == "player") 0 else 1 }
    val clock = view?.long("clock_minutes") ?: 0L
    val tick = view?.long("tick") ?: 0L
    val timeText = if (clock <= 0L && tick <= 0L) "故事内时间尚未推进" else {
        val h = ((clock / 60) % 24).toString().padStart(2, '0')
        val m = (clock % 60).toString().padStart(2, '0')
        "第 $tick 日 · $h:$m"
    }
    val placeText = listOfNotNull(
        view?.str("weather")?.ifBlank { null },
        view?.str("place")?.ifBlank { null } ?: view?.str("location")?.ifBlank { null },
    ).joinToString(" · ").ifBlank { "由微澜记录" }
    val personaName = state.personas.firstOrNull {
        it.str("persona_id") == state.sessionMeta?.str("persona_id")
    }?.str("name")?.ifBlank { null } ?: "未绑定人物"

    val pageScroll = rememberScrollState()
    Column(Modifier.fillMaxSize().verticalScroll(pageScroll).padding(horizontal = 14.dp).padding(bottom = 96.dp)) {
        Spacer(Modifier.height(8.dp))
        Notice(
            "此页由微澜维护：采纳候选后自动更新时间、地点、在场与事件。世界书里不需要重复写这些状态。",
            tone = "teal",
        )
        Row(
            Modifier.padding(top = 8.dp).horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            SmallButton("刷新") { state.refreshCurrent() }
            if (state.simEnabled) {
                SmallButton("离线补算 60 分钟") { state.catchUp(60) }
                SmallButton("离线补算 360 分钟") { state.catchUp(360) }
            }
        }
        if (state.simEnabled && state.catchupText.isNotBlank()) {
            Text(
                "最近一次补算：${state.catchupText}",
                style = WeilanType.Caption, color = Teal,
                modifier = Modifier.padding(top = 6.dp),
            )
        }

        if (!state.simEnabled) {
            SectionTitle("当前故事")
            Notice("这张角色卡只演角色，不启用世界页。要体验时间推进与系统事件，请从世界卡开始一段故事。")
            Spacer(Modifier.height(24.dp))
            return@Column
        }

        Spacer(Modifier.height(10.dp))
        WeilanHeroCard(Modifier.fillMaxWidth()) {
            Column(Modifier.padding(13.dp)) {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Text(timeText, style = WeilanType.Meta, modifier = Modifier.weight(1f))
                    Text(placeText, style = WeilanType.Meta, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                Spacer(Modifier.height(8.dp))
                WorldMap(entities = entities, mapEnabled = state.mapEnabled)
                Row(
                    Modifier.fillMaxWidth().padding(top = 10.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text("你 · $personaName", style = WeilanType.Meta, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                    Text("在场 ${entities.size}", style = WeilanType.Meta, modifier = Modifier.padding(horizontal = 6.dp))
                    Text("系统事件 ${state.events.size}", style = WeilanType.Meta)
                }
            }
        }
        SectionTitle("此刻身体")
        val bodyReadout = view?.obj("body")
        if (bodyReadout == null) {
            Notice("体感读数会随互动推进；采纳一次候选后再看这里。")
        } else {
            val labels = bodyReadoutLabels(bodyReadout)
            WeilanCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(12.dp)) {
                    Text(
                        if (labels.isEmpty()) "此刻没有明显体感" else labels.joinToString("、"),
                        style = WeilanType.UiTitleSmall,
                    )
                    Spacer(Modifier.height(8.dp))
                    BODY_READOUT_ITEMS.chunked(3).forEach { rowItems ->
                        Row(
                            Modifier.fillMaxWidth().padding(bottom = 6.dp),
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            rowItems.forEach { item ->
                                Column(Modifier.weight(1f)) {
                                    Text(item.second, style = WeilanType.Caption)
                                    Text(
                                        "${bodyReadout.long(item.first) ?: 0L}",
                                        style = WeilanType.Meta,
                                        fontSize = 14.sp,
                                    )
                                }
                            }
                            repeat(3 - rowItems.size) { Spacer(Modifier.weight(1f)) }
                        }
                    }
                    Text(
                        "由微澜按当前身体状态算出，只读；候选无法改动这些数。",
                        style = WeilanType.Caption,
                        modifier = Modifier.padding(top = 2.dp),
                    )
                }
            }
        }

        SectionTitle("此刻在场", trailing = "${entities.size} 人")
        if (entities.isEmpty()) {
            Notice(if (state.mapEnabled) "当前还没有记录在场者；采纳候选后这里会更新。" else "这张世界卡还没有记录在场者。")
        }
        entities.forEachIndexed { _, e ->
            val name = e.str("name") ?: e.str("entity_id") ?: "未命名实体"
            val location = e.str("location")?.ifBlank { null } ?: e.str("place")?.ifBlank { null } ?: "位置未记录"
            val note = e.str("status")?.ifBlank { null } ?: e.str("summary")?.ifBlank { null }
            val isPlayer = e.str("entity_id") == "player" || e.str("role_type") == "player"
            val tag = e.str("role")?.ifBlank { null } ?: e.str("kind")?.ifBlank { null } ?: if (isPlayer) "主视角" else "在场"
            val shape = RoundedCornerShape(15.dp)
            Row(
                Modifier.fillMaxWidth().padding(bottom = 7.dp).clip(shape)
                    .background(Surface).border(1.dp, LineSoft, shape)
                    .padding(horizontal = 11.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                AvatarBadge(name, "character")
                Spacer(Modifier.width(10.dp))
                Column(Modifier.weight(1f)) {
                    Text(name, style = WeilanType.UiTitleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(
                        listOfNotNull(location, note).joinToString(" · "),
                        style = WeilanType.Meta, maxLines = 1, overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.padding(top = 3.dp),
                    )
                }
                Spacer(Modifier.width(6.dp))
                MetaChip(tag, active = isPlayer)
            }
        }

        SectionTitle("系统事件", trailing = "${state.events.size} 条")
        if (state.events.isEmpty()) {
            Notice("目前没有需要你处理的事件。")
        }
        state.events.forEach { e ->
            val eid = e.str("event_id") ?: ""
            val pending = eid !in state.ackedEventIds
            val title = e.str("title") ?: "系统事件"
            val body = e.str("description")?.ifBlank { null }
                ?: e.str("text")?.ifBlank { null }
                ?: e.str("summary")?.ifBlank { null }
            val remaining = listOf("turns_left", "remaining_turns").firstNotNullOfOrNull { key -> e.long(key) }
            val total = listOf("turns_total", "total_turns").firstNotNullOfOrNull { key -> e.long(key) }
            val progress = if (remaining != null && total != null && total > 0L) {
                (remaining.toFloat() / total.toFloat()).coerceIn(0.05f, 1f)
            } else null
            WeilanCard(
                Modifier.fillMaxWidth().padding(bottom = 8.dp),
                borderColor = if (pending) Line else LineSoft,
            ) {
                Column(Modifier.padding(12.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        MetaChip("系统", tone = "clay")
                        Spacer(Modifier.width(8.dp))
                        Text(
                            title, fontSize = 13.sp, fontWeight = FontWeight.SemiBold, color = Ink,
                            maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f),
                        )
                        Spacer(Modifier.width(6.dp))
                        if (pending) {
                            if (remaining != null) MetaChip("剩 $remaining 回合", tone = "gold")
                            else MetaChip("待处理", active = true)
                        } else {
                            MetaChip("已确认", active = false)
                        }
                    }
                    if (!body.isNullOrBlank()) {
                        Text(
                            body, style = WeilanType.Body, fontSize = 11.5.sp, lineHeight = 19.sp,
                            modifier = Modifier.padding(top = 6.dp),
                        )
                    }
                    if (progress != null) {
                        Box(
                            Modifier.fillMaxWidth().padding(top = 8.dp).height(5.dp)
                                .clip(RoundedCornerShape(999.dp)).background(SurfaceMuted),
                        ) {
                            Box(
                                Modifier.fillMaxWidth(progress).height(5.dp)
                                    .clip(RoundedCornerShape(999.dp)).background(Teal),
                            )
                        }
                    }
                    Row(
                        Modifier.fillMaxWidth().padding(top = 9.dp),
                        horizontalArrangement = Arrangement.spacedBy(7.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        if (pending) {
                            PrimaryButton("去处理", modifier = Modifier.weight(1f)) {
                                state.clickAction(eid, "confirm")
                                state.ackEvent(eid)
                            }
                            SecondaryButton("稍后", modifier = Modifier.weight(1f)) { state.ackEvent(eid) }
                        } else {
                            Text(
                                "已确认 · ${e.str("created_at")?.take(16) ?: "刚刚"}",
                                style = WeilanType.Meta,
                            )
                        }
                    }
                }
            }
        }

        SectionTitle("关系")
        val rel = view?.obj("relationship_stages")?.v ?: emptyMap()
        if (rel.isEmpty()) {
            Notice("目前还没有记下关系变化。")
        }
        rel.forEach { (k, v) ->
            val shape = RoundedCornerShape(15.dp)
            Row(
                Modifier.fillMaxWidth().padding(bottom = 7.dp).clip(shape)
                    .background(Surface).border(1.dp, LineSoft, shape)
                    .padding(horizontal = 11.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(k, style = WeilanType.UiTitleSmall, modifier = Modifier.weight(1f))
                MetaChip((v as? J.S)?.v ?: v.json(), active = true)
            }
        }

        SectionTitle("S6 只读观察（调试）")
        val s6 = view?.obj("s6_observability")
        if (s6 == null) {
            Notice("当前内核未返回 S6 只读观察字段。")
        } else {
            val fluidBudget = s6.long("fluid_budget")?.toString() ?: "未初始化"
            val sceneAnchorJson = s6.v["scene_anchor"]
            val sceneAnchorText = when (sceneAnchorJson) {
                null, is J.Null -> "未设置"
                is J.S -> sceneAnchorJson.v.ifBlank { "未设置" }
                else -> sceneAnchorJson.json()
            }
            val eventTtl = s6.obj("event_ttl")
            val species = s6.listOfObj("species_profiles")
            val relS6 = s6.listOfObj("relationships")
            val lastDelta = s6.str("last_delta_line")?.ifBlank { null }
            WeilanCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(12.dp)) {
                    Text("由微澜维护，只读；用于验收 S6 状态，不提供编辑入口。", style = WeilanType.Caption)
                    Spacer(Modifier.height(6.dp))
                    Text("液体预算：$fluidBudget", style = WeilanType.Meta)
                    Text("场景锚点：$sceneAnchorText", style = WeilanType.Meta, modifier = Modifier.padding(top = 3.dp))
                    Text(
                        "事件 TTL：共 ${eventTtl?.long("total") ?: 0L} 条 · 带 TTL ${eventTtl?.long("with_ttl") ?: 0L} · 生效 ${eventTtl?.long("active") ?: 0L} · 过期 ${eventTtl?.long("expired") ?: 0L}",
                        style = WeilanType.Meta, modifier = Modifier.padding(top = 3.dp),
                    )
                    Text("关系五变量：", style = WeilanType.Meta, modifier = Modifier.padding(top = 6.dp))
                    if (relS6.isEmpty()) {
                        Text("暂无与玩家的关系记录", style = WeilanType.Meta, color = Muted)
                    } else {
                        relS6.forEach { r ->
                            val q = r.obj("quality")
                            val quality = listOf(
                                "trust" to "信任",
                                "intimacy" to "亲密",
                                "power_gap" to "权力差",
                                "dependence" to "依赖",
                                "conflict" to "冲突",
                            ).joinToString(" · ") { (k, label) -> "$label ${q?.long(k)?.toString() ?: "-"}" }
                            Text(
                                "${r.str("relationship_id").orEmpty()} · ${(r.str("stage") ?: r.long("stage")?.toString()).orEmpty().ifBlank { "未知阶段" }} · $quality",
                                style = WeilanType.Meta, color = InkSoft,
                                modifier = Modifier.padding(top = 2.dp),
                            )
                        }
                    }
                    Text("物种档案：", style = WeilanType.Meta, modifier = Modifier.padding(top = 6.dp))
                    if (species.isEmpty()) {
                        Text("无", style = WeilanType.Meta, color = Muted)
                    } else {
                        species.forEach { sp ->
                            val flags = (sp.get("reflex_flags") as? J.A)?.v?.mapNotNull { (it as? J.S)?.v }.orEmpty()
                            Text(
                                "${sp.str("entity_id").orEmpty()} · 周期 ${sp.long("cycle_days") ?: 0L} 天 · 发情相位 ${sp.str("estrus_phase").orEmpty().ifBlank { "-" }} · 反射 ${if (flags.isEmpty()) "无" else flags.joinToString("、")}",
                                style = WeilanType.Meta, color = InkSoft,
                                modifier = Modifier.padding(top = 2.dp),
                            )
                        }
                    }
                    Text(
                        "最近 Δ：${lastDelta ?: "尚无"}",
                        style = WeilanType.Meta, color = if (lastDelta == null) Muted else Teal,
                        modifier = Modifier.padding(top = 6.dp),
                    )
                }
            }
        }
        Spacer(Modifier.height(24.dp))
    }
}

/** 世界页展示的 9 个体感读数（键与 world-sim 的 BodyReadout::to_json 一致）。 */
private val BODY_READOUT_ITEMS = listOf(
    "touch" to "触觉",
    "heat" to "热感",
    "arousal" to "唤起",
    "inhibition" to "抑制",
    "recovery" to "恢复",
    "pain" to "疼痛",
    "itch" to "刺痒",
    "constraint" to "约束",
    "reflex" to "反射",
)

/** 粗粒度标签：与 world-sim 的 BodyReadout::labels 同阈值（≥45 强、20–44 中）。 */
private fun bodyReadoutLabels(body: J.O): List<String> {
    val labels = mutableListOf<String>()
    BODY_READOUT_ITEMS.forEach { (key, label) ->
        val value = body.long(key) ?: 0L
        if (value >= 45L) labels.add("${label}强") else if (value >= 20L) labels.add("${label}中")
    }
    val flags = body.obj("flags")
    if (flags?.bool("tremor") == true) labels.add("发抖")
    if (flags?.bool("holding_breath") == true) labels.add("屏息")
    if (flags?.bool("garment_strain") == true) labels.add("衣料绷紧")
    return labels
}

/** Canvas 地图：暖青渐变底 + 淡线 + 实体标记；无坐标时保留占位空态。 */
@Composable
private fun WorldMap(entities: List<J.O>, mapEnabled: Boolean) {
    val points = entities.mapNotNull { e ->
        val x = (e.get("x") as? J.N)?.v ?: (e.get("pos_x") as? J.N)?.v
        val y = (e.get("y") as? J.N)?.v ?: (e.get("pos_y") as? J.N)?.v
        if (x != null && y != null) {
            Triple(x, y, e.str("name") ?: e.str("entity_id") ?: "?")
        } else null
    }
    val shape = RoundedCornerShape(18.dp)
    Box(
        Modifier.fillMaxWidth().height(152.dp).clip(shape)
            .background(Brush.linearGradient(listOf(Color(0xFFDDEAE2), Color(0xFFEFE5D2))))
            .border(1.dp, Line, shape),
    ) {
        Canvas(Modifier.matchParentSize()) {
            drawLine(
                Teal.copy(alpha = 0.18f),
                Offset(-size.width * 0.05f, size.height * 0.44f),
                Offset(size.width * 1.05f, size.height * 0.32f),
                strokeWidth = 1.5.dp.toPx(),
            )
            drawRoundRect(
                color = Surface.copy(alpha = 0.72f),
                topLeft = Offset(24.dp.toPx(), 22.dp.toPx()),
                size = Size(90.dp.toPx(), 52.dp.toPx()),
                cornerRadius = CornerRadius(14.dp.toPx()),
            )
            drawRoundRect(
                color = Teal.copy(alpha = 0.15f),
                topLeft = Offset(24.dp.toPx(), 22.dp.toPx()),
                size = Size(90.dp.toPx(), 52.dp.toPx()),
                cornerRadius = CornerRadius(14.dp.toPx()),
                style = Stroke(width = 1.dp.toPx()),
            )
        }
        if (!mapEnabled) {
            Text(
                "这张世界卡没有附带地图资源，先用列表展示。",
                style = WeilanType.Caption, textAlign = TextAlign.Center,
                modifier = Modifier.align(Alignment.Center).padding(horizontal = 24.dp),
            )
        } else if (points.isEmpty()) {
            Text(
                "地图占位 · 采纳候选后标记位置",
                style = WeilanType.Caption, textAlign = TextAlign.Center,
                modifier = Modifier.align(Alignment.Center),
            )
        } else {
            BoxWithConstraints(Modifier.matchParentSize()) {
                points.forEachIndexed { i, p ->
                    val fx = ((p.first % 100.0 + 100.0) % 100.0 / 100.0).toFloat()
                    val fy = ((p.second % 100.0 + 100.0) % 100.0 / 100.0).toFloat()
                    val x = maxWidth * (0.14f + fx * 0.68f)
                    val y = maxHeight * (0.20f + fy * 0.58f)
                    val color = when (i % 3) {
                        0 -> Teal
                        1 -> Gold
                        else -> Clay
                    }
                    Column(
                        Modifier.offset(x = x - 12.dp, y = y - 10.dp),
                        horizontalAlignment = Alignment.CenterHorizontally,
                    ) {
                        Box(
                            Modifier.clip(RoundedCornerShape(5.dp)).background(Surface.copy(alpha = 0.88f))
                                .border(1.dp, LineSoft, RoundedCornerShape(5.dp))
                                .padding(horizontal = 5.dp, vertical = 2.dp),
                        ) {
                            Text(p.third, fontSize = 9.sp, color = InkSoft, maxLines = 1)
                        }
                        Spacer(Modifier.height(3.dp))
                        Box(
                            Modifier.size(13.dp).clip(CircleShape).background(color)
                                .border(3.dp, Color.White, CircleShape),
                        )
                    }
                }
            }
        }
    }
}