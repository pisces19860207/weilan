// 微澜（Weilan / ZG Kernel）第一方代码
package com.weilan.app

import android.net.Uri
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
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
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.weilan.kernel.KernelClient
import java.io.File
import kotlin.math.roundToInt

private val Paper = Color(0xFFF4EFE7)
private val Ink = Color(0xFF1F2A2E)
private val Teal = Color(0xFF1F6F6B)
private val Sand = Color(0xFFE8DFD2)
private val Clay = Color(0xFFB4553B)

private val WeilanColors = lightColorScheme(
    primary = Teal,
    onPrimary = Color.White,
    secondary = Clay,
    background = Paper,
    surface = Color(0xFFFFFBF5),
    onBackground = Ink,
    onSurface = Ink,
    surfaceVariant = Sand,
    outline = Color(0xFFB7A995),
)

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val root = File(filesDir, "weilan-data").absolutePath
        val state = WeilanState(KernelClient(root))
        setContent {
            MaterialTheme(colorScheme = WeilanColors) {
                WeilanApp(state)
            }
        }
    }
}

private data class TabItem(val key: String, val label: String, val glyph: String)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun WeilanApp(state: WeilanState) {
    val tabs = listOf(
        TabItem("sessions", "会话", "◉"),
        TabItem("chat", "聊天", "✎"),
        TabItem("world", "世界", "◎"),
        TabItem("cards", "卡库", "▤"),
        TabItem("more", "更多", "⋯"),
    )
    var tab by remember { mutableStateOf("sessions") }
    LaunchedEffect(Unit) { state.bootstrap() }

