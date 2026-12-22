// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 本文件：world-patch 集成测试——校验/预览/提交单事务以及非法效果全量回滚。
mod common;

use common::{TempDir, fixture_context, fixture_json, rich_state, setup_save};
use world_core::Json;
use world_core::records::{ChatMessage, DraftStatus, MessageRole, ParseStatus, TurnDraft};
use world_narrate::{
    CancelFlag, MockLlmBackend, begin_continue, begin_turn, discard_draft, edit_message_text,
    edit_player_input, generate_continue_variant, generate_variant, list_variants, preview_turn,
    set_message_included,
};
use world_patch::{Patch, PatchError, apply_patch, commit_turn, lint_patch, preview_patch};
use world_store::SaveStore;

fn fixture_patch(key: &str) -> Patch {
    let fixture = fixture_json("patch-turn.json");
    Patch::from_json(fixture.get(key).expect("patch 夹具节点")).expect("Patch 解析")
}

fn llm_reply(text: &str, effects_json: &str) -> Result<String, world_narrate::LlmError> {
    Ok(format!(
        "{text}\n<world_effects>{effects_json}</world_effects>"
    ))
}

fn world_var<'a>(state: &'a world_core::WorldState, key: &str) -> Option<&'a Json> {
    state.variables.get("world").and_then(|w| w.get(key))
}

fn commit_err(save: &mut SaveStore, draft_id: &str, variant_id: &str) -> PatchError {
    commit_turn(save, draft_id, variant_id).expect_err("提交应被拒绝")
}

#[test]
fn patch_validation_preview_and_apply_share_one_validator() {
    let temp = TempDir::new("patch-valid");
    let (_store, mut save) = setup_save(&temp, 7);
    let state = save.load_state().unwrap().unwrap().state;

    // 合法 Patch：lint / preview 只读 / apply 写回
    let valid = fixture_patch("valid_patch");
    let lint = lint_patch(&valid).expect("lint");
    assert!(lint.ok);
    assert_eq!(lint.checked_ops, 1);
    let preview = preview_patch(&state, &valid).expect("预览");
    assert_eq!(preview.before_rev, 7);
    assert_eq!(preview.after_rev, 8);
    assert_eq!(preview.diff.len(), 1);
    assert_eq!(preview.diff[0].path, "/world/time");
    assert!(preview.diff[0].before.is_none());
    assert_eq!(
        preview.diff[0].after.as_ref().and_then(Json::as_str),
        Some("初春·入夜")
    );
    assert_eq!(state.rev, 7, "preview 不得修改原状态");
    assert!(
        world_var(&state, "time").is_none(),
        "preview 不得改原状态变量"
    );

    let applied = apply_patch(&mut save, &valid).expect("apply");
    assert_eq!(applied.before_rev, 7);
    assert_eq!(applied.after_rev, 8);
    assert_eq!(applied.event_id, "evt-patch-patch-0001-rev8");
    let after = save.load_state().unwrap().unwrap().state;
    assert_eq!(after.rev, 8);
    assert_eq!(after.tick, 0, "apply_patch 只推进 rev，不推进回合 tick");
    assert_eq!(
        world_var(&after, "time").and_then(Json::as_str),
        Some("初春·入夜")
    );
    assert_eq!(after.events.len(), 1);
    assert_eq!(
        after.events[0].get("kind").and_then(Json::as_str),
        Some("apply_patch")
    );
    assert_eq!(
        after.events[0].get("patch_id").and_then(Json::as_str),
        Some("patch-0001")
    );
    assert_eq!(save.counts().unwrap().event_rows, 1);

    // 同一 Patch 再次 apply：base_rev 已过期 → Conflict
    let err = apply_patch(&mut save, &valid).expect_err("旧 base_rev 应拒绝");
    assert_eq!(err.code(), "BASE_REV_MISMATCH");
    assert!(matches!(err, PatchError::Conflict { .. }));
    assert_eq!(save.load_state().unwrap().unwrap().rev, 8);
    assert_eq!(save.counts().unwrap().event_rows, 1);

    // 多目标 Patch（实体 dynamic_state + 关系 stage）：在全新 rev=7 存档上校验并应用
    let temp_multi = TempDir::new("patch-multi");
    let (_store_m, mut save_m) = setup_save(&temp_multi, 7);
    let multi = fixture_patch("multi_target_patch");
    assert!(lint_patch(&multi).unwrap().ok);
    let applied = apply_patch(&mut save_m, &multi).expect("多目标 apply");
    assert_eq!(applied.after_rev, 8);
    assert_eq!(applied.diff.len(), 2);
    let after = save_m.load_state().unwrap().unwrap().state;
    assert_eq!(
        after
            .entities
            .get("ent-lin")
            .and_then(|e| e.get("dynamic_state"))
            .and_then(|d| d.get("mood"))
            .and_then(Json::as_str),
        Some("calm")
    );
    assert_eq!(
        after
            .relationships
            .get("rel-mathilda")
            .and_then(|r| r.get("stage"))
            .and_then(Json::as_str),
        Some("3")
    );
    assert_eq!(save_m.counts().unwrap().event_rows, 1);
}

