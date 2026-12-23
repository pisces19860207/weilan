// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜 M3.2 局部体感小核 `body_reflex`（设计稿 v1.72 §11.67）。
//!
//! 职责：把已结算的生理标量与接触事件压成 8 组 × 8 个 LIF 的**只读读数**
//! （9 个 0–100 通道 + 3 个离散 flags），供规则层偏置与提示词切片使用；
//! 口径：按需挂载（同一 tick 至多一份）、只出不写、不参与焦点排序、不持有 `WorldState`；
//! 依赖边界：只依赖 `world-core::Json` 做快照编解码；无第三方 crate、无 `unsafe`、全整数定点。
#![forbid(unsafe_code)]

use world_core::Json;

/// 体感核组数（G1–G8，冻结，不做运行时扩容）。
pub const GROUPS: usize = 8;
/// 每组神经元数（4 兴奋 + 3 抑制 + 1 积分/慢适应）。
pub const PER_GROUP: usize = 8;
/// 体感核神经元总数（8 × 8 = 64）。
pub const BODY_NEURONS: usize = GROUPS * PER_GROUP;
/// 每组输入通道上限（扁平权重表的第三维）。
pub const MAX_CHANNELS_PER_GROUP: usize = 5;
/// 快照格式版本。
pub const BODY_REFLEX_SCHEMA_VERSION: u32 = 1;
/// 组内同拍发放达到该数即触发该组 flag。
pub const FIRE_FLAG_MIN: u8 = 3;
/// G7 约束读数达到该值即置 `garment_strain`。
pub const GARMENT_STRAIN_THRESHOLD: i32 = 65;
/// 输入定点上限（0–1000）。
pub const MAX_INPUT_MILLI: i64 = 1_000;
/// 适应量上限。
pub const MAX_ADAPT: i64 = 1_000;
/// 快照字节上限（设计稿 §11.67「单实体快照约 1–2 KB」）。
pub const SNAPSHOT_MAX_BYTES: usize = 2 * 1024;
/// 组读数一阶低通的每步权重（千分位）：0.3，即约 3 步追平原生膜电位均值。
/// 发放复位会让瞬时组均值锯齿归零，低通只做读数整形，不改变神经元动力学。
pub const READOUT_SMOOTH_PERMILLE: i64 = 300;

/// 组索引常量（与设计稿 §11.67 的 G1–G8 一一对应）。
pub const G_TOUCH: usize = 0;
pub const G_HEAT: usize = 1;
pub const G_AROUSAL: usize = 2;
pub const G_INHIBIT: usize = 3;
pub const G_RECOVERY: usize = 4;
pub const G_PAIN: usize = 5;
pub const G_CONSTRAINT: usize = 6;
pub const G_REFLEX: usize = 7;

/// 一个输入通道：名字 + 归属组。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChannelSpec {
    pub name: &'static str,
    pub group: usize,
}

const fn ch(name: &'static str, group: usize) -> ChannelSpec {
    ChannelSpec { name, group }
}

/// 默认通道表（以设计稿 v1.72 §11.67 现状为准，共 33 个通道）。
///
/// G6 为双出组：`pain`/`distension`/`bladder`/`traction` 驱动 `pain` 读数，
/// `itch`（虫咬/螫刺/爬行刺痒）驱动 `itch` 读数，两者共用本组 8 个神经元。
pub const CHANNELS: [ChannelSpec; 33] = [
    // G1 机械触觉
    ch("pressure", G_TOUCH),
    ch("slide", G_TOUCH),
    ch("friction", G_TOUCH),
    ch("grip", G_TOUCH),
    ch("orifice_tension", G_TOUCH),
    // G2 温度与血流
    ch("skin_temp", G_HEAT),
    ch("blood_flow", G_HEAT),
    ch("pulse", G_HEAT),
    ch("sweat", G_HEAT),
    // G3 唤起与快感
    ch("stimulus_sum", G_AROUSAL),
    ch("pleasure", G_AROUSAL),
    ch("rhythm_slope", G_AROUSAL),
    // G4 抑制与适应
    ch("suppress", G_INHIBIT),
    ch("habituation", G_INHIBIT),
    ch("restraint", G_INHIBIT),
    // G5 不应期与恢复
    ch("refractory_left", G_RECOVERY),
    ch("post_recovery", G_RECOVERY),
    ch("energy", G_RECOVERY),
    // G6 疼痛、胀满与瘙痒
    ch("pain", G_PAIN),
    ch("distension", G_PAIN),
    ch("bladder", G_PAIN),
    ch("traction", G_PAIN),
    ch("itch", G_PAIN),
    // G7 衣物与空间约束
    ch("fabric_tension", G_CONSTRAINT),
    ch("compression", G_CONSTRAINT),
    ch("wet_mark", G_CONSTRAINT),
    ch("exposure", G_CONSTRAINT),
    ch("position_valid", G_CONSTRAINT),
    // G8 自主反射
    ch("breath", G_REFLEX),
    ch("tremor", G_REFLEX),
    ch("twitch", G_REFLEX),
    ch("breath_hold", G_REFLEX),
    ch("shiver", G_REFLEX),
];