    Box(Modifier.fillMaxSize().background(Paper)) {
        Scaffold(
            containerColor = Paper,
            topBar = {
                TopAppBar(
                    title = {
                        Column {
                            Text("微澜 · ZG Kernel", fontWeight = FontWeight.SemiBold)
                            val sub = if (state.sessionId != null) {
                                "${state.title} · ${state.cardKind} · epoch ${state.epoch}"
                            } else "未打开会话"
                            Text(sub, fontSize = 11.sp, color = Ink.copy(alpha = 0.6f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                    },
                    colors = TopAppBarDefaults.topAppBarColors(containerColor = Paper),
                )
            },
            bottomBar = {
                NavigationBar(containerColor = Color(0xFFFFFBF5)) {
                    tabs.forEach { t ->
                        NavigationBarItem(
                            selected = tab == t.key,
                            onClick = { tab = t.key },
                            icon = { Text(t.glyph, fontSize = 18.sp) },
                            label = { Text(t.label) },
                        )
                    }
                }
            },
        ) { padding ->
            Column(Modifier.fillMaxSize().padding(padding)) {
                state.error?.let { msg ->
                    Surface(color = Color(0xFFFBE3DC), modifier = Modifier.fillMaxWidth()) {
                        Row(Modifier.padding(10.dp), verticalAlignment = Alignment.CenterVertically) {
                            Text("提示：$msg", color = Color(0xFF7A2E1C), modifier = Modifier.weight(1f), fontSize = 13.sp)
                            TextButton(onClick = { state.clearMessage() }) { Text("关闭") }
                        }
                    }
                }
                state.info?.let { msg ->
                    Surface(color = Color(0xFFE1EFEC), modifier = Modifier.fillMaxWidth()) {
                        Row(Modifier.padding(10.dp), verticalAlignment = Alignment.CenterVertically) {
                            Text(msg, color = Color(0xFF14524E), modifier = Modifier.weight(1f), fontSize = 13.sp)
                            TextButton(onClick = { state.clearMessage() }) { Text("关闭") }
                        }
                    }
                }
                Box(Modifier.weight(1f).fillMaxWidth()) {
                    when (tab) {
                        "sessions" -> SessionsScreen(state) { tab = "chat" }
                        "chat" -> ChatScreen(state)
                        "world" -> WorldScreen(state)
                        "cards" -> CardsScreen(state)
                        else -> MoreScreen(state)
                    }
                }
            }
        }
        SystemWidget(state, onOpenWorld = { tab = "world" })
    }
}

@Composable
private fun SectionTitle(text: String) {
    Text(text, fontWeight = FontWeight.SemiBold, fontSize = 16.sp, modifier = Modifier.padding(top = 12.dp, bottom = 6.dp))
}

@Composable
private fun SmallButton(label: String, enabled: Boolean = true, onClick: () -> Unit) {
    OutlinedButton(onClick = onClick, enabled = enabled, contentPadding = androidx.compose.foundation.layout.PaddingValues(horizontal = 10.dp, vertical = 4.dp)) {
        Text(label, fontSize = 12.sp)
    }
}

// ------------------------------ 首页 / 会话 ------------------------------

@Composable
private fun SessionsScreen(state: WeilanState, onOpened: () -> Unit) {
    val scroll = rememberScrollState()
    var worldId by remember { mutableStateOf("") }
    var title by remember { mutableStateOf("") }
    var cardId by remember { mutableStateOf("") }
    var kind by remember { mutableStateOf("character") }
    var personaId by remember { mutableStateOf("") }
    var seed by remember { mutableStateOf("") }
    var sim by remember { mutableStateOf(false) }
    var system by remember { mutableStateOf(false) }
    var map by remember { mutableStateOf(false) }

    Column(Modifier.fillMaxSize().verticalScroll(scroll).padding(12.dp)) {
        SectionTitle("新建会话")
        Card(colors = CardDefaults.cardColors(containerColor = Color(0xFFFFFBF5))) {
            Column(Modifier.padding(12.dp)) {
                OutlinedTextField(worldId, { worldId = it }, label = { Text("会话/世界标识（字母数字-_）") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                Spacer(Modifier.height(6.dp))
                OutlinedTextField(title, { title = it }, label = { Text("标题 / 角色名") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                Spacer(Modifier.height(6.dp))
                OutlinedTextField(cardId, { cardId = it }, label = { Text("主卡 card_id（可留空，卡库可复制）") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                Spacer(Modifier.height(6.dp))
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text("卡类型：", fontSize = 13.sp)
                    SmallButton(if (kind == "character") "● 角色卡" else "角色卡") { kind = "character" }
                    Spacer(Modifier.width(6.dp))
                    SmallButton(if (kind == "world") "● 世界卡" else "世界卡") { kind = "world" }
                }
                OutlinedTextField(personaId, { personaId = it }, label = { Text("Persona id（可留空）") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                OutlinedTextField(seed, { seed = it }, label = { Text("seed（可留空）") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    SmallButton(if (sim) "☑ 世界模拟" else "☐ 世界模拟") { sim = !sim }
                    SmallButton(if (system) "☑ 系统实体" else "☐ 系统实体") { system = !system }
                    SmallButton(if (map) "☑ 地图" else "☐ 地图") { map = !map }
                }
                Spacer(Modifier.height(6.dp))
                Button(
                    enabled = !state.busy,
                    onClick = {
                        state.createSession(worldId, title, cardId, kind, personaId, seed, sim, system, map)
                        worldId = ""; title = ""
                    },
                ) { Text(if (state.busy) "处理中…" else "创建并进入聊天") }
            }
        }

        SectionTitle("会话列表（${state.sessions.size}）")
        if (state.sessions.isEmpty()) Text("暂无会话。可先到「卡库」导入角色卡/世界卡，或直接新建。", fontSize = 13.sp, color = Ink.copy(alpha = 0.65f))
        state.sessions.forEach { s ->
            val sid = s.str("session_id") ?: ""
            Card(Modifier.fillMaxWidth().padding(vertical = 4.dp), colors = CardDefaults.cardColors(containerColor = Color(0xFFFFFBF5))) {
                Column(Modifier.padding(10.dp)) {
                    Text("${s.str("title") ?: "未命名"}  ${if (sid == state.sessionId) "● 当前" else ""}", fontWeight = FontWeight.Medium)
                    Text("id=$sid · world=${s.str("world_id")} · epoch=${s.long("epoch")} · ${s.str("card_kind")}", fontSize = 11.sp, color = Ink.copy(alpha = 0.65f))
                    Text("card=${s.str("card_id")} · persona=${s.str("persona_id")} · 挂载世界书=${(s["lorebooks"] as? J.A)?.v?.size ?: 0}", fontSize = 11.sp, color = Ink.copy(alpha = 0.55f))
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        SmallButton("打开/切换") {
                            state.openSession(sid)
                            onOpened()
                        }
                        SmallButton("刷新") { state.refreshCurrent() }
                        SmallButton("删除") { state.deleteSession(sid) }
                        SmallButton("复制 id") { cardId = s.str("card_id") ?: "" }
                    }
                }
            }
        }
        Spacer(Modifier.height(20.dp))
    }
}

// ------------------------------ 聊天 / 候选 / 提交 ------------------------------

@Composable
private fun ChatScreen(state: WeilanState) {
    if (state.sessionId == null) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
            Text("请先到「会话」打开或新建一个会话", color = Ink.copy(alpha = 0.65f))
        }
        return
    }
    var editTarget by remember { mutableStateOf<Pair<String, String>?>(null) }
    var draftEdit by remember { mutableStateOf("") }
    val listState = rememberScrollState()

    Column(Modifier.fillMaxSize()) {
        Row(Modifier.padding(horizontal = 10.dp, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            Text("状态：${state.statusText}", fontSize = 12.sp, modifier = Modifier.weight(1f), color = Ink.copy(alpha = 0.7f))
            SmallButton("刷新") { state.refreshCurrent() }
        }
        Column(Modifier.weight(1f).fillMaxWidth().verticalScroll(listState).padding(horizontal = 10.dp)) {
            state.messages.forEach { m ->
                val mid = m.str("message_id") ?: ""
                val role = m.str("role") ?: "character"
                val isPlayer = role == "player"
                val visible = m.bool("included_in_context") != false
                Card(
                    Modifier.fillMaxWidth().padding(vertical = 4.dp),
                    colors = CardDefaults.cardColors(
                        containerColor = when (role) {
                            "player" -> Color(0xFFDDEDE9)
                            "narrator", "comment" -> Color(0xFFEDE7DC)
                            else -> Color(0xFFFFFBF5)
                        },
                    ),
                ) {
                    Column(Modifier.padding(10.dp)) {
                        Text("${roleLabel(role)} · ${mid.take(18)}${if (!visible) " · 已隐藏上下文" else ""}", fontSize = 11.sp, color = Ink.copy(alpha = 0.55f))
                        Text(m.str("text") ?: "", fontSize = 15.sp, modifier = Modifier.padding(vertical = 4.dp))
                        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                            SmallButton("编辑显示") { editTarget = mid to (m.str("text") ?: "") }
                            SmallButton(if (visible) "隐藏上下文" else "恢复上下文") { state.toggleInclusion(mid, !visible) }
                            SmallButton("删除") { state.deleteMessage(mid) }
                            SmallButton("检查点") { state.checkpoint(mid) }
                            SmallButton("分支") { state.branch(mid) }
                        }
                    }
                }
            }
            if (state.draftId != null) {
                Card(
                    Modifier.fillMaxWidth().padding(vertical = 8.dp).border(1.dp, Teal, RoundedCornerShape(12.dp)),
                    colors = CardDefaults.cardColors(containerColor = Color(0xFFF2FAF8)),
                ) {
                    Column(Modifier.padding(10.dp)) {
                        Text("候选区（未提交，不写世界状态）", fontWeight = FontWeight.SemiBold, fontSize = 13.sp, color = Teal)
                        val current = state.currentVariant()
                        if (state.variants.isEmpty()) {
                            Text("尚无候选。可重试生成或放弃草稿。", fontSize = 13.sp, modifier = Modifier.padding(vertical = 6.dp))
                        } else {
                            Text("候选 ${state.variantIndex + 1}/${state.variants.size} · ${current?.str("parse_status") ?: ""}", fontSize = 11.sp, color = Ink.copy(alpha = 0.6f))
                            Text(current?.str("text_display") ?: current?.str("text_raw") ?: "", fontSize = 15.sp, modifier = Modifier.padding(vertical = 6.dp))
                            val effects = (current?.get("world_effects") as? J.A)?.v ?: emptyList()
                            Text("提议效果数：${effects.size}（提交时由世界规则校验）", fontSize = 11.sp, color = Ink.copy(alpha = 0.55f))
                            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                SmallButton("◀ 上一条", enabled = state.variantIndex > 0) { state.prevVariant() }
                                SmallButton("下一条 ▶", enabled = state.variantIndex + 1 < state.variants.size) { state.nextVariant() }
                                SmallButton("继续") { state.continueSelected() }
                            }
                        }
                        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            Button(enabled = state.variants.isNotEmpty() && !state.busy, onClick = { state.commitSelected() }) { Text("提交选中候选") }
                            SmallButton("重新生成", enabled = !state.busy) { state.regenerate() }
                            SmallButton("重试", enabled = (state.retryDraftId != null) && !state.busy) { state.retryGenerate() }
                            SmallButton("取消生成") { state.cancelGeneration() }
                            SmallButton("放弃草稿") { state.discardDraft() }
                        }
                    }
                }
            }
            Spacer(Modifier.height(12.dp))
        }
        Surface(color = Color(0xFFFFFBF5), tonalElevation = 2.dp) {
            Column(Modifier.padding(8.dp)) {
                Row(verticalAlignment = Alignment.Bottom) {
                    OutlinedTextField(
                        state.chatInput, { state.chatInput = it },
                        modifier = Modifier.weight(1f), label = { Text("输入行动或对白") }, maxLines = 4,
                    )
                    Spacer(Modifier.width(6.dp))
                    Button(enabled = !state.busy, onClick = { state.send() }) { Text(if (state.busy) "…" else "发送") }
                }
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    SmallButton("代入玩家（草稿）") { state.impersonate() }
                    SmallButton("编辑草稿输入") {
                        state.draftId?.let { state.editDraftInput(state.chatInput) }
                    }
                }
            }
        }
    }

    editTarget?.let { (mid, old) ->
        AlertDialog(
            onDismissRequest = { editTarget = null },
            title = { Text("编辑显示文本") },
            text = {
                Column {
                    Text("只改显示文本，不回溯世界状态。", fontSize = 12.sp, color = Ink.copy(alpha = 0.6f))
                    OutlinedTextField(draftEdit, { draftEdit = it }, modifier = Modifier.fillMaxWidth())
                }
            },
            confirmButton = { TextButton(onClick = { state.editMessage(mid, draftEdit); editTarget = null }) { Text("保存") } },
            dismissButton = { TextButton(onClick = { editTarget = null }) { Text("取消") } },
        )
        LaunchedEffect(mid) { draftEdit = old }
    }
}

private fun roleLabel(role: String): String = when (role) {
    "player" -> "玩家"
    "character" -> "角色"
    "narrator" -> "旁白"
    "comment" -> "批注"
    else -> role
}

// ------------------------------ 世界视图 ------------------------------

@Composable
private fun WorldScreen(state: WeilanState) {
    if (state.sessionId == null) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { Text("请先打开会话") }
        return
    }
    val view = state.worldView
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(12.dp)) {
        if (!state.simEnabled) {
            Card(colors = CardDefaults.cardColors(containerColor = Color(0xFFEDE7DC))) {
                Text("当前会话未挂载世界模拟（角色卡不显示无关入口）。", Modifier.padding(12.dp), fontSize = 13.sp)
            }
        } else {
            SectionTitle("世界摘要")
            Card(colors = CardDefaults.cardColors(containerColor = Color(0xFFFFFBF5))) {
                Column(Modifier.padding(12.dp)) {
                    Text(view?.str("text")?.ifBlank { "世界状态暂无摘要" } ?: "点击刷新获取世界视图", fontSize = 14.sp)
                    Spacer(Modifier.height(6.dp))
                    Text("world=${state.worldId} rev=${view?.long("rev") ?: 0} tick=${view?.long("tick") ?: 0} 时钟=${view?.long("clock_minutes") ?: 0} 分钟", fontSize = 11.sp, color = Ink.copy(alpha = 0.6f))
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        SmallButton("刷新视图") { state.refreshCurrent() }
                        SmallButton("离线补算 60 分钟") { state.catchUp(60) }
                        SmallButton("离线补算 360 分钟") { state.catchUp(360) }
                    }
                    if (state.catchupText.isNotBlank()) Text("补算：${state.catchupText}", fontSize = 12.sp, color = Teal)
                }
            }

            SectionTitle("玩家可见事件（${state.events.size}）")
            state.events.forEach { e ->
                Card(Modifier.fillMaxWidth().padding(vertical = 3.dp), colors = CardDefaults.cardColors(containerColor = Color(0xFFFFFBF5))) {
                    Column(Modifier.padding(10.dp)) {
                        Text(e.str("title") ?: "系统事件", fontWeight = FontWeight.Medium)
                        Text("${e.str("event_type")} · ${e.str("created_at")} · world=${e.str("world_id")} · epoch=${e.long("epoch")}", fontSize = 11.sp, color = Ink.copy(alpha = 0.6f))
                        if (e.str("event_id") !in state.ackedEventIds) {
                            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                SmallButton("确认领取") {
                                    state.clickAction(e.str("event_id") ?: "", "confirm")
                                    state.ackEvent(e.str("event_id") ?: "")
                                }
                                SmallButton("忽略") { state.ackEvent(e.str("event_id") ?: "") }
                            }
                        }
                    }
                }
            }

            SectionTitle("地图 / 可见实体")
            val entities = (view?.get("visible_entities") as? J.A)?.v?.mapNotNull { it as? J.O } ?: emptyList()
            if (state.mapEnabled && entities.isNotEmpty()) {
                val points = entities.mapNotNull { e ->
                    val x = (e.get("x") as? J.N)?.v ?: (e.get("pos_x") as? J.N)?.v
                    val y = (e.get("y") as? J.N)?.v ?: (e.get("pos_y") as? J.N)?.v
                    if (x != null && y != null) Triple(x, y, e.str("name") ?: e.str("entity_id") ?: "?") else null
                }
                if (points.isNotEmpty()) {
                    Canvas(Modifier.fillMaxWidth().height(180.dp).background(Color(0xFFE9EFF0), RoundedCornerShape(10.dp)).padding(12.dp)) {
                        val w = size.width; val h = size.height
                        drawRect(Color(0xFFCBD9DA), style = Stroke(2f))
                        for (p in points) {
                            val px = ((p.first % 100.0 + 100.0) % 100.0 / 100.0 * w).toFloat()
                            val py = ((p.second % 100.0 + 100.0) % 100.0 / 100.0 * h).toFloat()
                            drawCircle(Teal, radius = 8f, center = Offset(px, py))
                            drawCircle(Color.White, radius = 3f, center = Offset(px, py))
                        }
                    }
                    Text("Canvas 热点：${points.joinToString("、") { it.third }}", fontSize = 11.sp, color = Ink.copy(alpha = 0.6f))
                } else {
                    Text("实体未提供坐标，使用列表展示：", fontSize = 12.sp)
                }
            } else if (state.mapEnabled) {
                Text("未提供地图资源，使用列表降级展示。", fontSize = 12.sp, color = Ink.copy(alpha = 0.6f))
            }
            entities.forEach { e ->
                Card(Modifier.fillMaxWidth().padding(vertical = 3.dp), colors = CardDefaults.cardColors(containerColor = Color(0xFFFFFBF5))) {
                    Text(e.str("name") ?: e.str("entity_id") ?: e.json().take(120), Modifier.padding(10.dp), fontSize = 13.sp)
                }
            }
            SectionTitle("关系阶段")
            val rel = view?.obj("relationship_stages")?.v ?: emptyMap()
            if (rel.isEmpty()) Text("暂无关系记录", fontSize = 12.sp, color = Ink.copy(alpha = 0.6f))
            rel.forEach { (k, v) -> Text("$k：${(v as? J.S)?.v ?: v.json()}", fontSize = 13.sp) }
        }
        Spacer(Modifier.height(24.dp))
    }
}

// ------------------------------ 卡库 ------------------------------

@Composable
private fun CardsScreen(state: WeilanState) {
    val ctx = LocalContext.current
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri != null) {
            val bytes = runCatching { ctx.contentResolver.openInputStream(uri)?.use { it.readBytes() } }.getOrNull()
            if (bytes != null) state.importCardBytes(bytes, uri.lastPathSegment ?: "card")
        }
    }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(12.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(onClick = { picker.launch(arrayOf("*/*")) }) { Text("导入角色卡 / 世界卡 / 世界书") }
            SmallButton("刷新") { state.refreshCards() }
        }
        Text("支持 V2/V3 JSON 与 PNG 角色卡；导入报告与 warnings 见下方。", fontSize = 12.sp, color = Ink.copy(alpha = 0.65f), modifier = Modifier.padding(vertical = 6.dp))
        SectionTitle("已安装卡（${state.cards.size}）")
        state.cards.forEach { c ->
            val cid = c.str("card_id") ?: ""
            Card(Modifier.fillMaxWidth().padding(vertical = 4.dp), colors = CardDefaults.cardColors(containerColor = Color(0xFFFFFBF5))) {
                Column(Modifier.padding(10.dp)) {
                    Text("${c.str("name") ?: "未命名"} · ${c.str("kind")} · ${c.str("format_version")}", fontWeight = FontWeight.Medium)
                    Text("card_id=$cid", fontSize = 11.sp, color = Ink.copy(alpha = 0.6f))
                    Text("world=${c.str("world_id")} · save=${c.str("save_id")} · 来源=${c.str("source")}", fontSize = 11.sp, color = Ink.copy(alpha = 0.55f))
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        SmallButton("卸载并级联清理") { state.removeCard(cid) }
                    }
                }
            }
        }
        if (state.lastImportReport.isNotBlank()) {
            SectionTitle("最近导入/清理报告")
            Card(colors = CardDefaults.cardColors(containerColor = Color(0xFFF0F4F3))) {
                Text(state.lastImportReport, Modifier.padding(10.dp), fontSize = 11.sp)
            }
        }
        Spacer(Modifier.height(24.dp))
    }
}