#[test]
fn invalid_patches_are_rejected_without_any_state_change() {
    let cases: [(&str, &str); 7] = [
        ("protected_patch", "PROTECTED_PATH"),
        ("protected_world_key_patch", "PROTECTED_PATH"),
        ("unknown_path_patch", "UNKNOWN_PATH"),
        ("type_error_patch", "TYPE_MISMATCH"),
        ("range_error_patch", "OUT_OF_RANGE"),
        ("reference_missing_patch", "REFERENCE_NOT_FOUND"),
        ("invalid_remove_patch", "INVALID_REMOVE"),
    ];
    for (key, expected_code) in cases {
        let temp = TempDir::new(key);
        let (_store, mut save) = setup_save(&temp, 7);
        let state = save.load_state().unwrap().unwrap().state;
        let patch = fixture_patch(key);

        // lint：静态可判定的非法（受保护/未知/类型/范围）必须拒绝或报告不通过；
        // 引用存在性与 remove 目标存在性依赖状态，由 preview/apply 的同一校验器拒绝（lint 不查状态）。
        let state_dependent = matches!(key, "reference_missing_patch" | "invalid_remove_patch");
        match lint_patch(&patch) {
            Ok(report) => {
                if !state_dependent {
                    assert!(!report.ok, "{key} lint 不应通过");
                    assert!(!report.issues.is_empty(), "{key} 应有 issue");
                }
            }
            Err(err) => {
                if !state_dependent {
                    assert_eq!(err.code(), expected_code, "{key} lint 错误码");
                }
            }
        }
        // preview 与 apply 共用同一校验器 → 同一错误码
        let preview_err = preview_patch(&state, &patch).expect_err("preview 应拒绝");
        assert_eq!(preview_err.code(), expected_code, "{key} preview 错误码");
        let apply_err = apply_patch(&mut save, &patch).expect_err("apply 应拒绝");
        assert_eq!(apply_err.code(), expected_code, "{key} apply 错误码");

        // 状态、事件、日志完全未变
        let after = save.load_state().unwrap().unwrap();
        assert_eq!(after.rev, 7, "{key} 不应改 rev");
        assert_eq!(after.state.tick, 0);
        assert!(after.state.events.is_empty());
        assert_eq!(save.counts().unwrap().event_rows, 0);
        assert_eq!(
            after.content_hash,
            state.content_hash(),
            "{key} 状态哈希不应变"
        );
    }

    // 旧 base_rev 的 Patch 被拒，状态不变
    let temp = TempDir::new("stale");
    let (_store, mut save) = setup_save(&temp, 7);
    let stale = fixture_patch("stale_base_rev_patch");
    let err = apply_patch(&mut save, &stale).expect_err("旧 base_rev");
    assert_eq!(err.code(), "BASE_REV_MISMATCH");
    assert!(matches!(err, PatchError::Conflict { .. }));
    assert_eq!(save.load_state().unwrap().unwrap().rev, 7);
    assert_eq!(save.counts().unwrap().event_rows, 0);
}

