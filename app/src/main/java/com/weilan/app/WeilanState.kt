// 微澜（Weilan / ZG Kernel）第一方代码
package com.weilan.app

import android.os.Handler
import android.os.Looper
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.weilan.kernel.KernelClient
import com.weilan.kernel.KernelException
import java.util.concurrent.atomic.AtomicBoolean

fun J.O.listOfObj(key: String): List<J.O> =
    (this[key] as? J.A)?.v?.mapNotNull { it as? J.O } ?: emptyList()

fun J.O.text(key: String): String = this[key]?.let { v ->
    when (v) {
        is J.S -> v.v
        is J.N -> if (v.v == v.v.toLong().toDouble()) v.v.toLong().toString() else v.v.toString()
        is J.B -> if (v.v) "true" else "false"
        is J.O -> v.json()
        is J.A -> v.json()
        J.Null -> ""
    }
} ?: ""

data class TransportProfile(
    val profileId: String,
    val name: String,
    val apiBase: String,
    val model: String,
    val contextWindow: Int,
    val maxOutputTokens: Int,
    val secretRef: String,
    val temperature: Double?,
)

class WeilanState(val client: KernelClient) {
    private val main = Handler(Looper.getMainLooper())
    private val cancelFlag = AtomicBoolean(false)

    var busy by mutableStateOf(false); private set
    var error by mutableStateOf<String?>(null)
    var info by mutableStateOf<String?>(null)

    var sessions by mutableStateOf<List<J.O>>(emptyList()); private set
    var currentSessionId by mutableStateOf<String?>(null); private set
    var sessionMeta by mutableStateOf<J.O?>(null); private set
    var messages by mutableStateOf<List<J.O>>(emptyList()); private set

    var chatInput by mutableStateOf("")
    var draftId by mutableStateOf<String?>(null); private set
    var retryDraftId by mutableStateOf<String?>(null); private set
    var variants by mutableStateOf<List<J.O>>(emptyList()); private set
    var variantIndex by mutableStateOf(0); private set
    var statusText by mutableStateOf("空闲"); private set

    var worldView by mutableStateOf<J.O?>(null); private set
    var events by mutableStateOf<List<J.O>>(emptyList()); private set
    var seenEventIds = mutableSetOf<String>()
    var ackedEventIds = mutableSetOf<String>()
    var widgetExpanded by mutableStateOf(false)
    var widgetAutoPopup by mutableStateOf(true)
    var widgetX by mutableStateOf(0f)
    var widgetY by mutableStateOf(120f)
    var catchupText by mutableStateOf(""); private set

    var cards by mutableStateOf<List<J.O>>(emptyList()); private set
    var personas by mutableStateOf<List<J.O>>(emptyList()); private set
    var themes by mutableStateOf<List<J.O>>(emptyList()); private set
    var activeTheme by mutableStateOf<String?>(null); private set
    var connections by mutableStateOf<List<J.O>>(emptyList()); private set
    var promptProfile by mutableStateOf<J.O?>(null); private set
    var promptSlotsText by mutableStateOf("")
    var authorNoteDepth by mutableStateOf("2")
    var apiKeyInput by mutableStateOf("")
    val secrets = mutableMapOf<String, String>() // 仅进程内存，不落盘、不进备份

    var profileTestResult by mutableStateOf(""); private set
    var lastExportName by mutableStateOf(""); private set
    var lastExportContent by mutableStateOf(""); private set
    var lastImportReport by mutableStateOf(""); private set

    val sessionId: String? get() = currentSessionId
    val epoch: Long get() = sessionMeta?.long("epoch") ?: 1L
    val worldId: String? get() = sessionMeta?.str("world_id")
    val title: String get() = sessionMeta?.str("title") ?: ""
    val cardKind: String get() = sessionMeta?.str("card_kind") ?: "character"
    val simEnabled: Boolean get() = sessionMeta?.bool("sim_enabled") == true
    val systemEnabled: Boolean get() = sessionMeta?.bool("system_enabled") == true
    val mapEnabled: Boolean get() = sessionMeta?.bool("map_enabled") == true

    private fun ui(block: () -> Unit) { main.post { block() } }

    private fun errText(e: Throwable): String = when (e) {
        is KernelException -> e.message ?: "内核调用失败"
        else -> e.message ?: "操作失败"
    }

    fun clearMessage() { error = null; info = null }