// ------------------------------ 更多：人物/主题/连接/提示词/备份/系统 ------------------------------

@Composable
private fun MoreScreen(state: WeilanState) {
    var sub by remember { mutableStateOf("personas") }
    val subs = listOf(
        "personas" to "人物", "themes" to "主题", "conn" to "连接",
        "prompt" to "提示词", "backup" to "备份", "system" to "系统",
    )
    Column(Modifier.fillMaxSize()) {
        Row(Modifier.horizontalScroll(rememberScrollState()).padding(8.dp), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            subs.forEach { (k, label) -> SmallButton(if (sub == k) "● $label" else label) { sub = k } }
        }
        Box(Modifier.weight(1f)) {
            when (sub) {
                "personas" -> PersonasScreen(state)
                "themes" -> ThemesScreen(state)
                "conn" -> ConnectionsScreen(state)
                "prompt" -> PromptScreen(state)
                "backup" -> BackupScreen(state)
                else -> SystemScreen(state)
            }
        }
    }
}

@Composable
private fun PersonasScreen(state: WeilanState) {
    var pid by remember { mutableStateOf("") }
    var name by remember { mutableStateOf("") }
    var age by remember { mutableStateOf("20") }
    var editJson by remember { mutableStateOf("") }
    var selected by remember { mutableStateOf<String?>(null) }
    var recastMode by remember { mutableStateOf<String?>(null) }

    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(12.dp)) {
        SectionTitle("新建简版 Persona（姓名 + 年龄即可）")
        OutlinedTextField(pid, { pid = it }, label = { Text("persona_id") }, singleLine = true, modifier = Modifier.fillMaxWidth())
        OutlinedTextField(name, { name = it }, label = { Text("姓名") }, singleLine = true, modifier = Modifier.fillMaxWidth())
        OutlinedTextField(age, { age = it }, label = { Text("年龄（成年）") }, singleLine = true, modifier = Modifier.fillMaxWidth())
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(onClick = { state.createPersonaMinimal(pid.trim(), name.trim(), age.toIntOrNull() ?: 20) }) { Text("保存 Persona") }
            SmallButton("刷新") { state.refreshPersonas() }
        }
        SectionTitle("Persona 库（${state.personas.size}）")
        state.personas.forEach { p ->
            val id = p.str("persona_id") ?: ""
            Card(Modifier.fillMaxWidth().padding(vertical = 3.dp), colors = CardDefaults.cardColors(containerColor = Color(0xFFFFFBF5))) {
                Column(Modifier.padding(10.dp)) {
                    Text("${p.str("name") ?: "?"} · id=$id", fontWeight = FontWeight.Medium)
                    Text("updated=${p.str("updated_at")}", fontSize = 11.sp, color = Ink.copy(alpha = 0.55f))
                    Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        SmallButton("展开档案") {
                            selected = id
                            editJson = p.obj("persona")?.json() ?: "{}"
                        }
                        SmallButton("绑定当前会话") { state.bindPersona(id) }
                        SmallButton("重铸 Migrate") { recastMode = "migrate" }
                        SmallButton("重铸 Branch") { recastMode = "branch" }
                    }
                }
            }
        }
        selected?.let { id ->
            SectionTitle("详细档案（$id）")
            OutlinedTextField(editJson, { editJson = it }, modifier = Modifier.fillMaxWidth().height(180.dp), label = { Text("Persona JSON（按 M2 校验）") })
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button(onClick = { state.savePersonaJson(editJson) }) { Text("保存详细档案") }
                SmallButton("关闭") { selected = null }
            }
        }
        recastMode?.let { mode ->
            AlertDialog(
                onDismissRequest = { recastMode = null },
                title = { Text("重铸 Persona（$mode）") },
                text = { Text("重铸不会静默覆盖。请填写要绑定/重铸的 persona_id；Branch 还需当前某条消息 id，Migrate 直接替换快照。") },
                confirmButton = {
                    TextButton(onClick = { selected?.let { state.recastPersona(it, mode, "") }; recastMode = null }) { Text("确认（使用已选 Persona）") }
                },
                dismissButton = { TextButton(onClick = { recastMode = null }) { Text("取消") } },
            )
        }
        Spacer(Modifier.height(24.dp))
    }
}