#[test]
fn candidates_are_isolated_and_only_committed_variant_applies_once() {
    let temp = TempDir::new("candidates");
    let (_store, mut save) = setup_save(&temp, 7);
    let ctx = fixture_context();
    let draft = begin_turn(
        &mut save,
        &ctx.session_id,
        ctx.epoch,
        "潮汐是不是要涨了？",
        None,
    )
    .unwrap();
    assert_eq!(draft.base_rev, 7);

    let backend = MockLlmBackend::new(vec![
        llm_reply(
            "第一候选正文。",
            r#"{"ops":[{"op":"replace","path":"/world/time","value":"第一候选"}]}"#,
        ),
        llm_reply(
            "第二候选正文。",
            r#"{"ops":[{"op":"replace","path":"/world/time","value":"第二候选"}]}"#,
        ),
        llm_reply(
            "第三候选正文。",
            r#"{"ops":[{"op":"replace","path":"/world/time","value":"第三候选"}]}"#,
        ),
    ]);
    let cancel = CancelFlag::new();
    let v1 = generate_variant(&mut save, &backend, &ctx, &draft.draft_id, &cancel).unwrap();
    let v2 = generate_variant(&mut save, &backend, &ctx, &draft.draft_id, &cancel).unwrap();
    let v3 = generate_variant(&mut save, &backend, &ctx, &draft.draft_id, &cancel).unwrap();
    assert_eq!(list_variants(&save, &draft.draft_id).unwrap().len(), 3);

    // 生成 3 个候选后：世界 rev 不变、无事件、无消息、无提交计数
    let state_before = save.load_state().unwrap().unwrap();
    assert_eq!(state_before.rev, 7);
    assert!(world_var(&state_before.state, "time").is_none());
    assert_eq!(state_before.state.events.len(), 0);
    assert_eq!(save.counts().unwrap().event_rows, 0);
    assert!(save.list_messages(&ctx.session_id).unwrap().is_empty());
    assert_eq!(save.committed_message_count().unwrap(), 0);
    assert!(save.lore_state().unwrap().windows.is_empty());
    assert_eq!(
        save.load_draft(&draft.draft_id).unwrap().unwrap().status,
        DraftStatus::Ready
    );

    // 只提交第 2 个候选
    let result = commit_turn(&mut save, &draft.draft_id, &v2.variant_id).expect("提交第 2 个");
    assert_eq!(result.draft_id, draft.draft_id);
    assert_eq!(result.variant_id, v2.variant_id);
    assert_eq!(result.turn_id, "turn-000001");
    assert_eq!(result.new_rev, 8);
    assert_eq!(result.event_id, "evt-turn-000001");
    assert_eq!(result.message_ids, vec!["msg-000001", "msg-000002"]);
    assert_eq!(result.parse_status, ParseStatus::Ok);
    assert_eq!(result.effects_applied, 1);
    assert_eq!(result.committed_messages, 2);

    let after = save.load_state().unwrap().unwrap();
    assert_eq!(after.rev, 8);
    assert_eq!(after.state.tick, 1);
    assert_eq!(
        world_var(&after.state, "time").and_then(Json::as_str),
        Some("第二候选"),
        "只有选中候选的 effects 生效"
    );
    assert_eq!(
        after.state.counters.get("turn"),
        Some(&8),
        "计数器按 rev 推进"
    );
    assert_eq!(after.state.events.len(), 1);
    assert_eq!(
        after.state.events[0]
            .get("variant_id")
            .and_then(Json::as_str),
        Some(v2.variant_id.as_str())
    );
    assert_eq!(save.counts().unwrap().event_rows, 1);

    // 只写选中候选的正文
    let messages = save.list_messages(&ctx.session_id).unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0].message_id, "msg-000001");
    assert_eq!(messages[0].role, MessageRole::User);
    assert_eq!(messages[0].text, "潮汐是不是要涨了？");
    assert_eq!(messages[0].turn_id.as_deref(), Some("turn-000001"));
    assert!(messages[0].variant_id.is_none());
    assert_eq!(messages[1].message_id, "msg-000002");
    assert_eq!(messages[1].role, MessageRole::Assistant);
    assert_eq!(messages[1].text, "第二候选正文。");
    assert_eq!(messages[1].raw_text, "第二候选正文。");
    assert!(!messages[1].raw_text.contains("world_effects"));
    assert_eq!(
        messages[1].variant_id.as_deref(),
        Some(v2.variant_id.as_str())
    );
    assert_eq!(messages[1].turn_id.as_deref(), Some("turn-000001"));
    assert!(messages[1].included_in_context);
    assert_eq!(save.committed_message_count().unwrap(), 2);

    let draft_after = save.load_draft(&draft.draft_id).unwrap().unwrap();
    assert_eq!(draft_after.status, DraftStatus::Committed);
    assert_eq!(
        draft_after.selected_variant_id.as_deref(),
        Some(v2.variant_id.as_str())
    );

    // 重复提交 / 改选其他候选 → Conflict，状态不再变
    for other in [&v2.variant_id, &v1.variant_id, &v3.variant_id] {
        let err = commit_err(&mut save, &draft.draft_id, other);
        assert_eq!(err.code(), "ALREADY_COMMITTED");
        assert!(matches!(err, PatchError::Conflict { .. }));
    }
    let still = save.load_state().unwrap().unwrap();
    assert_eq!(still.rev, 8);
    assert_eq!(still.state.content_hash(), after.state.content_hash());
    assert_eq!(save.list_messages(&ctx.session_id).unwrap().len(), 2);
    assert_eq!(save.counts().unwrap().event_rows, 1);
    assert_eq!(save.committed_message_count().unwrap(), 2);

    // 已提交草稿不能再生成/作废
    let backend_extra = MockLlmBackend::new(vec![llm_reply("x", "{}")]);
    let err = generate_variant(&mut save, &backend_extra, &ctx, &draft.draft_id, &cancel)
        .expect_err("已提交草稿不能继续生成");
    assert_eq!(err.code(), "DRAFT_COMMITTED");
    assert_eq!(
        discard_draft(&mut save, &draft.draft_id)
            .unwrap_err()
            .code(),
        "DRAFT_COMMITTED"
    );

    // 新回合开始：base_rev 跟随新 rev
    let next = begin_turn(&mut save, &ctx.session_id, ctx.epoch, "那我们走吧。", None).unwrap();
    assert_eq!(next.base_rev, 8);
}