    private fun runBg(work: () -> Unit) {
        if (busy) return
        busy = true
        Thread {
            try { work() }
            catch (e: Throwable) { ui { error = errText(e); statusText = "失败" } }
            finally { ui { busy = false } }
        }.start()
    }

    fun bootstrap() = runBg {
        val sessions = (client.call("list_sessions", jObj()) as J.O).listOfObj("sessions")
        val cards = (client.call("list_cards", jObj()) as J.O).listOfObj("cards")
        val personas = (client.call("list_personas", jObj()) as J.O).listOfObj("personas")
        val themeData = client.call("list_themes", jObj()) as J.O
        val themeList = (themeData["themes"] as? J.A)?.v?.mapNotNull { it as? J.O } ?: emptyList()
        val conns = (client.call("list_connection_profiles", jObj()) as J.O).listOfObj("profiles")
        val prompt = client.call("get_prompt_profile", jObj("profile_id" to jStr("default"))) as J.O
        val current = currentSessionId
        ui {
            this.sessions = sessions; this.cards = cards; this.personas = personas
            themes = themeList; activeTheme = themeData.str("active")
            connections = conns; promptProfile = prompt
            promptSlotsText = prompt.obj("slots")?.json() ?: "{}"
            authorNoteDepth = (prompt.long("author_note_depth") ?: 2L).toString()
        }
        if (current != null && sessions.any { it.str("session_id") == current }) openSessionSync(current)
    }

    fun refreshSessions() = runBg {
        val data = client.call("list_sessions", jObj()) as J.O
        val list = data.listOfObj("sessions")
        ui { sessions = list; editSessionFieldForTest() }
    }

    private fun editSessionFieldForTest() {}

    fun refreshCards() = runBg {
        val list = (client.call("list_cards", jObj()) as J.O).listOfObj("cards")
        ui { cards = list }
    }

    fun refreshPersonas() = runBg {
        val list = (client.call("list_personas", jObj()) as J.O).listOfObj("personas")
        ui { personas = list }
    }

    fun refreshThemes() = runBg {
        val data = client.call("list_themes", jObj()) as J.O
        val list = (data["themes"] as? J.A)?.v?.mapNotNull { it as? J.O } ?: emptyList()
        ui { themes = list; activeTheme = data.str("active") }
    }

    fun refreshConnections() = runBg {
        val list = (client.call("list_connection_profiles", jObj()) as J.O).listOfObj("profiles")
        ui { connections = list }
    }

    fun refreshPrompt(profileId: String = "default") = runBg {
        val p = client.call("get_prompt_profile", jObj("profile_id" to jStr(profileId))) as J.O
        ui {
            promptProfile = p
            promptSlotsText = p.obj("slots")?.json() ?: "{}"
            authorNoteDepth = (p.long("author_note_depth") ?: 2L).toString()
        }
    }

    fun openSession(id: String) = runBg {
        val opened = client.call("open_world", jObj("session_id" to jStr(id))) as J.O
        val meta = opened.obj("session")
        val msgs = (client.call("list_messages", jObj("session_id" to jStr(id))) as J.O).listOfObj("messages")
        val evData = client.call("list_system_events", jObj("session_id" to jStr(id))) as J.O
        val evs = evData.listOfObj("events")
        val slice = runCatching { client.call("get_state_slice", jObj("session_id" to jStr(id))) as J.O }.getOrNull()
        ui {
            currentSessionId = id
            sessionMeta = meta
            messages = msgs
            events = evs
            worldView = slice
            chatInput = ""
            draftId = null
            retryDraftId = null
            variants = emptyList()
            variantIndex = 0
            statusText = "已打开会话"
            error = null
            if (widgetAutoPopup && evs.any { e -> e.str("event_id") !in ackedEventIds && e.str("event_id") !in seenEventIds }) {
                widgetExpanded = true
            }
            evs.forEach { e -> e.str("event_id")?.let { seenEventIds.add(it) } }
        }
    }

    fun refreshCurrent() {
        val id = currentSessionId ?: return
        runBg {
            val msgs = (client.call("list_messages", jObj("session_id" to jStr(id))) as J.O).listOfObj("messages")
            val evs = (client.call("list_system_events", jObj("session_id" to jStr(id))) as J.O).listOfObj("events")
            val slice = runCatching { client.call("get_state_slice", jObj("session_id" to jStr(id))) as J.O }.getOrNull()
            ui { messages = msgs; events = evs; worldView = slice }
        }
    }

