// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜 M3.2-S3：体感核 33 通道输入装配（设计稿 v1.72 §11.67）。
//!
//! 职责：把**世界模型自己算出的量**（`dynamic_state.physiology` 的已结算标量 + 本 tick 已结算的
//! 接触刺激量）映射成 `body_reflex` 的 33 个输入通道（0–1000 千分位）。
//!
//! 口径：
//! - **LLM 不能提供输入**：本模块只读 `WorldState`，不读任何叙事文本、不接受外部任意值；
//! - 没有对应来源的通道保持 0（不编造、不拿随机数填充），缺口记在 `docs/M3.2交付.md` 的 S3 节；
//! - 纯整数定点，无浮点、无随机；同一世界状态 + 同一刺激量 → 同一输入向量（可重放）。
#![forbid(unsafe_code)]

use crate::body_reflex::{ChannelSpec, MAX_INPUT_MILLI};
use world_core::{Json, WorldState};

/// 环境温度基线（摄氏度 ×10），与 `sim_tick` 里 `PhysiologyUpdateContext.ambient_temp_c_x10` 同源。
pub const AMBIENT_TEMP_C_X10: i64 = 220;
/// 玩家刺激量在输入通道里的上限（与 `MAX_INPUT_MILLI` 一致）。
const STIMULUS_CAP: i64 = MAX_INPUT_MILLI;

/// 玩家实体的已结算生理状态（`dynamic_state.physiology`）；没有生理档案时返回 `None`。
pub fn player_physiology(world: &WorldState) -> Option<Json> {
    world
        .entities
        .get("player")
        .and_then(|e| e.get("dynamic_state"))
        .and_then(|d| d.get("physiology"))
        .filter(|v| v.is_object())
        .cloned()
}

fn clamp_milli(value: i64) -> i32 {
    value.clamp(0, MAX_INPUT_MILLI) as i32
}

fn field(physiology: Option<&Json>, key: &str) -> i64 {
    physiology
        .and_then(|p| p.get(key))
        .and_then(Json::as_i64)
        .unwrap_or(0)
}

/// 按通道表装配一帧输入。
///
/// - `channels`：体感核当前通道布局（默认即设计稿 §11.67 的 33 通道表）；
/// - `stimuli_milli`：本 tick 已结算的玩家接触刺激量（`SimTickInput.stimuli["player"]`，0–1000）；
/// - 通道名不在映射里的一律为 0（缺口，不猜）。
pub fn assemble_body_input(
    world: &WorldState,
    channels: &[ChannelSpec],
    stimuli_milli: i64,
) -> Vec<i32> {
    let physiology = player_physiology(world);
    assemble_from_physiology(physiology.as_ref(), channels, stimuli_milli)
}

