// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜 M3.2-S3：体感读数对**规则层**的只读偏置与冲突动作拦截（设计稿 v1.72 §11.67 三）。
//!
//! 口径：
//! - 输入只收 `body_reflex` 的只读读数 JSON（`BodyReadout::to_json`），不收文案、不收 LLM 断言；
//! - 输出只有两种：拦（`blocked`）或偏置量（`penalty_milli`），**不改世界状态**、不写 `WorldState`；
//! - 判定是纯函数 + 固定关键词表：同输入同输出，无随机、无浮点。
#![forbid(unsafe_code)]

use world_core::Json;

/// 疼痛/约束读数达到该值即拦截「重体力/大幅位移」类动作。
/// 校准依据（S3 实测，`sim_tick` + 夹具世界，G6 读数实测区间）：
/// pain 60 + injury 80 稳定约 24；pain 90 + injury 50 + 不适 50 约 43（12 tick）。
/// 即「明显疼痛」约 20–25，故 25 作为「大幅动作会出事」的拦截线。
pub const BLOCK_PAIN: i64 = 25;
/// 约束读数（衣物/空间）达到该值即拦截「脱除/脱离」类动作。
/// 当前 G7 尚无输入来源（无衣物/遮挡结算），该阈值在接上 G7 输入前不会触发。
pub const BLOCK_CONSTRAINT: i64 = 40;
/// 抑制读数（束缚/压制）达到该值即拦截「挣脱/逃跑」类动作。
pub const BLOCK_INHIBITION: i64 = 30;
/// 疼痛读数达到该值即对重体力动作给出刺激量折减（不算拦截）。
pub const BIAS_PAIN: i64 = 12;
/// 折减比例（千分位）：偏置时刺激量按 700‰ 计。
pub const BIAS_STIMULUS_PERMILLE: i64 = 700;

/// 重体力/大幅位移类动作关键词（动作 id 命中即视为冲突候选；中英双语，英文按小写比对）。
pub const HEAVY_KEYWORDS: [&str; 18] = [
    "跑", "跳", "攀", "爬", "跃", "冲", "踢", "扛", "搬", "翻越", "run", "jump", "climb", "sprint",
    "kick", "carry", "lift", "dash",
];
/// 挣脱/逃跑类动作关键词。
pub const ESCAPE_KEYWORDS: [&str; 9] = [
    "挣脱",
    "逃跑",
    "反抗",
    "挣扎",
    "逃离",
    "escape",
    "struggle",
    "flee",
    "break_free",
];
/// 脱除/脱离类动作关键词（与约束读数冲突）。
pub const UNDRESS_KEYWORDS: [&str; 9] = [
    "脱", "解带", "褪下", "扯开", "剥离", "undress", "strip", "take_off", "unbutton",
];

/// 规则层对某个动作候选的体感判定结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BodyGate {
    /// 是否拦截该动作候选（规则层不许它在本 tick 生效）。
    pub blocked: bool,
    /// 拦截原因（稳定英文码，供事件与测试断言）。
    pub reason: &'static str,
    /// 刺激量折减（千分位，1000 = 不折减）；只做偏置，不做拦截。
    pub stimulus_permille: i64,
}

impl Default for BodyGate {
    fn default() -> Self {
        Self {
            blocked: false,
            reason: "",
            stimulus_permille: 1_000,
        }
    }
}

impl BodyGate {
    fn pass(stimulus_permille: i64) -> Self {
        Self {
            blocked: false,
            reason: "",
            stimulus_permille,
        }
    }

    fn block(reason: &'static str) -> Self {
        Self {
            blocked: true,
            reason,
            stimulus_permille: 0,
        }
    }

    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("blocked", Json::from(self.blocked)),
            ("reason", Json::from(self.reason.to_string())),
            ("stimulus_permille", Json::from(self.stimulus_permille)),
        ])
    }
}

fn readout_value(body: &Json, key: &str) -> i64 {
    body.get(key).and_then(Json::as_i64).unwrap_or(0)
}

fn flag_set(body: &Json, key: &str) -> bool {
    body.get("flags")
        .and_then(|f| f.get(key))
        .and_then(Json::as_bool)
        .unwrap_or(false)
}

fn matches_any(action: &str, keywords: &[&str]) -> bool {
    let lowered = action.to_lowercase();
    keywords
        .iter()
        .any(|k| action.contains(k) || lowered.contains(&k.to_lowercase()))
}

/// 对一个动作候选做体感门控：先判拦截，再给偏置。
///
/// 优先级（确定性）：约束/衣物 → 抑制/束缚 → 疼痛。同一动作命中多条时按此顺序取第一条。
pub fn gate_action(body: &Json, action: &str) -> BodyGate {
    if action.is_empty() {
        return BodyGate::pass(1_000);
    }
    let pain = readout_value(body, "pain");
    let constraint = readout_value(body, "constraint");
    let inhibition = readout_value(body, "inhibition");

    if constraint >= BLOCK_CONSTRAINT
        && (flag_set(body, "garment_strain") || matches_any(action, &UNDRESS_KEYWORDS))
    {
        return BodyGate::block("body.constraint_blocks_undress");
    }
    if inhibition >= BLOCK_INHIBITION && matches_any(action, &ESCAPE_KEYWORDS) {
        return BodyGate::block("body.inhibition_blocks_escape");
    }
    if pain >= BLOCK_PAIN && matches_any(action, &HEAVY_KEYWORDS) {
        return BodyGate::block("body.pain_blocks_exertion");
    }
    if pain >= BIAS_PAIN && matches_any(action, &HEAVY_KEYWORDS) {
        return BodyGate::pass(BIAS_STIMULUS_PERMILLE);
    }
    BodyGate::pass(1_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(pain: i64, constraint: i64, inhibition: i64) -> Json {
        Json::object(vec![
            ("pain", Json::from(pain)),
            ("constraint", Json::from(constraint)),
            ("inhibition", Json::from(inhibition)),
            (
                "flags",
                Json::object(vec![("garment_strain", Json::from(false))]),
            ),
        ])
    }

    #[test]
    fn pain_blocks_exertion() {
        let gate = gate_action(&body(30, 0, 0), "奔跑");
        assert!(gate.blocked);
        assert_eq!(gate.reason, "body.pain_blocks_exertion");
        assert_eq!(gate.stimulus_permille, 0);
    }

    #[test]
    fn pain_biases_without_blocking() {
        let gate = gate_action(&body(18, 0, 0), "跑");
        assert!(!gate.blocked);
        assert_eq!(gate.stimulus_permille, BIAS_STIMULUS_PERMILLE);
    }

    #[test]
    fn constraint_blocks_undress() {
        let gate = gate_action(&body(0, 50, 0), "脱下外套");
        assert!(gate.blocked);
        assert_eq!(gate.reason, "body.constraint_blocks_undress");
    }

    #[test]
    fn inhibition_blocks_escape() {
        let gate = gate_action(&body(0, 0, 50), "挣脱");
        assert!(gate.blocked);
        assert_eq!(gate.reason, "body.inhibition_blocks_escape");
    }

    #[test]
    fn calm_body_passes() {
        let gate = gate_action(&body(10, 10, 10), "奔跑");
        assert_eq!(gate, BodyGate::pass(1_000));
        assert_eq!(gate_action(&body(10, 10, 10), ""), BodyGate::pass(1_000));
    }
}