@Composable
private fun ThemesScreen(state: WeilanState) {
    var themeJson by remember { mutableStateOf("") }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(12.dp)) {
        SectionTitle("主题包（声明式 token + assets，不执行 CSS/JS）")
        OutlinedTextField(themeJson, { themeJson = it }, label = { Text("粘贴 theme.json") }, modifier = Modifier.fillMaxWidth().height(130.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(onClick = { runCatching { state.importThemeJson(themeJson) }.onFailure { state.error = "主题 JSON 非法" } }) { Text("导入主题") }
            SmallButton("刷新") { state.refreshThemes() }
        }
        SectionTitle("主题列表（当前：${state.activeTheme ?: "默认"}）")
        state.themes.forEach { t ->
            val id = t.str("theme_id") ?: ""
            Card(Modifier.fillMaxWidth().padding(vertical = 3.dp), colors = CardDefaults.cardColors(containerColor = Color(0xFFFFFBF5))) {
                Column(Modifier.padding(10.dp)) {
                    Text("${t.str("name")} · $id · v${t.str("version")}", fontWeight = FontWeight.Medium)
                    Text("extends=${t.str("extends") ?: "无"}", fontSize = 11.sp, color = Ink.copy(alpha = 0.55f))
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        SmallButton("应用到当前会话") { state.applyTheme(id) }
                        SmallButton("移除") { state.removeTheme(id) }
                    }
                }
            }
        }
        Spacer(Modifier.height(24.dp))
    }
}

