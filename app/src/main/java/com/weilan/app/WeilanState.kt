// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 微澜（Weilan / ZG Kernel）第一方代码
// 本文件：App 唯一业务状态与动作入口（WeilanState），把界面操作翻译成微澜内核 FFI 调用与模型 HTTP 请求。
// 口径：状态只由微澜内核的返回值刷新；候选未提交前不写世界状态，提交后下一回合生效；界面不自行判定世界书条目。
// 依赖边界：只调用 KernelClient（world-ffi）、HttpTransport（多协议模型连接）与 SecretStore（API 密钥加密落盘）；不直接读写 SQLite 或文件系统。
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
    val protocol: String = LlmProtocol.OPENAI_CHAT,
)

/** 单草稿最多 5 个候选（与 world-narrate::MAX_VARIANTS_PER_DRAFT 同口径）。 */
const val MAX_VARIANTS_PER_DRAFT: Int = 5

/** UI 层第一道闸：达到上限后不再发请求（内核仍会硬拒绝第 6 个候选）。 */
fun canGenerateVariant(currentCount: Int): Boolean = currentCount < MAX_VARIANTS_PER_DRAFT

/** 候选追加硬上限：绝不让本地列表超过 5 个。 */
fun appendVariantWithinLimit(current: List<J.O>, added: J.O): List<J.O> =
    if (current.size >= MAX_VARIANTS_PER_DRAFT) current else current + added

/** 恢复草稿/会话时同样按上限截断。 */
fun restoreVariantsWithinLimit(restored: List<J.O>): List<J.O> = restored.take(MAX_VARIANTS_PER_DRAFT)

/** 新建人物的 persona_id：留空自动生成（FFI upsert_persona 要求非空，空串会 MISSING_FIELD）。 */
fun resolvePersonaId(id: String, nowMillis: Long = System.currentTimeMillis()): String =
    id.trim().ifBlank { "p_" + nowMillis.toString(36) }

/** 人物列表项（PersonaRecord：{persona_id, name, persona:{…}}）里嵌的 Persona 根 JSON；编辑与保存都按 Persona 根对象来。 */
fun personaDraftJson(record: J.O): String = (record.obj("persona") ?: record).json()

/** 人物列表显示的年龄：取 persona.card.identity.age（缺失返回 null）。 */
fun personaAgeOf(record: J.O): Long? {
    val root = record.obj("persona") ?: record
    return root.obj("card")?.obj("identity")?.long("age")
        ?: root.obj("card")?.long("age")
        ?: root.long("age")
}