#[test]
fn invalid_effects_rejected_and_body_numbers_never_change_state() {
    let temp = TempDir::new("invalid-effects");
    let (_store, mut save) = setup_save(&temp, 7);
    let ctx = fixture_context().with_retry_bad_effects(false);
    let draft = begin_turn(&mut save, &ctx.session_id, ctx.epoch, "试试这些变化", None).unwrap();
    let backend = MockLlmBackend::new(vec![
        // 1 受保护字段
        llm_reply(
            "改世界身份",
            r#"{"ops":[{"op":"replace","path":"/world_id","value":"hack"}]}"#,
        ),
        // 2 未知路径
        llm_reply(
            "改未知变量",
            r#"{"ops":[{"op":"replace","path":"/world/nope","value":"x"}]}"#,
        ),
        // 3 类型不符
        llm_reply(
            "改时间类型",
            r#"{"ops":[{"op":"replace","path":"/world/time","value":123}]}"#,
        ),
        // 4 引用不存在
        llm_reply(
            "改不存在实体",
            r#"{"ops":[{"op":"replace","path":"/entities/ghost/dynamic_state/mood","value":"calm"}]}"#,
        ),
        // 6 范围非法
        llm_reply(
            "改关系阶段越界",
            r#"{"ops":[{"op":"replace","path":"/relationships/rel-mathilda/stage","value":"9"}]}"#,
        ),
    ]);
    let cancel = CancelFlag::new();
    let v1 = generate_variant(&mut save, &backend, &ctx, &draft.draft_id, &cancel).unwrap();
    let v2 = generate_variant(&mut save, &backend, &ctx, &draft.draft_id, &cancel).unwrap();
    let v3 = generate_variant(&mut save, &backend, &ctx, &draft.draft_id, &cancel).unwrap();
    let v4 = generate_variant(&mut save, &backend, &ctx, &draft.draft_id, &cancel).unwrap();
    let v5 = generate_variant(&mut save, &backend, &ctx, &draft.draft_id, &cancel).unwrap();
    let limit_err = generate_variant(&mut save, &backend, &ctx, &draft.draft_id, &cancel)
        .expect_err("单草稿超过 5 个候选必须被拒");
    assert_eq!(limit_err.code(), "VARIANT_LIMIT_REACHED");

    let codes = [
        (&v1.variant_id, "PROTECTED_PATH"),
        (&v2.variant_id, "UNKNOWN_PATH"),
        (&v3.variant_id, "TYPE_MISMATCH"),
        (&v4.variant_id, "REFERENCE_NOT_FOUND"),
        (&v5.variant_id, "OUT_OF_RANGE"),
    ];
    for (variant_id, expected) in codes {
        let err = commit_err(&mut save, &draft.draft_id, variant_id);
        assert_eq!(
            err.code(),
            expected,
            "候选 {variant_id} 应以 {expected} 被拒"
        );
        assert!(matches!(err, PatchError::Validation { .. }));
        // 被拒后草稿保持可改选/重生成，世界状态、日志、消息完全未变
        let state = save.load_state().unwrap().unwrap();
        assert_eq!(state.rev, 7);
        assert_eq!(state.state.tick, 0);
        assert!(state.state.events.is_empty());
        assert_eq!(save.counts().unwrap().event_rows, 0);
        assert!(save.list_messages(&ctx.session_id).unwrap().is_empty());
        assert_eq!(
            save.load_draft(&draft.draft_id).unwrap().unwrap().status,
            DraftStatus::Ready
        );
        assert!(world_var(&state.state, "time").is_none());
        assert!(!state.state.variables.contains_key("金币"));
        assert!(!state.state.variables.contains_key("好感"));
    }
    discard_draft(&mut save, &draft.draft_id).unwrap();

    // 新草稿验证：正文写死数值（partial）与格式非法（failed）。
    let draft2 = begin_turn(&mut save, &ctx.session_id, ctx.epoch, "再试两种回复", None).unwrap();
    let backend2 = MockLlmBackend::new(vec![
        // 正文写死数值但没有 effects（partial）→ 只提交正文，不改状态变量
        Ok("系统奖励：好感+999，金币+9999。".to_string()),
        // 格式非法（failed）→ 拒绝提交
        Ok("残缺<world_effects>{bad}</world_effects>".to_string()),
    ]);
    let v6 = generate_variant(&mut save, &backend2, &ctx, &draft2.draft_id, &cancel).unwrap();
    let v7 = generate_variant(&mut save, &backend2, &ctx, &draft2.draft_id, &cancel).unwrap();
    assert_eq!(v6.parse_status, ParseStatus::Partial);
    assert!(v6.world_effects.is_empty());
    assert_eq!(v7.parse_status, ParseStatus::Failed);
    let err = commit_err(&mut save, &draft2.draft_id, &v7.variant_id);
    assert_eq!(
        err.code(),
        "PARSE_FAILED",
        "候选 {v7:?} 应以 PARSE_FAILED 被拒"
    );
    assert!(matches!(err, PatchError::Validation { .. }));
    {
        let state = save.load_state().unwrap().unwrap();
        assert_eq!(state.rev, 7);
        assert_eq!(state.state.tick, 0);
        assert!(state.state.events.is_empty());
        assert_eq!(save.counts().unwrap().event_rows, 0);
        assert!(save.list_messages(&ctx.session_id).unwrap().is_empty());
    }

    // partial（无 effects）只提交正文，状态除 rev/tick 外无变量变化
    let before_vars = save.load_state().unwrap().unwrap().state.variables.clone();
    let result =
        commit_turn(&mut save, &draft2.draft_id, &v6.variant_id).expect("无 effects 可提交");
    assert_eq!(result.parse_status, ParseStatus::Partial);
    assert_eq!(result.effects_applied, 0);
    assert_eq!(result.new_rev, 8);
    let after = save.load_state().unwrap().unwrap();
    assert_eq!(after.state.variables, before_vars, "正文写死数值不进状态");
    let messages = save.list_messages(&ctx.session_id).unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1].text, "系统奖励：好感+999，金币+9999。");
}