@Composable
private fun ConnectionsScreen(state: WeilanState) {
    var id by remember { mutableStateOf("") }
    var name by remember { mutableStateOf("") }
    var base by remember { mutableStateOf("https://api.openai.com/v1") }
    var model by remember { mutableStateOf("") }
    var ctx by remember { mutableStateOf("8192") }
    var maxOut by remember { mutableStateOf("1024") }
    var secretRef by remember { mutableStateOf("main") }
    var temp by remember { mutableStateOf("") }
    var bind by remember { mutableStateOf(true) }

    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(12.dp)) {
        SectionTitle("连接档案（密钥只走 secret_ref，不落明文）")
        state.connections.forEach { p ->
            Card(Modifier.fillMaxWidth().padding(vertical = 3.dp), colors = CardDefaults.cardColors(containerColor = Color(0xFFFFFBF5))) {
                Column(Modifier.padding(10.dp)) {
                    Text("${p.str("name")} · ${p.str("profile_id")}", fontWeight = FontWeight.Medium)
                    Text("${p.str("api_base")} · model=${p.str("model")} · ctx=${p.long("context_window")} · secret_ref=${p.str("secret_ref") ?: "无"}", fontSize = 11.sp, color = Ink.copy(alpha = 0.6f))
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        SmallButton("载入编辑") {
                            id = p.str("profile_id") ?: ""; name = p.str("name") ?: ""
                            base = p.str("api_base") ?: ""; model = p.str("model") ?: ""
                            ctx = (p.long("context_window") ?: 8192L).toString()
                            maxOut = (p.long("max_output_tokens") ?: 1024L).toString()
                            secretRef = p.str("secret_ref") ?: ""
                            temp = p.num("temperature")?.toString() ?: ""
                        }
                        SmallButton("测试连接") { state.testConnection(p.str("api_base") ?: "", p.str("model") ?: "", p.str("secret_ref") ?: "") }
                        SmallButton("删除") { state.deleteConnection(p.str("profile_id") ?: "") }
                    }
                }
            }
        }
        if (state.profileTestResult.isNotBlank()) Text("测试结果：${state.profileTestResult}", fontSize = 12.sp, color = Teal, modifier = Modifier.padding(vertical = 4.dp))

        SectionTitle("编辑 / 新建档案")
        OutlinedTextField(id, { id = it }, label = { Text("profile_id") }, singleLine = true, modifier = Modifier.fillMaxWidth())
        OutlinedTextField(name, { name = it }, label = { Text("显示名") }, singleLine = true, modifier = Modifier.fillMaxWidth())
        OutlinedTextField(base, { base = it }, label = { Text("api_base（云端必须 https；本地回环可 http）") }, singleLine = true, modifier = Modifier.fillMaxWidth())
        OutlinedTextField(model, { model = it }, label = { Text("model") }, singleLine = true, modifier = Modifier.fillMaxWidth())
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedTextField(ctx, { ctx = it }, label = { Text("context_window") }, modifier = Modifier.weight(1f))
            OutlinedTextField(maxOut, { maxOut = it }, label = { Text("max_output_tokens") }, modifier = Modifier.weight(1f))
            OutlinedTextField(temp, { temp = it }, label = { Text("temperature") }, modifier = Modifier.weight(1f))
        }
        OutlinedTextField(secretRef, { secretRef = it }, label = { Text("secret_ref（引用名，非密钥）") }, singleLine = true, modifier = Modifier.fillMaxWidth())
        Row(verticalAlignment = Alignment.CenterVertically) {
            SmallButton(if (bind) "☑ 保存后绑定当前会话" else "☐ 保存后绑定当前会话") { bind = !bind }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(onClick = {
                state.saveConnection(id, name, base, model, ctx.toIntOrNull() ?: 8192, maxOut.toIntOrNull() ?: 1024, secretRef, temp, bind)
            }) { Text("保存档案") }
            SmallButton("刷新") { state.refreshConnections() }
        }

        SectionTitle("本次进程内存密钥（不落盘 / 不进备份 / 不进日志）")
        OutlinedTextField(state.apiKeyInput, { state.apiKeyInput = it }, label = { Text("API 密钥（= 上方 secret_ref 对应的值）") }, singleLine = true, modifier = Modifier.fillMaxWidth())
        Button(onClick = { state.setMemorySecret(secretRef, state.apiKeyInput) }) { Text("仅保存到进程内存") }
        Text("已缓存引用：${state.secrets.keys.joinToString("、").ifEmpty { "无" }}", fontSize = 11.sp, color = Ink.copy(alpha = 0.6f))
        Spacer(Modifier.height(24.dp))
    }
}