    fun createSession(
        worldId: String, title: String, cardId: String, cardKind: String, personaId: String,
        seed: String, sim: Boolean, system: Boolean, map: Boolean,
    ) {
        if (worldId.isBlank()) { error = "请填写世界/会话标识（字母数字、-、_）"; return }
        clearMessage()
        runBg {
            val req = jObj(
                "world_id" to jStr(worldId.trim()),
                "session_id" to jStr(worldId.trim()),
                "title" to jStr(title.ifBlank { "新会话" }),
                "card_id" to jStr(cardId),
                "card_kind" to jStr(cardKind),
                "persona_id" to jStr(personaId),
                "seed" to jStr(seed.ifBlank { "weilan-$worldId" }),
                "sim_enabled" to jBool(sim),
                "system_enabled" to jBool(system),
                "map_enabled" to jBool(map),
            )
            client.call("create_world", req)
            val list = (client.call("list_sessions", jObj()) as J.O).listOfObj("sessions")
            ui { sessions = list }
            openSessionSync(worldId.trim())
        }
    }

    private fun openSessionSync(id: String) {
        val opened = client.call("open_world", jObj("session_id" to jStr(id))) as J.O
        val meta = opened.obj("session")
        val msgs = (client.call("list_messages", jObj("session_id" to jStr(id))) as J.O).listOfObj("messages")
        val evs = (client.call("list_system_events", jObj("session_id" to jStr(id))) as J.O).listOfObj("events")
        val slice = runCatching { client.call("get_state_slice", jObj("session_id" to jStr(id))) as J.O }.getOrNull()
        ui {
            currentSessionId = id; sessionMeta = meta; messages = msgs; events = evs
            worldView = slice; draftId = null; retryDraftId = null; variants = emptyList()
            statusText = "会话已创建"; error = null
        }
    }

    fun switchSession(id: String) = runBg {
        val switched = client.call("switch_world", jObj("session_id" to jStr(id))) as J.O
        ui {
            currentSessionId = id
            statusText = "已切换世界（epoch=${switched.long("epoch")}）"
            draftId = null; retryDraftId = null; variants = emptyList()
        }
        openSessionSync(id)
    }

    fun deleteSession(id: String) = runBg {
        client.call("delete_session", jObj("session_id" to jStr(id)))
        val list = (client.call("list_sessions", jObj()) as J.O).listOfObj("sessions")
        ui {
            sessions = list
            if (currentSessionId == id) { currentSessionId = null; sessionMeta = null; messages = emptyList(); events = emptyList(); worldView = null }
        }
    }

    private fun resolveProfile(sid: String): TransportProfile? {
        val meta = (client.call("open_world", jObj("session_id" to jStr(sid))) as J.O).obj("session")
        val pid = meta?.str("profile_id")
        val all = (client.call("list_connection_profiles", jObj()) as J.O).listOfObj("profiles")
        val chosen = all.firstOrNull { it.str("profile_id") == pid } ?: all.firstOrNull()
        if (chosen == null) return null
        return TransportProfile(
            profileId = chosen.str("profile_id") ?: "",
            name = chosen.str("name") ?: "",
            apiBase = chosen.str("api_base") ?: "",
            model = chosen.str("model") ?: "",
            contextWindow = (chosen.long("context_window") ?: 8192L).toInt(),
            maxOutputTokens = (chosen.long("max_output_tokens") ?: 1024L).toInt(),
            secretRef = chosen.str("secret_ref") ?: "",
            temperature = chosen.num("temperature"),
        )
    }

    private fun httpMessages(sid: String, playerInput: String): List<Pair<String, String>> {
        val slice = runCatching { client.call("get_state_slice", jObj("session_id" to jStr(sid))) as J.O }.getOrNull()
        val worldText = slice?.str("text") ?: ""
        val system = buildString {
            append("你在演绎角色卡《").append(title.ifBlank { "角色" }).append("》。保持角色口吻，不替玩家决定行动。")
            if (worldText.isNotBlank()) { append("\n[玩家可见世界摘要]\n").append(worldText.take(1800)) }
            append("\n[输出协议]\n正常叙事可按 <world_effects>{\"ops\":[]}</world_effects> 附带结构化效果；无效果可省略。")
        }
        val history = (client.call("list_messages", jObj("session_id" to jStr(sid))) as J.O).listOfObj("messages")
            .filter { it.bool("included_in_context") != false }
            .takeLast(20)
            .map { m ->
                val role = when (m.str("role")) { "player" -> "user"; "narrator", "comment", "system" -> "system"; else -> "assistant" }
                role to (m.str("text") ?: "")
            }
        return listOf("system" to system) + history + ("user" to playerInput)
    }