/// G6 里驱动 `pain` 读数的通道名。
const G6_PAIN_CHANNELS: [&str; 4] = ["pain", "distension", "bladder", "traction"];
/// G6 里驱动 `itch` 读数的通道名。
const G6_ITCH_CHANNELS: [&str; 1] = ["itch"];

const WEIGHT_LEN: usize = GROUPS * PER_GROUP * MAX_CHANNELS_PER_GROUP;

/// 扁平权重表：下标 `(g * PER_GROUP + n) * MAX_CHANNELS_PER_GROUP + c`，常量表推导，无随机数。
///
/// 取值 8–52（定点千分位增益）：单通道满输入 1000 时贡献 8–52 膜电位，
/// 5 通道满输入约 40–260；配合 600–1300 的阈值倍率，同组 8 个神经元错峰发放而非同拍齐射。
const fn build_weights() -> [i32; WEIGHT_LEN] {
    let mut out = [0i32; WEIGHT_LEN];
    let mut g = 0;
    while g < GROUPS {
        let mut n = 0;
        while n < PER_GROUP {
            let mut c = 0;
            while c < MAX_CHANNELS_PER_GROUP {
                let idx = (g * PER_GROUP + n) * MAX_CHANNELS_PER_GROUP + c;
                out[idx] = (8 + 4 * ((g + c + n) % 5) + 4 * n) as i32;
                c += 1;
            }
            n += 1;
        }
        g += 1;
    }
    out
}

/// 组内神经元的阈值倍率（千分位）：600…1300，同组异质，避免 8 个神经元同拍齐射。
const fn build_threshold_ratio() -> [i64; PER_GROUP] {
    let mut out = [0i64; PER_GROUP];
    let mut n = 0;
    while n < PER_GROUP {
        out[n] = 600 + 100 * n as i64;
        n += 1;
    }
    out
}

static WEIGHTS: [i32; WEIGHT_LEN] = build_weights();
static THRESHOLD_RATIO: [i64; PER_GROUP] = build_threshold_ratio();

/// 体感核参数（`PerfParams.body`）。默认值均为**初始默认、未校准**（S3 真机回填）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BodyParams {
    /// 神经元总数，固定 64（8 × 8），不做运行时扩容。
    pub body_neurons: usize,
    /// 固定仿真步长（毫秒），默认 100（10 Hz），与 tick 对齐，不做变步长。
    pub dt_ms: u32,
    /// LIF 阈值（定点毫伏），默认 1000。
    pub threshold_mv: i64,
    /// 每步膜电位保留率（千分位），默认 900。
    pub decay_permille: i64,
    /// 脉冲后不应期步数，默认 5。
    pub refractory_ticks: u64,
    /// 相邻组侧抑制强度（千分位），默认 250。
    pub inhibit_permille: i64,
    /// 组输出缩放（百分比），默认 100。
    pub readout_gain: i64,
    /// 输出硬上限，默认 100。
    pub max_readout: i64,
    /// 疼痛对唤起的**有符号**耦合，[-1000, +1000]，默认 -600。
    pub pain_arousal_gain: i64,
    /// 每次发放叠加的适应量，默认 300（§11.68 `adapt_rate_permille` 的落地载体）。
    pub adapt_step: i64,
    /// 适应量每步保留率（千分位），默认 900。
    pub adapt_decay_permille: i64,
}