#[test]
fn commit_is_atomic_and_rolls_back_on_mid_transaction_failure() {
    let temp = TempDir::new("atomic");
    let (_store, mut save) = setup_save(&temp, 7);
    let ctx = fixture_context();
    let draft = begin_turn(
        &mut save,
        &ctx.session_id,
        ctx.epoch,
        "把时间推到入夜",
        None,
    )
    .unwrap();
    let backend = MockLlmBackend::new(vec![llm_reply(
        "她合上气象簿。",
        r#"{"ops":[{"op":"replace","path":"/world/time","value":"初春·入夜"}]}"#,
    )]);
    let variant = generate_variant(
        &mut save,
        &backend,
        &ctx,
        &draft.draft_id,
        &CancelFlag::new(),
    )
    .unwrap();

    // 注入冲突：预占 msg-000001，使事务中途写消息失败。
    save.insert_message(&ChatMessage {
        message_id: "msg-000001".to_string(),
        session_id: "sess-inject".to_string(),
        role: MessageRole::User,
        speaker_id: None,
        text: "占位".to_string(),
        raw_text: "占位".to_string(),
        included_in_context: true,
        turn_id: None,
        variant_id: None,
        created_at: "2026-12-20T12:00:00Z".to_string(),
    })
    .unwrap();

    let err = commit_turn(&mut save, &draft.draft_id, &variant.variant_id)
        .expect_err("事务中途失败必须报错");
    assert!(
        matches!(err, PatchError::Conflict { .. } | PatchError::Store(_)),
        "{err:?}"
    );

    // 全部回滚：状态/事件/日志/消息/草稿标记/计数都未变
    let state = save.load_state().unwrap().unwrap();
    assert_eq!(state.rev, 7);
    assert_eq!(state.state.tick, 0);
    assert!(state.state.events.is_empty());
    assert!(world_var(&state.state, "time").is_none());
    assert_eq!(state.state.counters.get("turn"), Some(&0));
    assert_eq!(save.counts().unwrap().event_rows, 0);
    let draft_after = save.load_draft(&draft.draft_id).unwrap().unwrap();
    assert_eq!(draft_after.status, DraftStatus::Ready);
    assert!(draft_after.selected_variant_id.is_none());
    assert_eq!(save.committed_message_count().unwrap(), 0);
    let messages = save.list_messages(&ctx.session_id).unwrap();
    assert!(messages.is_empty(), "玩家/角色消息不得半写");
    assert!(
        save.lore_state().unwrap().windows.is_empty(),
        "LoreState 不应推进"
    );
    // 计数器在事务内自增被回滚 → 下次 commit 仍从 turn-000001/msg-000001 开始
    let all_messages = save.list_messages("sess-inject").unwrap();
    assert_eq!(all_messages.len(), 1);

    // 清掉注入占位后同一草稿重试成功
    save.delete_message("msg-000001").unwrap();
    let ok = commit_turn(&mut save, &draft.draft_id, &variant.variant_id).expect("重试成功");
    assert_eq!(ok.turn_id, "turn-000001", "失败事务不得吃掉回合序号");
    assert_eq!(ok.event_id, "evt-turn-000001");
    assert_eq!(ok.message_ids, vec!["msg-000001", "msg-000002"]);
    assert_eq!(ok.new_rev, 8);
    let after = save.load_state().unwrap().unwrap();
    assert_eq!(after.rev, 8);
    assert_eq!(
        world_var(&after.state, "time").and_then(Json::as_str),
        Some("初春·入夜")
    );
    assert_eq!(save.counts().unwrap().event_rows, 1);
    assert_eq!(save.list_messages(&ctx.session_id).unwrap().len(), 2);
    assert_eq!(save.committed_message_count().unwrap(), 2);
}