    private fun generateNow(sid: String, did: String, continueVariantId: String?, playerInput: String) {
        val profile = resolveProfile(sid)
        if (profile == null) {
            ui { error = "尚未配置连接档案，请到「更多 → 连接」创建并绑定"; retryDraftId = did; statusText = "等待连接档案" }
            return
        }
        val baseError = LlmHttp.validateBase(profile.apiBase)
        if (baseError != null) { ui { error = baseError; retryDraftId = did; statusText = "连接配置错误" }; return }
        val key = secrets[profile.secretRef] ?: ""
        if (profile.apiBase.startsWith("https://") && key.isBlank()) {
            ui { error = "未在本次会话内存中提供 API 密钥（不会落盘），请先到连接页设置"; retryDraftId = did; statusText = "缺少密钥" }
            return
        }
        cancelFlag.set(false)
        ui { statusText = "正在请求模型…" }
        val result = LlmHttp.postChat(
            apiBase = profile.apiBase,
            apiKey = key,
            model = profile.model,
            messages = httpMessages(sid, playerInput),
            maxTokens = profile.maxOutputTokens.coerceIn(64, 8192),
            temperature = profile.temperature,
            isCancelled = { cancelFlag.get() },
        )
        if (!result.ok) {
            ui { error = "${result.message}（${result.errorCode}）"; retryDraftId = did; statusText = "生成失败，状态未变" }
            return
        }
        val req = jObj(
            "session_id" to jStr(sid), "epoch" to jLong(epoch), "draft_id" to jStr(did),
            "raw_response" to jStr(result.text), "model" to jStr(profile.model),
        )
        if (continueVariantId != null) {
            val merged = linkedMapOf<String, J>().apply { putAll(req.v); put("continue_variant_id", jStr(continueVariantId)) }
            val variant = client.call("continue_message", J.O(merged)) as J.O
            ui {
                variants = variants + variant; variantIndex = variants.size - 1
                retryDraftId = null; statusText = "已生成续写候选（未提交）"
            }
        } else {
            val variant = client.call("generate_variant", req) as J.O
            ui {
                variants = variants + variant; variantIndex = variants.size - 1
                retryDraftId = null; statusText = "已生成候选（未提交世界状态）"
            }
        }
    }

    fun send() {
        val text = chatInput.trim()
        if (text.isEmpty()) { error = "请输入内容"; return }
        val sid = currentSessionId ?: run { error = "请先打开或创建会话"; return }
        clearMessage()
        runBg {
            val draft = client.call(
                "begin_turn",
                jObj("session_id" to jStr(sid), "epoch" to jLong(epoch), "player_input" to jStr(text)),
            ) as J.O
            val did = draft.str("draft_id") ?: throw IllegalStateException("草稿缺少 draft_id")
            lastInputForDraft = text
            ui { draftId = did; chatInput = ""; variants = emptyList(); variantIndex = 0; statusText = "草稿已建立" }
            generateNow(sid, did, null, text)
        }
    }

    fun retryGenerate() {
        val did = retryDraftId ?: draftId ?: return
        val sid = currentSessionId ?: return
        clearMessage()
        runBg { retryGenerateInner(sid, did) }
    }

    private fun retryGenerateInner(sid: String, did: String) {
        // 用草稿保存的玩家输入重试；不重新 begin_turn，避免重复草稿。
        generateNow(sid, did, null, lastInputForDraft.ifBlank { "（继续）" })
    }
    private var lastInputForDraft: String = ""

    fun regenerate() {
        val did = draftId ?: return
        val sid = currentSessionId ?: return
        clearMessage()
        runBg { generateNow(sid, did, null, lastInputForDraft.ifBlank { "（重新生成）" }) }
    }

    fun continueSelected() {
        val did = draftId ?: return
        val sid = currentSessionId ?: return
        val parent = variants.getOrNull(variantIndex)?.str("variant_id") ?: run { error = "没有可续写的候选"; return }
        clearMessage()
        runBg { generateNow(sid, did, parent, lastInputForDraft.ifBlank { "（续写）" }) }
    }