impl Default for BodyParams {
    fn default() -> Self {
        Self {
            body_neurons: BODY_NEURONS,
            dt_ms: 100,
            threshold_mv: 1_000,
            decay_permille: 900,
            refractory_ticks: 5,
            inhibit_permille: 250,
            readout_gain: 100,
            max_readout: 100,
            pain_arousal_gain: -600,
            adapt_step: 60,
            adapt_decay_permille: 900,
        }
    }
}

impl BodyParams {
    pub fn validate(&self) -> Result<(), String> {
        if self.body_neurons != BODY_NEURONS {
            return Err(format!("body_neurons 必须为 {BODY_NEURONS}"));
        }
        if self.dt_ms == 0 {
            return Err("dt_ms 必须 >= 1".to_string());
        }
        if self.threshold_mv <= 0 {
            return Err("threshold_mv 必须 > 0".to_string());
        }
        if !(0..=1_000).contains(&self.decay_permille) {
            return Err("decay_permille 必须在 0..=1000".to_string());
        }
        if !(0..=1_000).contains(&self.inhibit_permille) {
            return Err("inhibit_permille 必须在 0..=1000".to_string());
        }
        if self.readout_gain < 0 || self.max_readout <= 0 {
            return Err("readout_gain 必须 >= 0、max_readout 必须 > 0".to_string());
        }
        if !(-1_000..=1_000).contains(&self.pain_arousal_gain) {
            return Err("pain_arousal_gain 必须在 -1000..=1000".to_string());
        }
        if self.adapt_step < 0 || !(0..=1_000).contains(&self.adapt_decay_permille) {
            return Err("adapt_step 必须 >= 0、adapt_decay_permille 必须在 0..=1000".to_string());
        }
        Ok(())
    }

    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("body_neurons", Json::from_u64(self.body_neurons as u64)),
            ("dt_ms", Json::from_u64(u64::from(self.dt_ms))),
            ("threshold_mv", Json::from(self.threshold_mv)),
            ("decay_permille", Json::from(self.decay_permille)),
            ("refractory_ticks", Json::from_u64(self.refractory_ticks)),
            ("inhibit_permille", Json::from(self.inhibit_permille)),
            ("readout_gain", Json::from(self.readout_gain)),
            ("max_readout", Json::from(self.max_readout)),
            ("pain_arousal_gain", Json::from(self.pain_arousal_gain)),
            ("adapt_step", Json::from(self.adapt_step)),
            (
                "adapt_decay_permille",
                Json::from(self.adapt_decay_permille),
            ),
        ])
    }

    pub fn from_json(value: &Json) -> Self {
        let mut p = Self::default();
        let Some(obj) = value.as_object() else {
            return p;
        };
        let i = |k: &str, d: i64| obj.get(k).and_then(Json::as_i64).unwrap_or(d);
        let u = |k: &str, d: u64| obj.get(k).and_then(Json::as_u64).unwrap_or(d);
        p.body_neurons = u("body_neurons", p.body_neurons as u64) as usize;
        p.dt_ms = u("dt_ms", u64::from(p.dt_ms)) as u32;
        p.threshold_mv = i("threshold_mv", p.threshold_mv);
        p.decay_permille = i("decay_permille", p.decay_permille);
        p.refractory_ticks = u("refractory_ticks", p.refractory_ticks);
        p.inhibit_permille = i("inhibit_permille", p.inhibit_permille);
        p.readout_gain = i("readout_gain", p.readout_gain);
        p.max_readout = i("max_readout", p.max_readout);
        p.pain_arousal_gain = i("pain_arousal_gain", p.pain_arousal_gain);
        p.adapt_step = i("adapt_step", p.adapt_step);
        p.adapt_decay_permille = i("adapt_decay_permille", p.adapt_decay_permille);
        p
    }
}

/// 离散标签：由组发放计数过阈值产生，只给提示词切片与规则偏置用。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BodyFlags {
    /// G8 组内同拍发放 ≥ 3。
    pub tremor: bool,
    /// G8 组内同拍发放 ≥ 3 且屏息通道 ≥ 500。
    pub holding_breath: bool,
    /// G7 约束读数 ≥ 70。
    pub garment_strain: bool,
}

impl BodyFlags {
    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("tremor", Json::from(self.tremor)),
            ("holding_breath", Json::from(self.holding_breath)),
            ("garment_strain", Json::from(self.garment_strain)),
        ])
    }
}