#[test]
fn commit_checks_draft_epoch_variant_and_base_rev() {
    let temp = TempDir::new("commit-checks");
    let (_store, mut save) = setup_save(&temp, 7);
    let ctx = fixture_context();

    // 草稿不存在
    assert_eq!(
        commit_err(&mut save, "draft-999999", "variant-000001").code(),
        "NOT_FOUND"
    );

    // 正常草稿 + 候选，但世界 rev 被人推进 → BASE_REV_MISMATCH
    let draft = begin_turn(&mut save, &ctx.session_id, ctx.epoch, "你好", None).unwrap();
    let backend = MockLlmBackend::new(vec![llm_reply("她点头。", "{}")]);
    let variant = generate_variant(
        &mut save,
        &backend,
        &ctx,
        &draft.draft_id,
        &CancelFlag::new(),
    )
    .unwrap();
    assert_eq!(
        commit_err(&mut save, &draft.draft_id, "variant-999999").code(),
        "NOT_FOUND",
        "候选不属于该草稿"
    );
    // 手动推进世界 rev 到 8（模拟另一回合已提交）
    save.save_state(&rich_state(8)).unwrap();
    let err = commit_err(&mut save, &draft.draft_id, &variant.variant_id);
    assert_eq!(err.code(), "BASE_REV_MISMATCH");
    assert!(matches!(err, PatchError::Conflict { .. }));
    assert_eq!(save.load_state().unwrap().unwrap().rev, 8);
    // 旧草稿已过期，作废后才能开新回合
    discard_draft(&mut save, &draft.draft_id).unwrap();

    // 作废草稿后提交 → DRAFT_DISCARDED；丢弃不改世界状态
    let draft2 = begin_turn(&mut save, &ctx.session_id, ctx.epoch, "另一种选择", None).unwrap();
    let backend2 = MockLlmBackend::new(vec![llm_reply("她转身。", "{}")]);
    let v2 = generate_variant(
        &mut save,
        &backend2,
        &ctx,
        &draft2.draft_id,
        &CancelFlag::new(),
    )
    .unwrap();
    let discarded = discard_draft(&mut save, &draft2.draft_id).unwrap();
    assert_eq!(discarded.status, DraftStatus::Discarded);
    assert_eq!(
        commit_err(&mut save, &draft2.draft_id, &v2.variant_id).code(),
        "DRAFT_DISCARDED"
    );
    assert_eq!(save.load_state().unwrap().unwrap().rev, 8);

    // epoch 不匹配：当前会话 epoch 为 1，直接写入 epoch=99 的草稿 → EpochMismatch
    let draft_bad = TurnDraft {
        draft_id: "draft-epoch-bad".to_string(),
        session_id: "sess-epoch".to_string(),
        epoch: 99,
        base_rev: 8,
        player_input: "x".to_string(),
        continues_message_id: None,
        selected_variant_id: None,
        status: DraftStatus::Ready,
        variants: vec![world_core::records::ReplyVariant {
            variant_id: "variant-epoch-bad".to_string(),
            draft_id: "draft-epoch-bad".to_string(),
            text_raw: "正文".to_string(),
            text_display: "正文".to_string(),
            world_effects: vec![],
            parse_status: ParseStatus::Ok,
            profile_id: None,
            seed: None,
            created_at: "2026-12-20T12:00:00Z".to_string(),
            continues_variant_id: None,
            lore_activations: vec![],
            attempts: 1,
            note: None,
        }],
        created_at: "2026-12-20T12:00:00Z".to_string(),
        updated_at: "2026-12-20T12:00:00Z".to_string(),
    };
    save.insert_draft(&draft_bad).unwrap();
    let err = commit_err(&mut save, "draft-epoch-bad", "variant-epoch-bad");
    assert_eq!(err.code(), "EPOCH_MISMATCH");
    assert!(matches!(err, PatchError::EpochMismatch { .. }));
}