@Composable
private fun PromptScreen(state: WeilanState) {
    var profileId by remember { mutableStateOf("default") }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(12.dp)) {
        SectionTitle("提示词档案（4 个可选槽位 + author_note_depth；固定核心不可关闭）")
        OutlinedTextField(profileId, { profileId = it }, label = { Text("profile_id") }, singleLine = true, modifier = Modifier.fillMaxWidth())
        OutlinedTextField(state.promptSlotsText, { state.promptSlotsText = it }, label = { Text("slots JSON：main_prompt / author_note / post_history_instructions / system_prompt") }, modifier = Modifier.fillMaxWidth().height(170.dp))
        OutlinedTextField(state.authorNoteDepth, { state.authorNoteDepth = it }, label = { Text("author_note_depth（0–64）") }, singleLine = true, modifier = Modifier.fillMaxWidth())
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(onClick = { state.savePromptProfile(profileId, state.promptSlotsText, state.authorNoteDepth) }) { Text("保存提示词档案") }
            SmallButton("读取") { state.refreshPrompt(profileId) }
        }
        Text("只影响下一回合/下一候选；不能覆盖输出协议与固定核心。", fontSize = 12.sp, color = Ink.copy(alpha = 0.65f), modifier = Modifier.padding(top = 6.dp))
        Spacer(Modifier.height(24.dp))
    }
}