/// 只读读数：9 个 0–100 通道 + flags + 本步各组发放计数。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BodyReadout {
    pub touch: i32,
    pub heat: i32,
    pub arousal: i32,
    pub inhibition: i32,
    pub recovery: i32,
    pub pain: i32,
    pub itch: i32,
    pub constraint: i32,
    pub reflex: i32,
    pub flags: BodyFlags,
    /// 本步各组发放计数（0–8）：只给 flags 判定与测试用，不暴露单个神经元。
    pub fired: [u8; GROUPS],
}

impl BodyReadout {
    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("touch", Json::from(i64::from(self.touch))),
            ("heat", Json::from(i64::from(self.heat))),
            ("arousal", Json::from(i64::from(self.arousal))),
            ("inhibition", Json::from(i64::from(self.inhibition))),
            ("recovery", Json::from(i64::from(self.recovery))),
            ("pain", Json::from(i64::from(self.pain))),
            ("itch", Json::from(i64::from(self.itch))),
            ("constraint", Json::from(i64::from(self.constraint))),
            ("reflex", Json::from(i64::from(self.reflex))),
            ("flags", self.flags.to_json()),
            (
                "fired",
                Json::Array(
                    self.fired
                        .iter()
                        .map(|&v| Json::from_u64(u64::from(v)))
                        .collect(),
                ),
            ),
        ])
    }

    /// 从 JSON 还原读数（宽松：缺失/非法值回落 0/false），供 `sim_state` 存档恢复。
    pub fn from_json(value: &Json) -> Self {
        let mut out = Self::default();
        let Some(obj) = value.as_object() else {
            return out;
        };
        out.touch = obj.get("touch").and_then(Json::as_i64).unwrap_or(0) as i32;
        out.heat = obj.get("heat").and_then(Json::as_i64).unwrap_or(0) as i32;
        out.arousal = obj.get("arousal").and_then(Json::as_i64).unwrap_or(0) as i32;
        out.inhibition = obj.get("inhibition").and_then(Json::as_i64).unwrap_or(0) as i32;
        out.recovery = obj.get("recovery").and_then(Json::as_i64).unwrap_or(0) as i32;
        out.pain = obj.get("pain").and_then(Json::as_i64).unwrap_or(0) as i32;
        out.itch = obj.get("itch").and_then(Json::as_i64).unwrap_or(0) as i32;
        out.constraint = obj.get("constraint").and_then(Json::as_i64).unwrap_or(0) as i32;
        out.reflex = obj.get("reflex").and_then(Json::as_i64).unwrap_or(0) as i32;
        if let Some(flags) = obj.get("flags").and_then(Json::as_object) {
            out.flags.tremor = flags.get("tremor").and_then(Json::as_bool).unwrap_or(false);
            out.flags.holding_breath = flags
                .get("holding_breath")
                .and_then(Json::as_bool)
                .unwrap_or(false);
            out.flags.garment_strain = flags
                .get("garment_strain")
                .and_then(Json::as_bool)
                .unwrap_or(false);
        }
        if let Some(Json::Array(items)) = obj.get("fired") {
            for (slot, item) in out.fired.iter_mut().zip(items.iter()) {
                *slot = item.as_u64().unwrap_or(0).min(8) as u8;
            }
        }
        out
    }

    /// 粗粒度标签（设计稿 §11.67 二：切片只给标签 + 数值，不给神经元级细节）。
    ///
    /// 阈值：≥60 记「强/高」，30–59 记「中」，其余不出现；flags 各自一项。
    pub fn labels(&self) -> Vec<&'static str> {
        let values = [
            self.touch,
            self.heat,
            self.arousal,
            self.inhibition,
            self.recovery,
            self.pain,
            self.itch,
            self.constraint,
            self.reflex,
        ];
        let mut out: Vec<&'static str> = Vec::new();
        for (idx, value) in values.iter().enumerate() {
            if *value >= 45 {
                out.push(match idx {
                    0 => "触觉强",
                    1 => "热感强",
                    2 => "唤起高",
                    3 => "抑制强",
                    4 => "恢复中",
                    5 => "疼痛强",
                    6 => "刺痒强",
                    7 => "约束强",
                    _ => "反射明显",
                });
            } else if *value >= 20 {
                out.push(match idx {
                    0 => "触觉中",
                    1 => "热感中",
                    2 => "唤起中",
                    3 => "抑制中",
                    4 => "恢复中",
                    5 => "疼痛中",
                    6 => "刺痒中",
                    7 => "约束中",
                    _ => "反射中",
                });
            }
        }
        if self.flags.tremor {
            out.push("发抖");
        }
        if self.flags.holding_breath {
            out.push("屏息");
        }
        if self.flags.garment_strain {
            out.push("衣料绷紧");
        }
        out
    }
}