    fun prevVariant() { if (variantIndex > 0) variantIndex -= 1 }
    fun nextVariant() { if (variantIndex + 1 < variants.size) variantIndex += 1 }

    fun commitSelected() {
        val did = draftId ?: return
        val sid = currentSessionId ?: return
        val variant = variants.getOrNull(variantIndex) ?: run { error = "请先生成候选"; return }
        val vid = variant.str("variant_id") ?: return
        clearMessage()
        runBg {
            val res = client.call(
                "commit_turn",
                jObj("session_id" to jStr(sid), "epoch" to jLong(epoch), "draft_id" to jStr(did), "variant_id" to jStr(vid)),
            ) as J.O
            val msgs = (client.call("list_messages", jObj("session_id" to jStr(sid))) as J.O).listOfObj("messages")
            val slice = runCatching { client.call("get_state_slice", jObj("session_id" to jStr(sid))) as J.O }.getOrNull()
            val evs = (client.call("list_system_events", jObj("session_id" to jStr(sid))) as J.O).listOfObj("events")
            ui {
                messages = msgs; worldView = slice; events = evs
                draftId = null; retryDraftId = null; variants = emptyList(); variantIndex = 0
                statusText = "已提交：rev=${res.long("rev")} 效果=${res.long("effects_applied")}"
                error = null
            }
        }
    }

    fun discardDraft() {
        val did = draftId ?: return
        val sid = currentSessionId ?: return
        runBg {
            client.call("discard_draft", jObj("session_id" to jStr(sid), "draft_id" to jStr(did)))
            ui { draftId = null; retryDraftId = null; variants = emptyList(); variantIndex = 0; statusText = "草稿已放弃（世界状态未变）" }
        }
    }

    fun cancelGeneration() {
        cancelFlag.set(true)
        val did = draftId
        val sid = currentSessionId
        if (did != null && sid != null) {
            Thread {
                runCatching { client.call("cancel_generation", jObj("session_id" to jStr(sid), "draft_id" to jStr(did))) }
            }.start()
        }
        ui { statusText = "已取消" }
    }

    fun impersonate() {
        val sid = currentSessionId ?: return
        clearMessage()
        runBg {
            val profile = resolveProfile(sid) ?: throw IllegalStateException("请先配置连接档案")
            val key = secrets[profile.secretRef] ?: ""
            val slice = runCatching { client.call("get_state_slice", jObj("session_id" to jStr(sid))) as J.O }.getOrNull()
            val res = LlmHttp.postChat(
                profile.apiBase, key, profile.model,
                listOf(
                    "system" to "根据以下玩家可见世界摘要，用第一人称写一句符合玩家处境的行动或对白，只输出这一句。",
                    "user" to (slice?.str("text") ?: "继续故事"),
                ),
            )
            if (!res.ok) throw IllegalStateException("${res.message}（${res.errorCode}）")
            ui { chatInput = res.text.trim(); info = "已生成玩家代入草稿（可修改后再发送）" }
        }
    }

    fun editDraftInput(text: String) {
        val did = draftId ?: return
        val sid = currentSessionId ?: return
        runBg {
            client.call("edit_message", jObj("session_id" to jStr(sid), "draft_id" to jStr(did), "text" to jStr(text)))
            ui { variants = emptyList(); variantIndex = 0; statusText = "草稿输入已更新，旧候选已失效" }
        }
    }

    fun editMessage(messageId: String, text: String) = runBg {
        val sid = currentSessionId ?: return@runBg
        client.call("edit_message", jObj("session_id" to jStr(sid), "message_id" to jStr(messageId), "text" to jStr(text)))
        val msgs = (client.call("list_messages", jObj("session_id" to jStr(sid))) as J.O).listOfObj("messages")
        ui { messages = msgs; info = "已编辑显示文本（不回溯世界状态）" }
    }

    fun toggleInclusion(messageId: String, included: Boolean) = runBg {
        val sid = currentSessionId ?: return@runBg
        client.call("set_message_inclusion", jObj("session_id" to jStr(sid), "message_id" to jStr(messageId), "included" to jBool(included)))
        val msgs = (client.call("list_messages", jObj("session_id" to jStr(sid))) as J.O).listOfObj("messages")
        ui { messages = msgs }
    }