#[test]
fn continue_pre_commit_and_post_commit_and_lore_advance_only_on_commit() {
    let temp = TempDir::new("continue");
    let (_store, mut save) = setup_save(&temp, 7);
    let ctx = fixture_context();
    let draft = begin_turn(
        &mut save,
        &ctx.session_id,
        ctx.epoch,
        "潮汐是不是要涨了？",
        None,
    )
    .unwrap();
    let backend = MockLlmBackend::new(vec![
        llm_reply(
            "她合上气象簿。",
            r#"{"ops":[{"op":"replace","path":"/world/time","value":"初春·入夜"}]}"#,
        ),
        llm_reply(
            "她接着说：先撤到石坡。",
            r#"{"ops":[{"op":"replace","path":"/world/location","value":"石坡"}]}"#,
        ),
        llm_reply("另一条平级候选。", "{}"),
    ]);
    let cancel = CancelFlag::new();
    let v1 = generate_variant(&mut save, &backend, &ctx, &draft.draft_id, &cancel).unwrap();
    assert!(
        v1.lore_activations
            .iter()
            .any(|a| a.entry_id == "tide-warning"),
        "命中的 timed 条目记录在候选上"
    );
    assert!(
        save.lore_state().unwrap().windows.is_empty(),
        "草稿不推进Sticky/Cooldown"
    );
    assert_eq!(save.committed_message_count().unwrap(), 0);

    // 提交前 Continue：追加带 continues_variant_id 的候选
    let v2 = generate_continue_variant(
        &mut save,
        &backend,
        &ctx,
        &draft.draft_id,
        &v1.variant_id,
        &cancel,
    )
    .expect("提交前续写");
    assert_eq!(
        v2.continues_variant_id.as_deref(),
        Some(v1.variant_id.as_str())
    );
    assert_eq!(v2.text_raw, "她接着说：先撤到石坡。");
    // 平级 Swipe 仍可生成；世界状态/计数/激活仍不变
    let v3 = generate_variant(&mut save, &backend, &ctx, &draft.draft_id, &cancel).unwrap();
    assert!(v3.continues_variant_id.is_none());
    assert_eq!(list_variants(&save, &draft.draft_id).unwrap().len(), 3);
    assert_eq!(save.load_state().unwrap().unwrap().rev, 7);
    assert_eq!(save.committed_message_count().unwrap(), 0);
    assert!(save.lore_state().unwrap().windows.is_empty());
    assert!(save.list_messages(&ctx.session_id).unwrap().is_empty());

    // 提交续写候选：合并链上 effects，只写 2 条消息（不重复记账）
    let result = commit_turn(&mut save, &draft.draft_id, &v2.variant_id).expect("提交续写链");
    assert_eq!(result.new_rev, 8);
    assert_eq!(result.effects_applied, 2);
    assert_eq!(result.message_ids, vec!["msg-000001", "msg-000002"]);
    assert_eq!(result.committed_messages, 2);
    let state = save.load_state().unwrap().unwrap();
    assert_eq!(state.rev, 8);
    assert_eq!(
        world_var(&state.state, "time").and_then(Json::as_str),
        Some("初春·入夜")
    );
    assert_eq!(
        world_var(&state.state, "location").and_then(Json::as_str),
        Some("石坡")
    );
    let messages = save.list_messages(&ctx.session_id).unwrap();
    assert_eq!(messages.len(), 2, "续写不重复入消息");
    assert_eq!(messages[1].text, "她合上气象簿。\n她接着说：先撤到石坡。");
    assert_eq!(
        messages[1].raw_text,
        "她合上气象簿。\n她接着说：先撤到石坡。"
    );
    assert_eq!(
        messages[1].variant_id.as_deref(),
        Some(v2.variant_id.as_str())
    );
    let assistant_msg_id = messages[1].message_id.clone();
    // Lore 激活在提交后按新 committed index 推进（sticky=1, cooldown=2, index=2）
    let lore = save.lore_state().unwrap();
    assert_eq!(lore.windows.len(), 1, "只推进命中的 timed 条目");
    let (key, window) = lore.windows.iter().next().unwrap();
    assert!(key.contains("tide-warning"), "{key}");
    assert_eq!(window.active_until, 3);
    assert_eq!(window.ready_at, 4);

    // 提交后 Continue：新草稿空输入 + 指向已提交消息；追加文本到既有消息，不新增消息、不重复计数
    let draft2 = begin_continue(&mut save, &ctx.session_id, ctx.epoch, &assistant_msg_id)
        .expect("提交后续写草稿");
    assert_eq!(draft2.player_input, "");
    assert_eq!(
        draft2.continues_message_id.as_deref(),
        Some(assistant_msg_id.as_str())
    );
    assert_eq!(draft2.base_rev, 8);
    let backend2 = MockLlmBackend::new(vec![llm_reply(
        "续写：灯芯爆了个火花。",
        r#"{"ops":[{"op":"replace","path":"/world/weather","value":"有风"}]}"#,
    )]);
    let v4 = generate_variant(&mut save, &backend2, &ctx, &draft2.draft_id, &cancel).unwrap();
    assert!(v4.continues_variant_id.is_none());
    let result2 = commit_turn(&mut save, &draft2.draft_id, &v4.variant_id).expect("提交后续写");
    assert_eq!(result2.new_rev, 9);
    assert_eq!(result2.message_ids, vec![assistant_msg_id.clone()]);
    assert_eq!(result2.committed_messages, 2, "续写不重复计数");
    assert_eq!(result2.effects_applied, 1);
    let messages2 = save.list_messages(&ctx.session_id).unwrap();
    assert_eq!(messages2.len(), 2, "续写不新增消息行");
    assert_eq!(
        messages2[1].text,
        "她合上气象簿。\n她接着说：先撤到石坡。\n续写：灯芯爆了个火花。"
    );
    assert_eq!(messages2[1].raw_text, messages2[1].text);
    assert_eq!(messages2[1].message_id, assistant_msg_id);
    let state2 = save.load_state().unwrap().unwrap();
    assert_eq!(state2.rev, 9);
    assert_eq!(
        world_var(&state2.state, "weather").and_then(Json::as_str),
        Some("有风")
    );
    assert_eq!(save.committed_message_count().unwrap(), 2);
    assert_eq!(save.counts().unwrap().event_rows, 2);
    // 第二个事件记录 turn-000002
    assert_eq!(result2.turn_id, "turn-000002");
}