/// 局部体感小核：按需挂载、只读输出、状态可序列化。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BodyReflex {
    channels: Vec<ChannelSpec>,
    membrane: [i64; BODY_NEURONS],
    last_spike: [u64; BODY_NEURONS],
    adaptation: [i64; GROUPS],
    prev_readout: [i64; GROUPS],
    /// 组读数的低通状态（千分位读数，100_000 = 100）。发放归零会让瞬时均值锯齿，
    /// 用一阶低通（`READOUT_SMOOTH_PERMILLE`）得到可叙事的稳定强度。
    smooth: [i64; GROUPS],
    tick: u64,
}

impl Default for BodyReflex {
    fn default() -> Self {
        Self::new()
    }
}

impl BodyReflex {
    /// 用设计稿 §11.67 的完整通道表挂载。
    pub fn new() -> Self {
        Self::with_channels(CHANNELS.to_vec())
    }

    /// 用自定义通道布局挂载（单测「结构独立性」用；通道数不影响神经元数与快照大小）。
    pub fn with_channels(channels: Vec<ChannelSpec>) -> Self {
        Self {
            channels,
            membrane: [0; BODY_NEURONS],
            last_spike: [0; BODY_NEURONS],
            adaptation: [0; GROUPS],
            prev_readout: [0; GROUPS],
            smooth: [0; GROUPS],
            tick: 0,
        }
    }

    pub fn channels(&self) -> &[ChannelSpec] {
        &self.channels
    }

    pub fn neuron_count(&self) -> usize {
        BODY_NEURONS
    }

    pub fn tick(&self) -> u64 {
        self.tick
    }

    fn channel_input(&self, input: &[i32], name: &str) -> i64 {
        self.channels
            .iter()
            .position(|c| c.name == name)
            .and_then(|i| input.get(i))
            .map(|v| sanitize(*v))
            .unwrap_or(0)
    }

    fn group_input_sum(&self, input: &[i32], names: &[&str]) -> i64 {
        names
            .iter()
            .map(|name| self.channel_input(input, name))
            .sum()
    }