    fun deleteMessage(messageId: String) = runBg {
        val sid = currentSessionId ?: return@runBg
        client.call("delete_message", jObj("session_id" to jStr(sid), "message_id" to jStr(messageId)))
        val msgs = (client.call("list_messages", jObj("session_id" to jStr(sid))) as J.O).listOfObj("messages")
        ui { messages = msgs; info = "已删除消息（只影响聊天记录/上下文）" }
    }

    fun checkpoint(messageId: String) = runBg {
        val sid = currentSessionId ?: return@runBg
        val res = client.call("checkpoint_from_message", jObj("session_id" to jStr(sid), "epoch" to jLong(epoch), "message_id" to jStr(messageId))) as J.O
        ui { info = "已创建检查点 ${res.str("snapshot_id")}（未切换会话）" }
    }

    fun branch(messageId: String) = runBg {
        val sid = currentSessionId ?: return@runBg
        val res = client.call("branch_from_message", jObj("session_id" to jStr(sid), "epoch" to jLong(epoch), "message_id" to jStr(messageId))) as J.O
        val newId = res.str("session_id") ?: throw IllegalStateException("分支缺少 session_id")
        val list = (client.call("list_sessions", jObj()) as J.O).listOfObj("sessions")
        ui { sessions = list; info = "已创建分支 $newId（epoch=${res.long("epoch")}）" }
        openSessionSync(newId)
    }

    fun catchUp(minutes: Long) {
        val sid = currentSessionId ?: return
        clearMessage()
        runBg {
            val res = client.call("catch_up", jObj("session_id" to jStr(sid), "epoch" to jLong(epoch), "elapsed_minutes" to jLong(minutes))) as J.O
            val slice = runCatching { client.call("get_state_slice", jObj("session_id" to jStr(sid))) as J.O }.getOrNull()
            val evs = (client.call("list_system_events", jObj("session_id" to jStr(sid))) as J.O).listOfObj("events")
            ui {
                worldView = slice; events = evs
                catchupText = "tick=${res.long("tick")} 时钟=${res.long("clock_minutes")} 分钟；core=${res.long("core_count")}；readouts=${res.get("readouts")?.let { (it as? J.A)?.v?.size } ?: 0}"
            }
        }
    }

    fun ackEvent(eventId: String) {
        ackedEventIds.add(eventId)
        val sid = currentSessionId ?: return
        Thread { runCatching { client.call("ack_event", jObj("session_id" to jStr(sid), "event_id" to jStr(eventId))) } }.start()
    }

    fun clickAction(eventId: String, action: String) {
        val sid = currentSessionId ?: return
        clearMessage()
        runBg {
            val res = client.call("click_system_action", jObj("session_id" to jStr(sid), "epoch" to jLong(epoch), "event_id" to jStr(eventId), "action" to jStr(action))) as J.O
            ui { info = "动作已登记待世界模型校验结算（未直接改世界状态）" }
        }
    }

    fun importCardBytes(bytes: ByteArray, filename: String) {
        clearMessage()
        val b64 = android.util.Base64.encodeToString(bytes, android.util.Base64.NO_WRAP)
        runBg {
            val report = client.call("import_package", jObj("content_base64" to jStr(b64), "filename" to jStr(filename))) as J.O
            val list = (client.call("list_cards", jObj()) as J.O).listOfObj("cards")
            ui {
                cards = list
                lastImportReport = report.json()
                info = "导入完成：${report.str("kind")} / ${report.str("format_version")}，warnings=${(report["warnings"] as? J.A)?.v?.size ?: 0}"
            }
        }
    }

    fun removeCard(cardId: String) = runBg {
        val report = client.call("remove_card", jObj("card_id" to jStr(cardId))) as J.O
        val list = (client.call("list_cards", jObj()) as J.O).listOfObj("cards")
        val sessionsNow = (client.call("list_sessions", jObj()) as J.O).listOfObj("sessions")
        ui {
            cards = list; sessions = sessionsNow
            lastImportReport = report.json()
            info = "卡已卸载并级联清理"
            if (currentSessionId != null && sessionsNow.none { it.str("session_id") == currentSessionId }) {
                currentSessionId = null; sessionMeta = null; messages = emptyList(); events = emptyList(); worldView = null
            }
        }
    }