@Composable
private fun BackupScreen(state: WeilanState) {
    val ctx = LocalContext.current
    var pendingContent by remember { mutableStateOf("") }
    var pendingName by remember { mutableStateOf("export.json") }
    val saver = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/json")) { uri: Uri? ->
        if (uri != null) {
            ctx.contentResolver.openOutputStream(uri)?.use { it.write(pendingContent.toByteArray(Charsets.UTF_8)) }
            state.info = "已通过系统文件选择器保存"
        }
    }
    val openBackup = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri != null) {
            val text = runCatching { ctx.contentResolver.openInputStream(uri)?.bufferedReader(Charsets.UTF_8)?.use { it.readText() } }.getOrNull()
            if (text != null) state.importBackupContent(text)
        }
    }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(12.dp)) {
        SectionTitle("聊天导出")
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(onClick = { state.exportChat("jsonl") }) { Text("生成 JSONL") }
            SmallButton("生成 TXT") { state.exportChat("txt") }
        }
        SectionTitle("整包备份 / 恢复（不含 API 密钥）")
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(onClick = { state.exportBackup() }) { Text("生成备份") }
            SmallButton("从文件恢复备份") { openBackup.launch(arrayOf("*/*")) }
        }
        if (state.lastExportName.isNotBlank()) {
            Text("上次导出：${state.lastExportName}（${state.lastExportContent.length} 字符）", fontSize = 12.sp, modifier = Modifier.padding(vertical = 6.dp))
            Button(onClick = {
                pendingContent = state.lastExportContent
                pendingName = state.lastExportName
                saver.launch(pendingName)
            }) { Text("通过系统文件选择器保存") }
        }
        if (state.lastImportReport.isNotBlank()) {
            SectionTitle("最近导入报告")
            Card(colors = CardDefaults.cardColors(containerColor = Color(0xFFF0F4F3))) {
                Text(state.lastImportReport, Modifier.padding(10.dp), fontSize = 11.sp)
            }
        }
        Spacer(Modifier.height(24.dp))
    }
}