    /// 推进一个固定步长（`dt_ms`），返回只读读数。
    ///
    /// 顺序：tick+1 → 适应衰减 → 侧抑制/适应扣减 → LIF 累加与发放（不应期内忽略输入）
    /// → 组读数 → G6 双出 → 疼痛-唤起耦合 → flags。
    pub fn step(&mut self, params: &BodyParams, input: &[i32]) -> BodyReadout {
        self.tick = self.tick.saturating_add(1);
        let tick = self.tick;
        let threshold = params.threshold_mv.max(1);
        let decay = params.decay_permille.clamp(0, 1_000);
        let mut readouts = [0i64; GROUPS];
        let mut fired = [0u8; GROUPS];

        for (g, readout_slot) in readouts.iter_mut().enumerate() {
            // 侧抑制：只看相邻组上一拍读数，链式不闭合。
            let mut neighbor_readout = 0i64;
            if g > 0 {
                neighbor_readout += self.prev_readout[g - 1];
            }
            if g + 1 < GROUPS {
                neighbor_readout += self.prev_readout[g + 1];
            }
            let inhibit_milli = neighbor_readout * params.inhibit_permille.clamp(0, 1_000) / 1_000;

            // 适应先衰减，再从本组输入里扣除。
            self.adaptation[g] =
                self.adaptation[g] * params.adapt_decay_permille.clamp(0, 1_000) / 1_000;
            let adapt = self.adaptation[g];

            let mut spikes: u8 = 0;
            for (n, &ratio) in THRESHOLD_RATIO.iter().enumerate() {
                let idx = g * PER_GROUP + n;
                // 不应期：忽略输入，膜电位归零。
                if self.last_spike[idx] != 0
                    && tick.saturating_sub(self.last_spike[idx]) <= params.refractory_ticks
                {
                    self.membrane[idx] = 0;
                    continue;
                }
                let mut drive = 0i64;
                let mut local_c = 0usize;
                for (ci, channel) in self.channels.iter().enumerate() {
                    if channel.group != g {
                        continue;
                    }
                    if local_c >= MAX_CHANNELS_PER_GROUP {
                        break;
                    }
                    let value = input.get(ci).map(|v| sanitize(*v)).unwrap_or(0);
                    let weight = i64::from(WEIGHTS[idx * MAX_CHANNELS_PER_GROUP + local_c]);
                    drive += weight * value / 1_000;
                    local_c += 1;
                }
                drive = (drive - inhibit_milli - adapt).max(0);
                let mut membrane = self.membrane[idx] * decay / 1_000 + drive;
                let effective_threshold = threshold * ratio / 1_000;
                if membrane >= effective_threshold {
                    membrane = 0;
                    self.last_spike[idx] = tick;
                    spikes = spikes.saturating_add(1);
                }
                self.membrane[idx] = membrane;
            }
            fired[g] = spikes;
            // 适应按「本组本步发放比例」记账：8 个神经元全发时才累加满 `adapt_step`。
            self.adaptation[g] = (self.adaptation[g]
                + params.adapt_step.max(0) * i64::from(spikes) / PER_GROUP as i64)
                .min(MAX_ADAPT);

            let sum: i64 = (0..PER_GROUP)
                .map(|n| self.membrane[g * PER_GROUP + n])
                .sum();
            let mean = sum / PER_GROUP as i64;
            // 本组"被驱动的量"：膜电位（尚未发放的部分）+ 适应量（刚发放过的部分）。
            // 只取膜电位时，发放复位会让强刺激反而读低；把适应量加回即可让
            // 「越强 → 越高」单调成立，同时保留适应带来的衰减。
            let activity = (mean + self.adaptation[g]).max(0);
            // 一阶低通（千分位量程：100_000 = 100），抹掉发放锯齿。
            let raw_milli = activity * 100_000 / threshold;
            let alpha = READOUT_SMOOTH_PERMILLE.clamp(0, 1_000);
            self.smooth[g] = (self.smooth[g] * (1_000 - alpha) + raw_milli * alpha) / 1_000;
            let raw = self.smooth[g] / 1_000;
            *readout_slot =
                (raw * params.readout_gain.max(0) / 100).clamp(0, params.max_readout.max(0));
        }

        // G6 双出：同一组 8 个神经元，按输入构成拆 pain / itch。
        let pain_sum = self.group_input_sum(input, &G6_PAIN_CHANNELS);
        let itch_sum = self.group_input_sum(input, &G6_ITCH_CHANNELS);
        let total = pain_sum + itch_sum;
        let (pain, itch) = if total > 0 {
            let pain = readouts[G_PAIN] * pain_sum / total;
            (pain, readouts[G_PAIN] - pain)
        } else {
            (0, 0)
        };

        let arousal = (readouts[G_AROUSAL] + pain * params.pain_arousal_gain / 1_000)
            .clamp(0, params.max_readout.max(0));
        let breath_hold = self.channel_input(input, "breath_hold");
        let flags = BodyFlags {
            tremor: fired[G_REFLEX] >= FIRE_FLAG_MIN,
            holding_breath: fired[G_REFLEX] >= FIRE_FLAG_MIN && breath_hold >= 500,
            garment_strain: readouts[G_CONSTRAINT] >= i64::from(GARMENT_STRAIN_THRESHOLD),
        };

        self.prev_readout = readouts;

        BodyReadout {
            touch: clamp_i32(readouts[G_TOUCH], params.max_readout),
            heat: clamp_i32(readouts[G_HEAT], params.max_readout),
            arousal: clamp_i32(arousal, params.max_readout),
            inhibition: clamp_i32(readouts[G_INHIBIT], params.max_readout),
            recovery: clamp_i32(readouts[G_RECOVERY], params.max_readout),
            pain: clamp_i32(pain, params.max_readout),
            itch: clamp_i32(itch, params.max_readout),
            constraint: clamp_i32(readouts[G_CONSTRAINT], params.max_readout),
            reflex: clamp_i32(readouts[G_REFLEX], params.max_readout),
            flags,
            fired,
        }
    }

