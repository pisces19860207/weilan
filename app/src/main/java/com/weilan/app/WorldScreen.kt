// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 微澜（Weilan / ZG Kernel）第一方代码
// 本文件：世界页——展示「由微澜维护」的时间、状态、系统事件、地图与关系。
// 口径：页面不出现「世界模型」等实现术语；玩家只看当前故事里可见的信息，离线补算由微澜登记生效。
package com.weilan.app

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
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
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

@Composable
internal fun WorldScreen(state: WeilanState, onGoLibrary: () -> Unit) {
    if (state.sessionId == null) {
        Box(Modifier.fillMaxSize().padding(20.dp), contentAlignment = Alignment.Center) {
            WeilanCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(22.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                    Text("先打开一段故事", fontSize = 17.sp, fontWeight = FontWeight.SemiBold, color = Ink)
                    Text(
                        "世界页跟随当前故事。去库选一张角色卡或世界卡开始后，这里会显示由微澜记住的时间、地点与事件。",
                        fontSize = 13.sp, color = Muted, lineHeight = 20.sp,
                        modifier = Modifier.padding(top = 6.dp, bottom = 14.dp),
                    )
                    PrimaryButton("去库选卡", onClick = onGoLibrary)
                }
            }
        }
        return
    }

    val view = state.worldView
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 14.dp)) {
        Spacer(Modifier.height(8.dp))
        WeilanCard(Modifier.fillMaxWidth(), containerColor = InfoBg, borderColor = Teal.copy(alpha = 0.3f)) {
            Column(Modifier.padding(14.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text("此页由微澜维护", fontSize = 14.sp, fontWeight = FontWeight.SemiBold, color = InfoInk)
                        Text(
                            "时间、地点、事件与离线变化都由微澜自动记住；这里展示的是当前故事可见的部分。",
                            fontSize = 12.sp, color = InfoInk, lineHeight = 18.sp,
                            modifier = Modifier.padding(top = 4.dp),
                        )
                    }
                }
                Row(
                    Modifier.padding(top = 10.dp).horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    SmallButton("刷新") { state.refreshCurrent() }
                    SmallButton("离线补算 60 分钟") { state.catchUp(60) }
                    SmallButton("离线补算 360 分钟") { state.catchUp(360) }
                }
                if (state.catchupText.isNotBlank()) {
                    Text("最近一次补算：${state.catchupText}", fontSize = 12.sp, color = Teal, modifier = Modifier.padding(top = 6.dp))
                }
            }
        }

        if (!state.simEnabled) {
            SectionTitle("当前故事")
            WeilanCard(Modifier.fillMaxWidth(), containerColor = SurfaceMuted) {
                Text(
                    "这张角色卡只演角色，不启用世界页。要体验时间推进与系统事件，请从世界卡开始一段故事。",
                    Modifier.padding(14.dp), fontSize = 13.sp, color = Muted, lineHeight = 20.sp,
                )
            }
            Spacer(Modifier.height(24.dp))
            return@Column
        }

        SectionTitle("此刻")
        WeilanCard(Modifier.fillMaxWidth()) {
            Column(Modifier.padding(14.dp)) {
                val clock = view?.long("clock_minutes") ?: 0L
                Text(
                    "已被微澜记到第 ${view?.long("rev") ?: 0} 次变化 · 第 ${view?.long("tick") ?: 0} 个时间刻度",
                    fontSize = 12.sp, color = Muted,
                )
                Text(
                    if (clock > 0) "故事内已经走过 ${clock / 60} 小时 ${clock % 60} 分钟" else "故事内时间尚未推进",
                    fontSize = 15.sp, fontWeight = FontWeight.SemiBold, color = Ink,
                    modifier = Modifier.padding(top = 5.dp),
                )
                Text(
                    view?.str("text")?.ifBlank { "微澜还没有记下新的世界变化；继续故事后这里会自动更新。" }
                        ?: "微澜还没有记下新的世界变化；继续故事后这里会自动更新。",
                    fontSize = 14.sp, color = Ink, lineHeight = 21.sp,
                    modifier = Modifier.padding(top = 8.dp),
                )
            }
        }

        SectionTitle("发生的事", trailing = "${state.events.size} 条")
        if (state.events.isEmpty()) {
            WeilanCard(Modifier.fillMaxWidth(), containerColor = SurfaceMuted) {
                Text("目前没有需要你处理的事件。", Modifier.padding(14.dp), fontSize = 13.sp, color = Muted)
            }
        }
        state.events.forEach { e ->
            val eid = e.str("event_id") ?: ""
            WeilanCard(Modifier.fillMaxWidth().padding(vertical = 4.dp)) {
                Column(Modifier.padding(13.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(e.str("title") ?: "系统事件", fontWeight = FontWeight.SemiBold, fontSize = 14.sp, color = Ink, modifier = Modifier.weight(1f))
                        if (eid !in state.ackedEventIds) MetaChip("待处理", active = true) else MetaChip("已确认", active = false)
                    }
                    Text(
                        "${e.str("created_at")?.take(16) ?: "刚刚"}",
                        fontSize = 12.sp, color = Muted, modifier = Modifier.padding(top = 4.dp),
                    )
                    if (eid !in state.ackedEventIds) {
                        Row(Modifier.padding(top = 9.dp), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            SmallButton("确认领取") {
                                state.clickAction(eid, "confirm")
                                state.ackEvent(eid)
                            }
                            SmallButton("忽略") { state.ackEvent(eid) }
                        }
                    }
                }
            }
        }

        SectionTitle("附近的实体")
        val entities = (view?.get("visible_entities") as? J.A)?.v?.mapNotNull { it as? J.O } ?: emptyList()
        if (state.mapEnabled && entities.isNotEmpty()) {
            val points = entities.mapNotNull { e ->
                val x = (e.get("x") as? J.N)?.v ?: (e.get("pos_x") as? J.N)?.v
                val y = (e.get("y") as? J.N)?.v ?: (e.get("pos_y") as? J.N)?.v
                if (x != null && y != null) Triple(x, y, e.str("name") ?: e.str("entity_id") ?: "?") else null
            }
            if (points.isNotEmpty()) {
                Canvas(
                    Modifier.fillMaxWidth().height(170.dp)
                        .clip(RoundedCornerShape(14.dp))
                        .background(Color(0xFFE9EFF0)).padding(12.dp),
                ) {
                    val w = size.width
                    val h = size.height
                    drawRect(Color(0xFFCBD9DA), style = Stroke(2f))
                    for (p in points) {
                        val px = ((p.first % 100.0 + 100.0) % 100.0 / 100.0 * w).toFloat()
                        val py = ((p.second % 100.0 + 100.0) % 100.0 / 100.0 * h).toFloat()
                        drawCircle(Teal, radius = 8f, center = Offset(px, py))
                        drawCircle(Color.White, radius = 3f, center = Offset(px, py))
                    }
                }
                Text("地图热点：${points.joinToString("、") { it.third }}", fontSize = 12.sp, color = Muted, modifier = Modifier.padding(top = 5.dp))
            }
        } else if (state.mapEnabled) {
            Text("这张世界卡没有附带地图资源，先用列表展示。", fontSize = 12.sp, color = Muted)
        }
        entities.forEach { e ->
            WeilanCard(Modifier.fillMaxWidth().padding(vertical = 3.dp), containerColor = SurfaceMuted) {
                Text(
                    e.str("name") ?: e.str("entity_id") ?: "未命名实体",
                    Modifier.padding(11.dp), fontSize = 13.sp, color = Ink,
                )
            }
        }

        SectionTitle("关系")
        val rel = view?.obj("relationship_stages")?.v ?: emptyMap()
        if (rel.isEmpty()) {
            Text("目前还没有记下关系变化。", fontSize = 12.sp, color = Muted, modifier = Modifier.padding(bottom = 4.dp))
        }
        rel.forEach { (k, v) ->
            WeilanCard(Modifier.fillMaxWidth().padding(vertical = 3.dp), containerColor = SurfaceMuted) {
                Row(Modifier.padding(11.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(k, fontSize = 13.sp, color = Ink, modifier = Modifier.weight(1f))
                    MetaChip((v as? J.S)?.v ?: v.json(), active = true)
                }
            }
        }
        Spacer(Modifier.height(24.dp))
    }
}