@Composable
private fun SystemScreen(state: WeilanState) {
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(12.dp)) {
        SectionTitle("系统挂件（App 内，不是系统悬浮窗）")
        SmallButton(if (state.widgetAutoPopup) "自动弹出：开" else "自动弹出：关") { state.widgetAutoPopup = !state.widgetAutoPopup }
        Text("挂件按 world_id + epoch 隔离，按 event_id 去重；App 自身提示不进入挂件/剧情/LLM。挂件按钮只登记动作，由世界模型结算校验。", fontSize = 12.sp, color = Ink.copy(alpha = 0.7f), modifier = Modifier.padding(top = 8.dp))
        SectionTitle("核心内核")
        Text("契约版本：${state.client.version()}\n存储：world-store SQLite（Rust 内核唯一事实权威）", fontSize = 12.sp)
        Spacer(Modifier.height(24.dp))
    }
}

// ------------------------------ 系统挂件（App 内） ------------------------------

@Composable
private fun SystemWidget(state: WeilanState, onOpenWorld: () -> Unit) {
    if ((!state.systemEnabled && !state.simEnabled) || state.events.isEmpty()) return
    val pending = state.events.filter { it.str("event_id") !in state.ackedEventIds }
    val latest = pending.lastOrNull() ?: state.events.lastOrNull() ?: return
    val count = pending.size
    if (!state.widgetExpanded) {
        Surface(
            color = Teal,
            shape = RoundedCornerShape(22.dp),
            shadowElevation = 6.dp,
            modifier = Modifier
                .offset { IntOffset(state.widgetX.roundToInt(), state.widgetY.roundToInt()) }
                .pointerInput(Unit) {
                    detectDragGestures { change, drag ->
                        change.consume()
                        state.widgetX += drag.x; state.widgetY += drag.y
                    }
                }
                .clickable { state.widgetExpanded = true }
                .padding(2.dp),
        ) {
            Row(Modifier.padding(horizontal = 10.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("🔔", fontSize = 16.sp)
                if (count > 0) {
                    Spacer(Modifier.width(4.dp))
                    Text(count.toString(), color = Color.White, fontSize = 13.sp, fontWeight = FontWeight.Bold)
                }
            }
        }
    } else {
        Surface(
            color = Color(0xFFFFFBF5),
            shape = RoundedCornerShape(14.dp),
            shadowElevation = 8.dp,
            modifier = Modifier
                .offset { IntOffset(state.widgetX.roundToInt(), state.widgetY.roundToInt()) }
                .padding(4.dp)
                .border(1.dp, Teal, RoundedCornerShape(14.dp)),
        ) {
            Column(Modifier.padding(10.dp).width(240.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text("系统挂件 · ${count} 条待处理", fontWeight = FontWeight.SemiBold, fontSize = 13.sp, color = Teal, modifier = Modifier.weight(1f))
                    Text("[收起]", fontSize = 12.sp, color = Teal, modifier = Modifier.clickable { state.widgetExpanded = false })
                }
                Text("world=${latest.str("world_id")} · epoch=${latest.long("epoch")}", fontSize = 10.sp, color = Ink.copy(alpha = 0.55f))
                Text(latest.str("title") ?: "系统事件", fontSize = 14.sp, modifier = Modifier.padding(vertical = 4.dp))
                Text(latest.str("created_at") ?: "", fontSize = 10.sp, color = Ink.copy(alpha = 0.55f))
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    SmallButton("展开详情") { onOpenWorld() }
                    SmallButton("确认") {
                        val eid = latest.str("event_id") ?: ""
                        state.clickAction(eid, "confirm")
                        state.ackEvent(eid)
                    }
                    SmallButton("忽略") { state.ackEvent(latest.str("event_id") ?: "") }
                }
                if (pending.size > 1) {
                    Text("队列：还有 ${pending.size - 1} 条合并事件", fontSize = 11.sp, color = Ink.copy(alpha = 0.65f))
                }
                Row(Modifier.padding(top = 4.dp)) {
                    Text("按住标题可拖动挂件", fontSize = 10.sp, color = Ink.copy(alpha = 0.5f))
                }
            }
        }
    }
}