    fun createPersonaMinimal(id: String, name: String, age: Int) = runBg {
        client.call("upsert_persona", jObj("persona_id" to jStr(id), "name" to jStr(name), "age" to jInt(age)))
        val list = (client.call("list_personas", jObj()) as J.O).listOfObj("personas")
        ui { personas = list; info = "Persona 已保存" }
    }

    fun savePersonaJson(json: String) = runBg {
        val persona = JJson.parse(json)
        client.call("upsert_persona", jObj("persona" to persona))
        val list = (client.call("list_personas", jObj()) as J.O).listOfObj("personas")
        ui { personas = list; info = "Persona 详细档案已保存" }
    }

    fun bindPersona(personaId: String) = runBg {
        val sid = currentSessionId ?: throw IllegalStateException("请先打开会话")
        client.call("bind_persona", jObj("session_id" to jStr(sid), "persona_id" to jStr(personaId)))
        val opened = client.call("open_world", jObj("session_id" to jStr(sid))) as J.O
        ui { sessionMeta = opened.obj("session"); info = "Persona 已绑定并写入存档快照" }
    }

    fun recastPersona(personaId: String, mode: String, messageId: String) = runBg {
        val sid = currentSessionId ?: throw IllegalStateException("请先打开会话")
        val res = client.call(
            "recast_persona",
            jObj("session_id" to jStr(sid), "epoch" to jLong(epoch), "persona_id" to jStr(personaId), "mode" to jStr(mode), "message_id" to jStr(messageId)),
        ) as J.O
        val list = (client.call("list_sessions", jObj()) as J.O).listOfObj("sessions")
        ui { sessions = list; info = "重铸完成（${res.str("mode")}）" }
        if (mode == "branch") res.str("session_id")?.let { openSessionSync(it) }
    }

    fun importThemeJson(json: String) = runBg {
        val obj = JJson.parse(json)
        client.call("import_theme", jObj("theme" to obj))
        val data = client.call("list_themes", jObj()) as J.O
        ui {
            themes = (data["themes"] as? J.A)?.v?.mapNotNull { it as? J.O } ?: emptyList()
            info = "主题已导入"
        }
    }

    fun applyTheme(themeId: String) {
        val sid = currentSessionId
        runBg {
            val req = if (sid != null) jObj("session_id" to jStr(sid), "theme_id" to jStr(themeId)) else jObj("theme_id" to jStr(themeId))
            client.call("apply_theme", req)
            ui { activeTheme = themeId; info = "主题已应用（不影响世界状态）" }
        }
    }

    fun removeTheme(themeId: String) = runBg {
        client.call("remove_theme", jObj("theme_id" to jStr(themeId)))
        val data = client.call("list_themes", jObj()) as J.O
        ui {
            themes = (data["themes"] as? J.A)?.v?.mapNotNull { it as? J.O } ?: emptyList()
            activeTheme = data.str("active"); info = "主题已移除"
        }
    }

    fun saveConnection(id: String, name: String, apiBase: String, model: String, ctx: Int, maxOut: Int, secretRef: String, tempText: String, bindToSession: Boolean) {
        val baseError = LlmHttp.validateBase(apiBase)
        if (baseError != null) { error = baseError; return }
        if (id.isBlank()) { error = "请填写档案 ID"; return }
        clearMessage()
        runBg {
            val fields = linkedMapOf<String, J>(
                "profile_id" to jStr(id.trim()), "name" to jStr(name.ifBlank { id }),
                "api_base" to jStr(apiBase.trim()), "model" to jStr(model.trim()),
                "context_window" to jLong(ctx.toLong()),
            )
            if (maxOut > 0) fields["max_output_tokens"] = jLong(maxOut.toLong())
            if (secretRef.isNotBlank()) fields["secret_ref"] = jStr(secretRef.trim())
            tempText.trim().toDoubleOrNull()?.let { fields["temperature"] = J.N(it) }
            // 只提交 profile（无明文 api_key/password），密钥只留在进程内存 secrets。
            client.call("upsert_connection_profile", jObj("profile" to J.O(fields)))
            if (bindToSession) {
                val sid = currentSessionId ?: throw IllegalStateException("请先打开会话")
                client.call("set_session_profile", jObj("session_id" to jStr(sid), "profile_id" to jStr(id.trim())))
            }
            val list = (client.call("list_connection_profiles", jObj()) as J.O).listOfObj("profiles")
            ui { connections = list; info = "连接档案已保存（密钥未写入存储）" }
        }
    }