    /// 快照：64 膜电位 + 64 上次发放 tick + 8 适应量 + 8 上一拍读数 + tick。
    pub fn to_json(&self) -> Json {
        Json::object(vec![
            (
                "schema_version",
                Json::from_u64(u64::from(BODY_REFLEX_SCHEMA_VERSION)),
            ),
            ("tick", Json::from_u64(self.tick)),
            (
                "membrane",
                Json::Array(self.membrane.iter().map(|&v| Json::from(v)).collect()),
            ),
            (
                "last_spike",
                Json::Array(self.last_spike.iter().map(|&v| Json::from_u64(v)).collect()),
            ),
            (
                "adaptation",
                Json::Array(self.adaptation.iter().map(|&v| Json::from(v)).collect()),
            ),
            (
                "prev_readout",
                Json::Array(self.prev_readout.iter().map(|&v| Json::from(v)).collect()),
            ),
            (
                "smooth",
                Json::Array(self.smooth.iter().map(|&v| Json::from(v)).collect()),
            ),
        ])
    }

    /// 反序列化（宽松：缺失/非法值回落到默认 0）。通道布局不随快照走。
    pub fn from_json(value: &Json) -> Self {
        let mut reflex = Self::new();
        let Some(obj) = value.as_object() else {
            return reflex;
        };
        if let Some(tick) = obj.get("tick").and_then(Json::as_u64) {
            reflex.tick = tick;
        }
        read_i64_array(obj.get("membrane"), &mut reflex.membrane);
        read_u64_array(obj.get("last_spike"), &mut reflex.last_spike);
        read_i64_array(obj.get("adaptation"), &mut reflex.adaptation);
        read_i64_array(obj.get("prev_readout"), &mut reflex.prev_readout);
        read_i64_array(obj.get("smooth"), &mut reflex.smooth);
        reflex
    }

    /// 快照序列化后的字节数（用于 1–2 KB 断言）。
    pub fn snapshot_bytes(&self) -> usize {
        self.to_json().to_json_string().len()
    }
}

fn sanitize(value: i32) -> i64 {
    i64::from(value).clamp(0, MAX_INPUT_MILLI)
}

fn clamp_i32(value: i64, max_readout: i64) -> i32 {
    value.clamp(0, max_readout).min(i64::from(i32::MAX)) as i32
}

fn read_i64_array(value: Option<&Json>, dst: &mut [i64]) {
    if let Some(Json::Array(items)) = value {
        for (slot, item) in dst.iter_mut().zip(items.iter()) {
            if let Some(v) = item.as_i64() {
                *slot = v;
            }
        }
    }
}

fn read_u64_array(value: Option<&Json>, dst: &mut [u64]) {
    if let Some(Json::Array(items)) = value {
        for (slot, item) in dst.iter_mut().zip(items.iter()) {
            if let Some(v) = item.as_u64() {
                *slot = v;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_table_covers_all_groups() {
        assert_eq!(CHANNELS.len(), 33);
        for g in 0..GROUPS {
            let count = CHANNELS.iter().filter(|c| c.group == g).count();
            assert!(
                (1..=MAX_CHANNELS_PER_GROUP).contains(&count),
                "G{} 通道数 {}",
                g + 1,
                count
            );
        }
    }

    #[test]
    fn default_params_validate_and_roundtrip() {
        let params = BodyParams::default();
        assert!(params.validate().is_ok());
        let parsed = world_core::json::parse_str(&params.to_json().to_json_string()).unwrap();
        assert_eq!(BodyParams::from_json(&parsed), params);
        assert!(
            BodyParams {
                pain_arousal_gain: -1_001,
                ..BodyParams::default()
            }
            .validate()
            .is_err()
        );
    }

    #[test]
    fn snapshot_within_budget() {
        let mut reflex = BodyReflex::new();
        let params = BodyParams::default();
        let input = vec![500; CHANNELS.len()];
        for _ in 0..50 {
            reflex.step(&params, &input);
        }
        assert!(reflex.snapshot_bytes() <= SNAPSHOT_MAX_BYTES);
    }
}