/// 用一份**结算前**的生理快照装配输入。
///
/// 为什么用结算前：`step_physiology` 会在同一 tick 内把即时量（唤起等）衰减回基线，
/// 体感核要反映的是「本 tick 发生的刺激」，不是「衰减后的残值」。
pub fn assemble_from_physiology(
    physiology: Option<&Json>,
    channels: &[ChannelSpec],
    stimuli_milli: i64,
) -> Vec<i32> {
    let p = physiology;
    let stimulus = stimuli_milli.clamp(0, STIMULUS_CAP);
    let arousal = field(p, "arousal");
    let erection = field(p, "erection");
    let pain = field(p, "pain");
    let injury = field(p, "injury");
    let fatigue = field(p, "fatigue");
    let energy = field(p, "energy");
    let heart_rate = field(p, "heart_rate");
    let respiration = field(p, "respiration");
    let refractory_minutes = field(p, "refractory_minutes");
    let post_recovery = field(p, "post_orgasm_recovery");
    let genital_discomfort = field(p, "genital_discomfort");
    let urinary_discomfort = field(p, "urinary_discomfort");

    channels
        .iter()
        .map(|channel| {
            let value: i64 = match channel.name {
                // G1 机械触觉：只有刺激量与勃起张力有来源；slide/grip 无来源（缺接触几何）。
                "pressure" => stimulus,
                "friction" => stimulus / 2,
                "orifice_tension" => erection * 4,
                // G2 温度与血流：环境温度固定基线；血流/脉搏/汗来自生理标量。
                "skin_temp" => AMBIENT_TEMP_C_X10,
                "blood_flow" => erection * 5,
                "pulse" => (heart_rate - 60).max(0) * 20,
                "sweat" => arousal * 6,
                // G3 唤起与快感：刺激量 + 生理唤起；rhythm_slope 无来源（无节律结算）。
                "stimulus_sum" => stimulus,
                "pleasure" => arousal * 10,
                // G4 抑制与适应：疼痛压制 + 疲劳适应；restraint 无来源（无束缚模型）。
                "suppress" => pain * 10,
                "habituation" => fatigue * 5,
                // G5 不应期与恢复。
                "refractory_left" => {
                    if refractory_minutes > 0 {
                        refractory_minutes * 30
                    } else {
                        0
                    }
                }
                "post_recovery" => post_recovery * 10,
                "energy" => energy * 10,
                // G6 疼痛、胀满与瘙痒：pain/distension/bladder/traction 有来源；itch 无来源。
                "pain" => pain * 10,
                "distension" => genital_discomfort * 10,
                "bladder" => urinary_discomfort * 10,
                "traction" => injury * 10,
                // G7 衣物与空间约束：世界模型暂无衣物/遮挡/朝向结算，全部保持 0（能力缺口，见交付文档）。
                // G8 自主反射：呼吸/疲劳有来源；twitch/breath_hold/shiver 无来源。
                "breath" => respiration * 20,
                "tremor" => fatigue * 10,
                _ => 0,
            };
            clamp_milli(value)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::body_reflex::CHANNELS;

    fn index_of(name: &str) -> usize {
        CHANNELS
            .iter()
            .position(|c| c.name == name)
            .expect("通道存在")
    }

    fn phys(pairs: Vec<(&str, i64)>) -> Json {
        let mut obj: std::collections::BTreeMap<String, Json> = std::collections::BTreeMap::new();
        for (k, v) in pairs {
            obj.insert(k.to_string(), Json::from(v));
        }
        Json::Object(obj)
    }

    #[test]
    fn maps_physiology_to_named_channels() {
        let p = phys(vec![
            ("arousal", 50),
            ("erection", 40),
            ("pain", 30),
            ("injury", 20),
            ("fatigue", 10),
            ("energy", 70),
            ("heart_rate", 90),
            ("respiration", 18),
            ("refractory_minutes", 10),
            ("post_orgasm_recovery", 40),
            ("genital_discomfort", 25),
            ("urinary_discomfort", 5),
        ]);
        let input = assemble_from_physiology(Some(&p), &CHANNELS, 600);
        assert_eq!(input.len(), 33);
        assert_eq!(input[index_of("pressure")], 600);
        assert_eq!(input[index_of("friction")], 300);
        assert_eq!(input[index_of("orifice_tension")], 160);
        assert_eq!(input[index_of("blood_flow")], 200);
        assert_eq!(input[index_of("pulse")], 600);
        assert_eq!(input[index_of("sweat")], 300);
        assert_eq!(input[index_of("stimulus_sum")], 600);
        assert_eq!(input[index_of("pleasure")], 500);
        assert_eq!(input[index_of("suppress")], 300);
        assert_eq!(input[index_of("habituation")], 50);
        assert_eq!(input[index_of("refractory_left")], 300);
        assert_eq!(input[index_of("post_recovery")], 400);
        assert_eq!(input[index_of("energy")], 700);
        assert_eq!(input[index_of("pain")], 300);
        assert_eq!(input[index_of("distension")], 250);
        assert_eq!(input[index_of("bladder")], 50);
        assert_eq!(input[index_of("traction")], 200);
        assert_eq!(input[index_of("breath")], 360);
        assert_eq!(input[index_of("tremor")], 100);
        // 无来源的通道保持 0（不编造）。
        for name in ["slide", "grip", "rhythm_slope", "restraint", "itch"] {
            assert_eq!(input[index_of(name)], 0, "{name} 无来源应为 0");
        }
        for name in [
            "fabric_tension",
            "compression",
            "wet_mark",
            "exposure",
            "position_valid",
        ] {
            assert_eq!(input[index_of(name)], 0, "G7 {name} 无来源应为 0");
        }
    }

    #[test]
    fn missing_physiology_yields_zero_inputs() {
        let input = assemble_from_physiology(None, &CHANNELS, 0);
        // 没有生理档案时只有环境温度基线有值，其余全部为 0（不编造）。
        for (idx, value) in input.iter().enumerate() {
            if CHANNELS[idx].name == "skin_temp" {
                assert_eq!(*value, AMBIENT_TEMP_C_X10 as i32);
            } else {
                assert_eq!(*value, 0, "{} 应为 0", CHANNELS[idx].name);
            }
        }
    }

    #[test]
    fn stimulus_is_clamped_to_milli_range() {
        let input = assemble_from_physiology(None, &CHANNELS, 9_999);
        assert_eq!(input[index_of("pressure")], 1_000);
    }
}
