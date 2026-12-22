// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 微澜（Weilan / ZG Kernel）第一方代码
// 本文件：App 内可拖动的系统挂件——只提示当前故事待领取的事件，按钮只登记选择，由微澜校验结算。
// 口径：不是系统悬浮窗；按当前故事与时间线隔离，按事件编号去重；不把 App 提示写入剧情。
package com.weilan.app

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.roundToInt

@Composable
internal fun SystemWidget(state: WeilanState, onOpenWorld: () -> Unit) {
    if ((!state.systemEnabled && !state.simEnabled) || state.events.isEmpty()) return
    val pending = state.events.filter { it.str("event_id") !in state.ackedEventIds }
    val latest = pending.lastOrNull() ?: state.events.lastOrNull() ?: return
    val count = pending.size

    Box(
        Modifier.fillMaxSize().padding(end = 14.dp, bottom = 116.dp),
        contentAlignment = Alignment.BottomEnd,
    ) {
        if (!state.widgetExpanded) {
        Surface(
            color = Teal,
            shape = RoundedCornerShape(24.dp),
            shadowElevation = 8.dp,
            modifier = Modifier
                .offset { IntOffset(state.widgetX.roundToInt(), state.widgetY.roundToInt()) }
                .pointerInput(Unit) {
                    detectDragGestures { change, drag ->
                        change.consume()
                        state.widgetX += drag.x
                        state.widgetY += drag.y
                    }
                }
                .clip(RoundedCornerShape(24.dp))
                .clickable { state.widgetExpanded = true },
        ) {
            Row(Modifier.padding(horizontal = 13.dp, vertical = 9.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("事", fontSize = 12.sp, color = Color.White, fontWeight = FontWeight.Bold)
                if (count > 0) {
                    Spacer(Modifier.width(6.dp))
                    Text(count.toString(), color = Color.White, fontSize = 13.sp, fontWeight = FontWeight.Bold)
                }
            }
        }
    } else {
        Surface(
            color = Surface,
            shape = RoundedCornerShape(16.dp),
            shadowElevation = 10.dp,
            modifier = Modifier
                .offset { IntOffset(state.widgetX.roundToInt(), state.widgetY.roundToInt()) }
                .padding(4.dp)
                .border(1.dp, Teal.copy(alpha = 0.7f), RoundedCornerShape(16.dp)),
        ) {
            Column(Modifier.padding(12.dp).width(250.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        "微澜提醒 · ${count} 条待处理", fontWeight = FontWeight.SemiBold, fontSize = 13.sp,
                        color = Teal, modifier = Modifier.weight(1f),
                    )
                    Text("收起", fontSize = 12.sp, color = Teal, modifier = Modifier.clickable { state.widgetExpanded = false }.padding(4.dp))
                }
                Text(
                    latest.str("title") ?: "系统事件",
                    fontSize = 14.sp, fontWeight = FontWeight.Medium, color = Ink,
                    modifier = Modifier.padding(top = 4.dp),
                )
                Text(
                    latest.str("created_at")?.take(16) ?: "刚刚",
                    fontSize = 11.sp, color = Muted, modifier = Modifier.padding(top = 2.dp),
                )
                Row(Modifier.padding(top = 9.dp), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    SmallButton("查看世界") { onOpenWorld() }
                    SmallButton("确认领取") {
                        val eid = latest.str("event_id") ?: ""
                        state.clickAction(eid, "confirm")
                        state.ackEvent(eid)
                    }
                    SmallButton("忽略") { state.ackEvent(latest.str("event_id") ?: "") }
                }
                if (pending.size > 1) {
                    Text(
                        "队列里还有 ${pending.size - 1} 条事件，可在世界页逐条处理",
                        fontSize = 11.sp, color = Muted, modifier = Modifier.padding(top = 7.dp),
                    )
                }
                Text(
                    "按住胶囊可拖动；按钮只登记选择，由微澜校验后结算。",
                    fontSize = 10.sp, color = Muted, lineHeight = 15.sp, modifier = Modifier.padding(top = 6.dp),
                )
            }
        }
    }
}
}