class WeilanState(
    val client: KernelClient,
    private val secretStore: SecretStore = InMemorySecretStore(),
) {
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
    var cardDetail by mutableStateOf<J.O?>(null); private set
    var cardDetailId by mutableStateOf<String?>(null); private set
    var loreBooks by mutableStateOf<List<J.O>>(emptyList()); private set
    var personas by mutableStateOf<List<J.O>>(emptyList()); private set
    var themes by mutableStateOf<List<J.O>>(emptyList()); private set
    var activeTheme by mutableStateOf<String?>(null); private set
    var connections by mutableStateOf<List<J.O>>(emptyList()); private set
    var promptProfile by mutableStateOf<J.O?>(null); private set
    var promptSlotsText by mutableStateOf("")
    var authorNoteDepth by mutableStateOf("2")
    var loreScanMessages by mutableStateOf("6")
    var loreBudgetChars by mutableStateOf("1200")
    var apiKeyInput by mutableStateOf("")
    /** 已保存密钥的引用名列表（供界面展示与删除）；真实密钥只放在 secrets 与加密的 SecretStore 里。 */
    var secretRefs by mutableStateOf<List<String>>(emptyList()); private set
    val secrets = mutableMapOf<String, String>() // 全局密钥缓存；真实来源是 SecretStore（AndroidKeyStore 加密落盘）

    var profileTestResult by mutableStateOf(""); private set
    var lastExportName by mutableStateOf(""); private set
    var lastExportContent by mutableStateOf(""); private set
    var lastImportReport by mutableStateOf(""); private set

    // 制卡功能页（S10-C）：所有结果只来自 Rust 内核，界面不保存第二份权威状态。
    var forgeDraftBytes by mutableStateOf<ByteArray?>(null); private set
    var forgeDraftName by mutableStateOf(""); private set
    var forgeDraftReport by mutableStateOf<J.O?>(null); private set
    var forgeExportName by mutableStateOf(""); private set
    var forgeExportContent by mutableStateOf(""); private set
    var forgeExportBase64 by mutableStateOf(false); private set
    var forgeExportMeta by mutableStateOf(""); private set
    var forgeWebConfigReport by mutableStateOf<J.O?>(null); private set
    var forgeWebVarsReport by mutableStateOf<J.O?>(null); private set

    init {
        // 启动即载入本机加密保存的密钥：跨重启、跨游戏、跨会话一直有效，直到用户主动更换或删除。
        val loaded = runCatching { secretStore.load() }.getOrDefault(emptyMap())
        secrets.putAll(loaded)
        secretRefs = secrets.keys.sorted()
    }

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
        is KernelException -> ErrorText.friendly(e)
        else -> e.message ?: "操作失败"
    }

    /** 制卡操作保留内核给出的具体原因（如超限条数/字数、变量模板错误），不吞成通用提示。 */
    private fun forgeErrText(e: Throwable): String = when (e) {
        is KernelException -> e.detailMessage ?: e.message ?: ErrorText.friendly(e)
        else -> e.message ?: "操作失败"
    }

    private fun runForge(onFailed: ((String) -> Unit)? = null, work: () -> Unit) {
        if (busy) return
        busy = true
        Thread {
            try { work() }
            catch (e: Throwable) {
                val message = forgeErrText(e)
                ui { error = message; statusText = "失败"; onFailed?.invoke(message) }
            }
            finally { ui { busy = false } }
        }.start()
    }

    fun clearMessage() { error = null; info = null }

    fun clearExportCache() {
        lastExportName = ""
        lastExportContent = ""
    }

    private fun runBg(onFailed: ((String) -> Unit)? = null, work: () -> Unit) {
        if (busy) return
        busy = true
        Thread {
            try { work() }
            catch (e: Throwable) {
                val message = errText(e)
                ui { error = message; statusText = "失败"; onFailed?.invoke(message) }
            }
            finally { ui { busy = false } }
        }.start()
    }

    fun bootstrap() = runBg {
        val sessionData = client.call("list_sessions", jObj()) as J.O
        val sessions = sessionData.listOfObj("sessions")
        val cards = (client.call("list_cards", jObj()) as J.O).listOfObj("cards")
        val lore = runCatching {
            (client.call("list_lorebooks", jObj()) as J.O).listOfObj("books")
        }.getOrDefault(emptyList())
        val personas = (client.call("list_personas", jObj()) as J.O).listOfObj("personas")
        val themeData = client.call("list_themes", jObj()) as J.O
        val themeList = (themeData["themes"] as? J.A)?.v?.mapNotNull { it as? J.O } ?: emptyList()
        val conns = (client.call("list_connection_profiles", jObj()) as J.O).listOfObj("profiles")
        val prompt = client.call("get_prompt_profile", jObj("profile_id" to jStr("default"))) as J.O
        val current = sessionData.str("current")?.ifBlank { null } ?: currentSessionId
            ?: sessions.sortedByDescending { it.str("created_at").orEmpty() }.firstOrNull()?.str("session_id")
        ui {
            this.sessions = sessions; this.cards = cards; this.loreBooks = lore; this.personas = personas
            themes = themeList; activeTheme = themeData.str("active")
            connections = conns; applyPromptProfile(prompt)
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

    fun refreshLorebooks() = runBg {
        val books = (client.call("list_lorebooks", jObj()) as J.O).listOfObj("books")
        ui { loreBooks = books }
    }

    fun loadCardDetail(cardId: String) {
        clearMessage()
        runBg {
            val detail = client.call("get_card", jObj("card_id" to jStr(cardId))) as J.O
            ui { cardDetail = detail; cardDetailId = cardId }
        }
    }

    fun saveCardDetail(cardId: String, patch: J.O, onSaved: (() -> Unit)? = null) {
        clearMessage()
        runBg {
            val detail = client.call(
                "update_card",
                jObj("card_id" to jStr(cardId), "patch" to patch),
            ) as J.O
            val list = (client.call("list_cards", jObj()) as J.O).listOfObj("cards")
            ui {
                cardDetail = detail
                cardDetailId = cardId
                cards = list
                info = "卡片已保存；下一回合起使用新设定，不改写已提交历史"
                onSaved?.invoke()
            }
        }
    }

    fun saveLoreEntry(
        cardId: String, loreId: String, entryId: String, patch: J.O,
        onSaved: (() -> Unit)? = null,
        onResult: ((String?) -> Unit)? = null,
    ) {
        if (busy) {
            onResult?.invoke("正在处理其它操作，请稍候再试")
            return
        }
        clearMessage()
        runBg(
            work = {
                client.call(
                    "update_lore_entry",
                    jObj(
                        "card_id" to jStr(cardId),
                        "lore_id" to jStr(loreId),
                        "entry_id" to jStr(entryId),
                        "patch" to patch,
                    ),
                )
                val books = (client.call("list_lorebooks", jObj()) as J.O).listOfObj("books")
                ui {
                    loreBooks = books
                    info = "世界书条目已保存；下一回合起生效，不改写已提交历史"
                    onSaved?.invoke()
                    onResult?.invoke(null)
                }
            },
            onFailed = { message -> onResult?.invoke(message) },
        )
    }

    fun createLoreEntry(
        cardId: String, loreId: String, entry: J.O,
        onSaved: (() -> Unit)? = null,
    ) {
        clearMessage()
        runBg {
            client.call(
                "create_lore_entry",
                jObj(
                    "card_id" to jStr(cardId),
                    "lore_id" to jStr(loreId),
                    "entry" to entry,
                ),
            )
            val books = (client.call("list_lorebooks", jObj()) as J.O).listOfObj("books")
            ui {
                loreBooks = books
                info = "已添加世界书条目；点开即可修改，下一回合起生效"
                onSaved?.invoke()
            }
        }
    }

    fun deleteLoreEntry(
        cardId: String, loreId: String, entryId: String,
        onSaved: (() -> Unit)? = null,
    ) {
        clearMessage()
        runBg {
            client.call(
                "delete_lore_entry",
                jObj(
                    "card_id" to jStr(cardId),
                    "lore_id" to jStr(loreId),
                    "entry_id" to jStr(entryId),
                ),
            )
            val books = (client.call("list_lorebooks", jObj()) as J.O).listOfObj("books")
            ui {
                loreBooks = books
                info = "世界书条目已删除；下一回合起不再读取"
                onSaved?.invoke()
            }
        }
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
        ui { applyPromptProfile(p) }
    }

    private fun applyPromptProfile(p: J.O) {
        promptProfile = p
        promptSlotsText = p.obj("slots")?.json() ?: "{}"
        authorNoteDepth = (p.long("author_note_depth") ?: 2L).toString()
        loreScanMessages = (p.long("lore_scan_messages") ?: 6L).toString()
        loreBudgetChars = (p.long("lore_budget_chars") ?: 1200L).toString()
    }

    fun openSession(id: String) = runBg {
        val opened = client.call("open_world", jObj("session_id" to jStr(id))) as J.O
        val meta = opened.obj("session")
        val msgs = (client.call("list_messages", jObj("session_id" to jStr(id))) as J.O).listOfObj("messages")
        val evData = client.call("list_system_events", jObj("session_id" to jStr(id))) as J.O
        val evs = evData.listOfObj("events")
        val slice = runCatching { client.call("get_state_slice", jObj("session_id" to jStr(id))) as J.O }.getOrNull()
        val active = runCatching { client.call("get_active_draft", jObj("session_id" to jStr(id))) as J.O }.getOrNull()
        val restoredDraft = active?.obj("draft")
        val restoredVariants = restoreVariantsWithinLimit(active?.listOfObj("variants").orEmpty())
        ui {
            currentSessionId = id
            sessionMeta = meta
            messages = msgs
            events = evs
            worldView = slice
            chatInput = ""
            draftId = restoredDraft?.str("draft_id")
            retryDraftId = null
            variants = restoredVariants
            variantIndex = (restoredVariants.size - 1).coerceAtLeast(0)
            restoredDraft?.str("player_input")?.let { lastInputForDraft = it }
            statusText = if (restoredDraft != null) "已恢复未提交草稿" else "已打开故事"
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

    /** 对照 SillyTavern / TauriTavern：点角色卡优先打开该角色最近的会话；只有没有会话或明确要求新开时才创建，新会话从角色卡开场白开始。 */
    fun startStory(
        card: J.O,
        promptProfileId: String,
        forceNew: Boolean = false,
        onCreated: (() -> Unit)? = null,
    ) {
        val cardId = card.str("card_id").orEmpty()
        val cardName = card.str("name").orEmpty().ifBlank { "未命名角色" }
        if (cardId.isBlank()) { error = "卡片缺少 card_id，无法开始故事"; return }
        clearMessage()
        runBg {
            val list = (client.call("list_sessions", jObj()) as J.O).listOfObj("sessions")
                .sortedByDescending { it.str("created_at").orEmpty() }
            if (!forceNew) {
                val existing = list.firstOrNull { it.str("card_id") == cardId }
                if (existing != null) {
                    val existingSid = existing.str("session_id").orEmpty()
                    ui { sessions = list }
                    openSessionSync(existingSid)
                    ui {
                        statusText = "已打开《$cardName》的最近故事"
                        info = "要另开一段可在库或故事首页点「新开一段」，旧故事会保留"
                        onCreated?.invoke()
                    }
                    return@runBg
                }
            }
            val slug = cardId.replace(Regex("[^A-Za-z0-9_-]"), "_").trim('_').take(24).ifBlank { "story" }
            val sid = "s_${slug}_${System.currentTimeMillis().toString(36)}"
            val allConnections = (client.call("list_connection_profiles", jObj()) as J.O).listOfObj("profiles")
            val boundProfile = sessionMeta?.str("profile_id").orEmpty().ifBlank {
                allConnections.firstOrNull()?.str("profile_id").orEmpty()
            }
            val fields = linkedMapOf<String, J>(
                "world_id" to jStr(sid),
                "session_id" to jStr(sid),
                "title" to jStr(cardName),
                "card_id" to jStr(cardId),
                "card_kind" to jStr(card.str("kind") ?: "character"),
                "persona_id" to jStr(sessionMeta?.str("persona_id").orEmpty()),
                "seed" to jStr("weilan-$sid"),
                "prompt_profile_id" to jStr(promptProfileId.ifBlank { "default" }),
                // 角色卡绑定的世界书对该角色的所有会话生效，不冻结成新建时的快照。
                "lorebooks" to J.A(emptyList()),
            )
            if (boundProfile.isNotBlank()) fields["profile_id"] = jStr(boundProfile)
            client.call("create_world", J.O(fields))
            val refreshed = (client.call("list_sessions", jObj()) as J.O).listOfObj("sessions")
                .sortedByDescending { it.str("created_at").orEmpty() }
            ui { sessions = refreshed }
            openSessionSync(sid)
            ui {
                statusText = "已按《$cardName》开始新故事"
                info = if (card.str("kind") == "world") {
                    "已启用世界页与离线补算；采纳候选后更新时间、地点与系统事件"
                } else {
                    "已带入当前提示词预设与角色绑定世界书；角色卡开场白已作为第一条消息"
                }
                onCreated?.invoke()
            }
        }
    }

    private fun openSessionSync(id: String) {
        val opened = client.call("open_world", jObj("session_id" to jStr(id))) as J.O
        val meta = opened.obj("session")
        val msgs = (client.call("list_messages", jObj("session_id" to jStr(id))) as J.O).listOfObj("messages")
        val evs = (client.call("list_system_events", jObj("session_id" to jStr(id))) as J.O).listOfObj("events")
        val slice = runCatching { client.call("get_state_slice", jObj("session_id" to jStr(id))) as J.O }.getOrNull()
        val active = runCatching { client.call("get_active_draft", jObj("session_id" to jStr(id))) as J.O }.getOrNull()
        val restoredDraft = active?.obj("draft")
        val restoredVariants = restoreVariantsWithinLimit(active?.listOfObj("variants").orEmpty())
        ui {
            currentSessionId = id; sessionMeta = meta; messages = msgs; events = evs
            worldView = slice
            draftId = restoredDraft?.str("draft_id"); retryDraftId = null
            variants = restoredVariants; variantIndex = (restoredVariants.size - 1).coerceAtLeast(0)
            restoredDraft?.str("player_input")?.let { lastInputForDraft = it }
            statusText = "故事已创建"; error = null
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
            protocol = LlmProtocol.normalize(chosen.str("protocol")),
        )
    }

    private fun jsonPath(root: J?, vararg path: String): J? {
        var cur: J? = root
        for (key in path) cur = (cur as? J.O)?.get(key)
        return cur
    }

    private fun jsonText(root: J?, vararg path: String): String = when (val v = jsonPath(root, *path)) {
        is J.S -> v.v
        is J.N -> if (v.v == v.v.toLong().toDouble()) v.v.toLong().toString() else v.v.toString()
        is J.B -> if (v.v) "true" else "false"
        else -> ""
    }

    private fun jsonStrings(root: J?, key: String): List<String> {
        val array = (root as? J.O)?.get(key) as? J.A ?: return emptyList()
        return array.v.mapNotNull { (it as? J.S)?.v }.filter { it.isNotBlank() }
    }

    /** V02-FIX-02：提示词只由 world-narrate 统一装配；Android 不再手拼角色卡/世界书/输出契约。 */
    private fun previewPromptMessages(sid: String, did: String, continueVariantId: String?): List<Pair<String, String>> {
        val req = linkedMapOf<String, J>(
            "session_id" to jStr(sid),
            "epoch" to jLong(epoch),
            "draft_id" to jStr(did),
        )
        if (continueVariantId != null) req["continue_variant_id"] = jStr(continueVariantId)
        val preview = client.call("preview_prompt", J.O(req)) as J.O
        val arr = preview.arr("messages") ?: throw IllegalStateException("内核未返回提示词 messages")
        return arr.v.map { item ->
            val m = item as? J.O ?: throw IllegalStateException("提示词消息格式异常")
            (m.str("role") ?: "user") to (m.str("content") ?: "")
        }
    }

    private fun generateNow(sid: String, did: String, continueVariantId: String?, playerInput: String) {
        if (!canGenerateVariant(variants.size)) {
            ui { error = "单草稿最多 5 个候选，请先提交选中候选或放弃草稿"; statusText = "已达候选上限（5）" }
            return
        }
        val profile = resolveProfile(sid)
        if (profile == null) {
            ui { error = "尚未配置连接档案，请到「设置 → 模型连接」创建并绑定"; retryDraftId = did; statusText = "等待连接档案" }
            return
        }
        val baseError = LlmHttp.validateBase(profile.apiBase)
        if (baseError != null) { ui { error = baseError; retryDraftId = did; statusText = "连接配置错误" }; return }
        val key = secrets[profile.secretRef] ?: ""
        if (profile.apiBase.startsWith("https://") && key.isBlank()) {
            ui { error = "尚未保存 API 密钥，请到「设置 → 模型连接」填写并保存（保存后长期有效）"; retryDraftId = did; statusText = "缺少密钥" }
            return
        }
        cancelFlag.set(false)
        ui { statusText = "正在请求模型…" }
        val result = LlmHttp.postChat(
            apiBase = profile.apiBase,
            apiKey = key,
            model = profile.model,
            messages = previewPromptMessages(sid, did, continueVariantId),
            maxTokens = profile.maxOutputTokens.coerceIn(64, 8192),
            temperature = profile.temperature,
            isCancelled = { cancelFlag.get() },
            protocol = profile.protocol,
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
                variants = appendVariantWithinLimit(variants, variant); variantIndex = variants.size - 1
                retryDraftId = null; statusText = "已生成续写候选（未提交）"
            }
        } else {
            val variant = client.call("generate_variant", req) as J.O
            ui {
                variants = appendVariantWithinLimit(variants, variant); variantIndex = variants.size - 1
                retryDraftId = null; statusText = "已生成候选（未提交世界状态）"
            }
        }
    }

    fun send() {
        val text = chatInput.trim()
        if (text.isEmpty()) { error = "请输入内容"; return }
        if (draftId != null) { error = "当前有未提交草稿，请先提交选中候选或放弃草稿"; return }
        val sid = currentSessionId ?: run { error = "请先打开一段故事"; return }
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
        ui { info = "已创建检查点 ${res.str("snapshot_id")}（未切换当前故事）" }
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
if (!simEnabled) { error = "当前故事未启用世界模拟，无法离线补算"; return }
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
            ui { info = "动作已登记，由微澜校验后结算（未直接改世界状态）" }
        }
    }

    fun importCardBytes(bytes: ByteArray, filename: String) {
        clearMessage()
        val b64 = android.util.Base64.encodeToString(bytes, android.util.Base64.NO_WRAP)
        runBg {
            val report = client.call("import_package", jObj("content_base64" to jStr(b64), "filename" to jStr(filename))) as J.O
            val list = (client.call("list_cards", jObj()) as J.O).listOfObj("cards")
            val books = (client.call("list_lorebooks", jObj()) as J.O).listOfObj("books")
            ui {
                cards = list
                loreBooks = books
                lastImportReport = report.json()
                info = "导入完成：${report.str("kind")} / ${report.str("format_version")}，warnings=${(report["warnings"] as? J.A)?.v?.size ?: 0}"
            }
        }
    }

    /** 制卡页导入第一步：只读检查并生成草稿，不落库、不覆盖已有卡。 */
    fun inspectForgeBytes(bytes: ByteArray, filename: String) {
        clearMessage()
        val b64 = android.util.Base64.encodeToString(bytes, android.util.Base64.NO_WRAP)
        runForge {
            val report = client.call(
                "inspect_package",
                jObj("content_base64" to jStr(b64), "filename" to jStr(filename)),
            ) as J.O
            ui {
                forgeDraftBytes = bytes
                forgeDraftName = filename
                forgeDraftReport = report
                lastImportReport = report.json()
                info = "已生成导入草稿，请核对后再应用"
            }
        }
    }

    /** 制卡页导入第二步：人工确认后才落库。 */
    fun commitForgeDraft() {
        val bytes = forgeDraftBytes ?: return
        val filename = forgeDraftName.ifBlank { "card" }
        clearMessage()
        val b64 = android.util.Base64.encodeToString(bytes, android.util.Base64.NO_WRAP)
        runForge {
            val report = client.call(
                "import_package",
                jObj("content_base64" to jStr(b64), "filename" to jStr(filename)),
            ) as J.O
            val list = (client.call("list_cards", jObj()) as J.O).listOfObj("cards")
            val books = (client.call("list_lorebooks", jObj()) as J.O).listOfObj("books")
            ui {
                cards = list
                loreBooks = books
                forgeDraftBytes = null
                forgeDraftName = ""
                forgeDraftReport = null
                lastImportReport = report.json()
                info = "导入已应用：${report.str("kind")} / ${report.str("format_version")}"
            }
        }
    }

    fun clearForgeExport() {
        forgeExportName = ""
        forgeExportContent = ""
        forgeExportMeta = ""
    }

    fun discardForgeDraft() {
        forgeDraftBytes = null
        forgeDraftName = ""
        forgeDraftReport = null
        info = "已丢弃导入草稿"
    }

    fun exportForgeCard(cardId: String, format: String) {
        clearMessage()
        runForge {
            val result = client.call(
                "export_card",
                jObj("card_id" to jStr(cardId), "format" to jStr(format)),
            ) as J.O
            ui {
                forgeExportName = result.str("filename") ?: "card.export"
                forgeExportContent = result.str("content") ?: ""
                forgeExportBase64 = result.str("encoding") == "base64"
                forgeExportMeta = "格式 ${result.str("format")} · 外壳 ${result.str("shell")} · ${result.long("entry_count")} 条世界书 · ${result.long("bytes")} 字节"
                info = "卡片已导出为 ${forgeExportName}"
            }
        }
    }

    fun exportForgeLorebook(
        cardId: String,
        loreId: String,
        format: String,
        wholePackage: Boolean,
    ) {
        clearMessage()
        runForge {
            val result = client.call(
                "export_lorebook",
                jObj(
                    "card_id" to jStr(cardId),
                    "lore_id" to jStr(loreId),
                    "format" to jStr(format),
                    "whole_package" to J.B(wholePackage),
                ),
            ) as J.O
            ui {
                forgeExportName = result.str("filename") ?: "lorebook.export"
                forgeExportContent = result.str("content") ?: ""
                forgeExportBase64 = result.str("encoding") == "base64"
                forgeExportMeta = "格式 ${result.str("format")} · 外壳 ${result.str("shell")} · ${result.long("entry_count")} 条 · ${result.long("bytes")} 字节"
                info = "世界书已导出为 ${forgeExportName}"
            }
        }
    }

    fun checkForgeWebVars(
        skeleton: String,
        template: String,
        prompt: String,
        enabled: Boolean,
    ) {
        clearMessage()
        runForge {
            val result = client.call(
                "check_web_vars",
                jObj(
                    "ai_variable_json" to jStr(skeleton),
                    "ai_variable_template" to jStr(template),
                    "ai_variable_prompt" to jStr(prompt),
                    "enabled" to J.B(enabled),
                ),
            ) as J.O
            ui {
                forgeWebVarsReport = result
                info = "网络平台变量校验通过"
            }
        }
    }

    fun inspectForgeWebConfigurator(bytes: ByteArray, filename: String) {
        clearMessage()
        val b64 = android.util.Base64.encodeToString(bytes, android.util.Base64.NO_WRAP)
        runForge {
            val result = client.call(
                "import_web_configurator",
                jObj("content_base64" to jStr(b64), "filename" to jStr(filename)),
            ) as J.O
            ui {
                forgeWebConfigReport = result
                info = "HTML 配置器只读抽取完成（草稿，未写入任何档案）"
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
        client.call("upsert_persona", jObj("persona_id" to jStr(resolvePersonaId(id)), "name" to jStr(name), "age" to jInt(age)))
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
        val sid = currentSessionId ?: throw IllegalStateException("请先打开一段故事")
        client.call("bind_persona", jObj("session_id" to jStr(sid), "persona_id" to jStr(personaId)))
        val opened = client.call("open_world", jObj("session_id" to jStr(sid))) as J.O
        ui { sessionMeta = opened.obj("session"); info = "Persona 已绑定并写入存档快照" }
    }

    fun recastPersona(personaId: String, mode: String, messageId: String) = runBg {
        val sid = currentSessionId ?: throw IllegalStateException("请先打开一段故事")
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

    fun saveConnection(id: String, name: String, apiBase: String, model: String, ctx: Int, maxOut: Int, secretRef: String, tempText: String, bindToSession: Boolean, protocol: String = LlmProtocol.OPENAI_CHAT) {
        val baseError = LlmHttp.validateBase(apiBase)
        if (baseError != null) { error = baseError; return }
        if (id.isBlank()) { error = "请填写档案 ID"; return }
        clearMessage()
        runBg {
            val fields = linkedMapOf<String, J>(
                "profile_id" to jStr(id.trim()), "name" to jStr(name.ifBlank { id }),
                "api_base" to jStr(apiBase.trim()), "model" to jStr(model.trim()),
                "context_window" to jLong(ctx.toLong()),
                "protocol" to jStr(LlmProtocol.normalize(protocol)),
            )
            if (maxOut > 0) fields["max_output_tokens"] = jLong(maxOut.toLong())
            if (secretRef.isNotBlank()) fields["secret_ref"] = jStr(secretRef.trim())
            tempText.trim().toDoubleOrNull()?.let { fields["temperature"] = J.N(it) }
            // 只提交 profile（无明文 api_key/password）；真实密钥由 SecretStore 单独加密落盘。
            client.call("upsert_connection_profile", jObj("profile" to J.O(fields)))
            if (bindToSession) {
                val sid = currentSessionId ?: throw IllegalStateException("请先打开一段故事")
                client.call("set_session_profile", jObj("session_id" to jStr(sid), "profile_id" to jStr(id.trim())))
            }
            val list = (client.call("list_connection_profiles", jObj()) as J.O).listOfObj("profiles")
            ui { connections = list; info = "连接档案已保存（密钥由本机安全存储单独管理）" }
        }
    }

    fun deleteConnection(profileId: String) = runBg {
        client.call("delete_connection_profile", jObj("profile_id" to jStr(profileId)))
        val list = (client.call("list_connection_profiles", jObj()) as J.O).listOfObj("profiles")
        ui { connections = list; info = "连接档案已删除" }
    }

    /** 保存或更换某个 secret_ref 的 API 密钥：加密落盘，重启/换游戏/换会话都有效。 */
    fun saveSecret(secretRef: String, key: String) {
        val ref = secretRef.trim()
        val value = key.trim()
        if (ref.isBlank() || value.isBlank()) { error = "请填写密钥引用名与密钥"; return }
        val saved = runCatching { secretStore.put(ref, value) }
        if (saved.isFailure) {
            error = "保存密钥失败：${saved.exceptionOrNull()?.message ?: "本机安全存储不可用"}"
            return
        }
        secrets[ref] = value
        secretRefs = secrets.keys.sorted()
        apiKeyInput = ""
        clearMessage()
        info = "密钥已加密保存到本机（重启、换游戏、换会话都有效，直到你更换或删除）"
    }

    /** 删除某个 secret_ref 的已保存密钥；已绑定的连接档案会提示缺少密钥。 */
    fun deleteSecret(secretRef: String) {
        val ref = secretRef.trim()
        if (ref.isBlank()) return
        val removed = runCatching { secretStore.remove(ref) }
        if (removed.isFailure) {
            error = "删除密钥失败：${removed.exceptionOrNull()?.message ?: "本机安全存储不可用"}"
            return
        }
        secrets.remove(ref)
        secretRefs = secrets.keys.sorted()
        clearMessage()
        info = "已删除密钥引用「$ref」"
    }

    fun testConnection(apiBase: String, model: String, secretRef: String, protocol: String = LlmProtocol.OPENAI_CHAT) {
        clearMessage()
        profileTestResult = "测试中…"
        val proto = LlmProtocol.normalize(protocol)
        Thread {
            val key = secrets[secretRef.trim()] ?: ""
            val res = LlmHttp.postChat(apiBase, key, model, listOf("user" to "回复 pong"), maxTokens = 16, timeoutMs = 20_000, protocol = proto)
            ui {
                profileTestResult = if (res.ok) "连接成功（${LlmProtocol.label(proto)}）：${res.text.take(40)}" else "失败（${LlmProtocol.label(proto)}）：${res.message}（${res.errorCode}）"
            }
        }.start()
    }

    fun savePromptProfile(profileId: String, slotsJson: String, depthText: String) {
        val depth = depthText.trim().toIntOrNull()
        if (depth == null || depth !in 0..4) { error = "作者注记深度需为 0–4 整数"; return }
        clearMessage()
        runBg {
            val slots = JJson.parse(slotsJson) as? J.O ?: throw IllegalStateException("槽位必须是 JSON 对象")
            val saved = savePromptRequest(profileId, slots, depth, currentLoreScan(), currentLoreBudget())
            ui {
                applyPromptProfile(saved)
                info = "提示词档案已保存（固定核心不可关闭）"
            }
        }
    }

    private fun currentLoreScan(): Int = loreScanMessages.trim().toIntOrNull()?.coerceIn(1, 20) ?: 6
    private fun currentLoreBudget(): Int = loreBudgetChars.trim().toIntOrNull()?.coerceIn(64, 8000) ?: 1200

    /** V02-FIX-07：全局世界书可配项（扫描深度 / 单轮注入预算），保存在提示词档案 root extra。 */
    fun saveLoreSettings(profileId: String, scanText: String, budgetText: String) {
        val scan = scanText.trim().toIntOrNull()
        if (scan == null || scan !in 1..20) { error = "世界书扫描深度需为 1–20 整数"; return }
        val budget = budgetText.trim().toIntOrNull()
        if (budget == null || budget !in 64..8000) { error = "世界书预算需为 64–8000 字符"; return }
        val depth = authorNoteDepth.trim().toIntOrNull()?.coerceIn(0, 4) ?: 2
        clearMessage()
        runBg {
            val slots = promptProfile?.obj("slots") ?: jObj()
            val saved = savePromptRequest(profileId, slots, depth, scan, budget)
            ui {
                applyPromptProfile(saved)
                info = "世界书设置已保存：扫描最近 $scan 条，单轮预算 $budget 字符"
            }
        }
    }

    private fun savePromptRequest(profileId: String, slots: J.O, depth: Int, scan: Int, budget: Int): J.O {
        val req = jObj(
            "session_id" to jStr(currentSessionId ?: ""),
            "profile" to jObj(
                "profile_id" to jStr(profileId.ifBlank { "default" }),
                "core_version" to jStr("v1"),
                "slots" to slots,
                "author_note_depth" to jInt(depth),
                "lore_scan_messages" to jInt(scan),
                "lore_budget_chars" to jInt(budget),
            ),
        )
        return client.call("set_prompt_profile", req) as J.O
    }

    fun savePromptSlot(
        profileId: String,
        slotKey: String,
        text: String,
        enabled: Boolean,
        depthText: String,
        onSaved: (() -> Unit)? = null,
    ) {
        if (enabled && text.isBlank()) { error = "启用该槽位时内容不能为空"; return }
        val depth = depthText.trim().toIntOrNull()
        if (depth == null || depth !in 0..4) { error = "作者注记深度需为 0–4 整数"; return }
        clearMessage()
        runBg {
            val slots = LinkedHashMap<String, J>()
            promptProfile?.obj("slots")?.v?.let { slots.putAll(it) }
            slots[slotKey] = if (enabled) jStr(text.trim()) else J.Null
            val saved = savePromptRequest(profileId, J.O(slots), depth, currentLoreScan(), currentLoreBudget())
            ui {
                applyPromptProfile(saved)
                info = "提示词槽位「${slotKey}」已保存；下一次候选生成起生效"
                onSaved?.invoke()
            }
        }
    }

    fun exportChat(format: String) = runBg {
        val sid = currentSessionId ?: throw IllegalStateException("请先打开一段故事")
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
        val sessionData = client.call("list_sessions", jObj()) as J.O
        val sessionsNow = sessionData.listOfObj("sessions")
        val cardList = (client.call("list_cards", jObj()) as J.O).listOfObj("cards")
        val lore = (client.call("list_lorebooks", jObj()) as J.O).listOfObj("books")
        val personaList = (client.call("list_personas", jObj()) as J.O).listOfObj("personas")
        val themeData = client.call("list_themes", jObj()) as J.O
        val themeList = (themeData["themes"] as? J.A)?.v?.mapNotNull { it as? J.O } ?: emptyList()
        val conns = (client.call("list_connection_profiles", jObj()) as J.O).listOfObj("profiles")
        val prompt = client.call("get_prompt_profile", jObj("profile_id" to jStr("default"))) as J.O
        val current = sessionData.str("current")?.ifBlank { null }
            ?: sessionsNow.sortedByDescending { it.str("created_at").orEmpty() }.firstOrNull()?.str("session_id")
        ui {
            sessions = sessionsNow; cards = cardList; loreBooks = lore; personas = personaList
            themes = themeList; activeTheme = themeData.str("active")
            connections = conns; applyPromptProfile(prompt)
            info = "备份已恢复：${res.long("files")} 个文件"
        }
        if (current != null && sessionsNow.any { it.str("session_id") == current }) {
            openSessionSync(current)
            ui { info = "备份已恢复：${res.long("files")} 个文件；当前故事已同步" }
        }
    }

    fun currentVariant(): J.O? = variants.getOrNull(variantIndex)

    fun seedInputForDraft(original: String) { lastInputForDraft = original }
}

/** 供纯 JVM 单测复用的错误提示映射（不依赖 Android 类）。 */
object ErrorText {
    fun friendly(error: KernelException): String =
        friendly(error.code, error.message ?: "内核调用失败", error.detailCode, error.detailMessage)

    fun friendly(
        code: String,
        fallback: String = "操作失败",
        detailCode: String? = null,
        detailMessage: String? = null,
    ): String {
        if (code == "VALIDATION" && detailCode == "LORE_CONFLICT") {
            return loreConflict(detailMessage)
        }
        return when (code) {
            "VALIDATION" -> "输入校验失败，请检查后重试"
            "NOT_FOUND" -> "请求的对象不存在，可能已被移除"
            "CONFLICT" -> "状态已变化，请刷新后重试"
            "EPOCH_MISMATCH" -> "世界已切换，旧响应已丢弃"
            "BUSY" -> "当前故事已有生成在进行中"
            "CANCELLED" -> "操作已取消"
            "BUDGET_EXCEEDED" -> "超出当前预算限制"
            "UNSUPPORTED_FORMAT" -> "暂不支持该格式"
            "VARIANT_LIMIT" -> "候选已达上限（单草稿最多 5 个），请先采用或放弃当前草稿"
            "SIM_DISABLED" -> "当前故事未启用世界模拟"
            "IO" -> "本地存储读写失败"
            else -> fallback
        }
    }

    /** V02-FIX-01：把 lore_gate 的冲突码转成用户能看懂的具体原因（不回显内部堆栈/路径）。 */
    fun loreConflict(detailMessage: String?): String {
        val codeRegex = Regex("[a-z_]+\\.[a-z_]+")
        val codes = codeRegex.findAll(detailMessage ?: "")
            .map { it.value }
            .distinct()
            .toList()
        if (codes.isEmpty()) {
            return "候选与当前世界状态冲突，本次未落库；请调整动作或状态后重试"
        }
        val labels = codes.take(3).joinToString("；") { conflictLabel(it) }
        return "候选与世界状态冲突：$labels。本次未落库，可重试"
    }

    private fun conflictLabel(code: String): String = when (code) {
        "garment.fly_not_open" -> "裤装前襟尚未打开，不能直接掏出（$code）"
        "garment.fly_requires_worn" -> "衣物未穿在身上，不能做开前襟动作（$code）"
        "garment.no_fly_garment" -> "当前没有带前襟的衣物（$code）"
        "garment.shorts_waist_pull" -> "当前下装状态不支持直接拉下裤腰（$code）"
        "garment.hem_not_open" -> "下摆尚未打开，不能直接拉下衣物（$code）"
        "garment.no_shorts_slot" -> "当前没有短裤槽位衣物（$code）"
        "garment.pocket_blocks_undress" -> "手在口袋里时不能直接脱下衣物（$code）"
        "garment.no_pocket_garment" -> "当前没有带口袋的衣物（$code）"
        "garment.nothing_to_lower" -> "当前没有可褪下的下装（$code）"
        "garment.already_removed" -> "衣物已经脱下了（$code）"
        "garment.half_off_claims_ankles" -> "衣物还卡在腿中段，不能写成已到脚踝（$code）"
        "garment.half_off_claims_removed" -> "衣物还卡在腿中段，不能写成已完全脱下（$code）"
        "garment.waist_pull_claims_removed" -> "只拉下裤腰不能写成已完全脱下（$code）"
        "garment.fly_claims_waist_down" -> "只开前襟不能写成裤腰已下移（$code）"
        "garment.soft_extract_claims_full_erect" -> "疲软状态掏出时不能写成完全勃起（$code）"
        "visibility.concealed_but_seen" -> "当前被遮挡，不能写成被看见（$code）"
        "visibility.seen_but_blocked" -> "当前可见，不能写成被遮挡或看不见（$code）"
        "body.constraint_blocks_undress" -> "身体被约束，无法完成脱衣动作（$code）"
        "body.inhibition_blocks_escape" -> "处于抑制状态，无法完成逃跑动作（$code）"
        "body.pain_blocks_exertion" -> "疼痛状态下无法完成发力动作（$code）"
        "relationship.tug_stage_too_low" -> "关系阶段不足，不能完成该拉扯动作（$code）"
        else -> when {
            code.startsWith("garment.") -> "衣物状态不满足该动作（$code）"
            code.startsWith("visibility.") -> "可见性或遮挡状态冲突（$code）"
            code.startsWith("topology.") -> "身体解剖状态不满足该动作（$code）"
            code.startsWith("body.") -> "身体状态不满足该动作（$code）"
            code.startsWith("relationship.") -> "关系阶段不满足该动作（$code）"
            else -> "世界状态规则冲突（$code）"
        }
    }
}