#[test]
fn post_commit_edits_hide_delete_only_touch_chat_records() {
    let temp = TempDir::new("edits");
    let (_store, mut save) = setup_save(&temp, 7);
    let ctx = fixture_context();
    let draft = begin_turn(
        &mut save,
        &ctx.session_id,
        ctx.epoch,
        "潮汐是不是要涨了？",
        None,
    )
    .unwrap();
    let backend = MockLlmBackend::new(vec![llm_reply("她抬头看了一眼。", "{}")]);
    let variant = generate_variant(
        &mut save,
        &backend,
        &ctx,
        &draft.draft_id,
        &CancelFlag::new(),
    )
    .unwrap();
    commit_turn(&mut save, &draft.draft_id, &variant.variant_id).unwrap();
    let state_before = save.load_state().unwrap().unwrap();
    assert_eq!(state_before.rev, 8);
    let messages = save.list_messages(&ctx.session_id).unwrap();
    let player_id = messages[0].message_id.clone();
    let assistant_id = messages[1].message_id.clone();

    // 已提交草稿不能改玩家输入
    assert_eq!(
        edit_player_input(&mut save, &draft.draft_id, "新输入")
            .unwrap_err()
            .code(),
        "DRAFT_COMMITTED"
    );

    // 提交后编辑正文：只改显示文本，不回滚世界状态
    let edited = edit_message_text(&mut save, &assistant_id, "她抬头看了一眼，又低下头。").unwrap();
    assert_eq!(edited.text, "她抬头看了一眼，又低下头。");
    assert_eq!(edited.raw_text, "她抬头看了一眼。");
    let after_edit = save.load_state().unwrap().unwrap();
    assert_eq!(after_edit.rev, 8);
    assert_eq!(
        after_edit.state.content_hash(),
        state_before.state.content_hash()
    );

    // 隐藏消息：不进后续提示词，但世界历史/状态不变
    set_message_included(&mut save, &assistant_id, false).unwrap();
    let draft_next = begin_turn(&mut save, &ctx.session_id, ctx.epoch, "然后呢？", None).unwrap();
    let preview = preview_turn(&save, &ctx, &draft_next.draft_id).unwrap();
    let joined: String = preview
        .messages
        .iter()
        .map(|m| m.content.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        !joined.contains("又低下头"),
        "included_in_context=false 不注入提示词"
    );
    assert!(joined.contains("潮汐是不是要涨了"), "其他消息仍进入上下文");
    assert_eq!(save.load_state().unwrap().unwrap().rev, 8);

    // 隐藏后仍可重新显示
    set_message_included(&mut save, &assistant_id, true).unwrap();
    let preview2 = preview_turn(&save, &ctx, &draft_next.draft_id).unwrap();
    let joined2: String = preview2
        .messages
        .iter()
        .map(|m| m.content.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(joined2.contains("又低下头"));

    // 删除消息：只影响聊天记录与上下文，不回滚状态
    world_narrate::delete_message(&mut save, &player_id).unwrap();
    let remaining = save.list_messages(&ctx.session_id).unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].message_id, assistant_id);
    assert_eq!(save.load_state().unwrap().unwrap().rev, 8);
    assert_eq!(save.counts().unwrap().event_rows, 1);

    // 草稿阶段编辑玩家输入：旧候选失效，世界状态不变
    let backend2 = MockLlmBackend::new(vec![llm_reply("旧输入对应的候选", "{}")]);
    let old_v = generate_variant(
        &mut save,
        &backend2,
        &ctx,
        &draft_next.draft_id,
        &CancelFlag::new(),
    )
    .unwrap();
    let edited_draft =
        edit_player_input(&mut save, &draft_next.draft_id, "换一个新的输入。").unwrap();
    assert_eq!(edited_draft.player_input, "换一个新的输入。");
    assert!(edited_draft.variants.is_empty(), "旧候选失效被清除");
    assert_eq!(
        commit_err(&mut save, &draft_next.draft_id, &old_v.variant_id).code(),
        "NOT_FOUND"
    );
    assert_eq!(save.load_state().unwrap().unwrap().rev, 8);

    // 作废草稿：世界状态/日志/消息不变
    let discarded = discard_draft(&mut save, &draft_next.draft_id).unwrap();
    assert_eq!(discarded.status, DraftStatus::Discarded);
    assert_eq!(save.load_state().unwrap().unwrap().rev, 8);
    assert_eq!(save.counts().unwrap().event_rows, 1);
    assert_eq!(save.list_messages(&ctx.session_id).unwrap().len(), 1);
}