    fun deleteConnection(profileId: String) = runBg {
        client.call("delete_connection_profile", jObj("profile_id" to jStr(profileId)))
        val list = (client.call("list_connection_profiles", jObj()) as J.O).listOfObj("profiles")
        ui { connections = list; info = "连接档案已删除" }
    }

    fun setMemorySecret(secretRef: String, key: String) {
        if (secretRef.isBlank() || key.isBlank()) { error = "请填写密钥引用名与密钥"; return }
        secrets[secretRef.trim()] = key.trim()
        apiKeyInput = ""
        info = "密钥已仅保存在当前进程内存（重启即失效）"
    }

    fun testConnection(apiBase: String, model: String, secretRef: String) {
        clearMessage()
        profileTestResult = "测试中…"
        Thread {
            val key = secrets[secretRef.trim()] ?: ""
            val res = LlmHttp.postChat(apiBase, key, model, listOf("user" to "回复 pong"), maxTokens = 16, timeoutMs = 20_000)
            ui {
                profileTestResult = if (res.ok) "连接成功：${res.text.take(40)}" else "失败：${res.message}（${res.errorCode}）"
            }
        }.start()
    }

    fun savePromptProfile(profileId: String, slotsJson: String, depthText: String) {
        val depth = depthText.trim().toIntOrNull()
        if (depth == null || depth !in 0..64) { error = "author_note_depth 需为 0–64 整数"; return }
        clearMessage()
        runBg {
            val slots = JJson.parse(slotsJson) as? J.O ?: throw IllegalStateException("槽位必须是 JSON 对象")
            val req = jObj(
                "session_id" to jStr(currentSessionId ?: ""),
                "profile" to jObj(
                    "profile_id" to jStr(profileId.ifBlank { "default" }),
                    "core_version" to jStr("v1"),
                    "slots" to slots,
                    "author_note_depth" to jInt(depth),
                ),
            )
            val saved = client.call("set_prompt_profile", req) as J.O
            ui { promptProfile = saved; promptSlotsText = saved.obj("slots")?.json() ?: "{}"; info = "提示词档案已保存（固定核心不可关闭）" }
        }
    }

    fun exportChat(format: String) = runBg {
        val sid = currentSessionId ?: throw IllegalStateException("请先打开会话")
        val res = client.call("export_chat", jObj("session_id" to jStr(sid), "format" to jStr(format))) as J.O
        ui {
            lastExportName = res.str("filename") ?: "chat.$format"
            lastExportContent = res.str("content") ?: ""
            info = "已生成聊天导出内容（可另存为文件）"
        }
    }

    fun exportBackup() = runBg {
        val res = client.call("export_backup", jObj()) as J.O
        ui {
            lastExportName = "weilan-backup-${System.currentTimeMillis()}.json"
            lastExportContent = res.str("content") ?: ""
            info = "已生成整包备份（不含 API 密钥）"
        }
    }

    fun importBackupContent(content: String) = runBg {
        val res = client.call("import_backup", jObj("content" to jStr(content))) as J.O
        val list = (client.call("list_sessions", jObj()) as J.O).listOfObj("sessions")
        val cardList = (client.call("list_cards", jObj()) as J.O).listOfObj("cards")
        val personaList = (client.call("list_personas", jObj()) as J.O).listOfObj("personas")
        ui { sessions = list; cards = cardList; personas = personaList; info = "备份已恢复：${res.long("files")} 个文件" }
    }

    fun currentVariant(): J.O? = variants.getOrNull(variantIndex)

    fun seedInputForDraft(original: String) { lastInputForDraft = original }
}

/** 供纯 JVM 单测复用的错误提示映射（不依赖 Android 类）。 */
object ErrorText {
    fun friendly(code: String, fallback: String = "操作失败"): String = when (code) {
        "VALIDATION" -> "输入校验失败，请检查后重试"
        "NOT_FOUND" -> "请求的对象不存在，可能已被移除"
        "CONFLICT" -> "状态已变化，请刷新后重试"
        "EPOCH_MISMATCH" -> "世界已切换，旧响应已丢弃"
        "BUSY" -> "当前会话已有生成在进行中"
        "CANCELLED" -> "操作已取消"
        "BUDGET_EXCEEDED" -> "超出当前预算限制"
        "UNSUPPORTED_FORMAT" -> "暂不支持该格式"
        "IO" -> "本地存储读写失败"
        else -> fallback
    }
}