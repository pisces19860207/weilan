// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! `world-sim::body_reflex` 集成测试（设计稿 v1.72 §11.67 / M3.2-S2 派工单第六节 10 条）。
//!
//! 口径：只验证读数行为与确定性，不校验世界真值；语料与内容语义不在本层。

use std::collections::BTreeMap;

use world_core::{Json, WorldState};
use world_sim::body_reflex::{
    BODY_NEURONS, BodyParams, BodyReflex, CHANNELS, ChannelSpec, GARMENT_STRAIN_THRESHOLD, GROUPS,
    SNAPSHOT_MAX_BYTES,
};

/// 确定性伪随机输入（LCG，无第三方 crate）。
struct Lcg(u64);

impl Lcg {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_input(&mut self, channels: usize) -> Vec<i32> {
        (0..channels)
            .map(|_| {
                self.0 = self
                    .0
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                ((self.0 >> 33) % 1_001) as i32
            })
            .collect()
    }
}

fn empty_world() -> WorldState {
    WorldState {
        world_id: "w-body-reflex".to_string(),
        seed: "seed-body-reflex".to_string(),
        rev: 0,
        tick: 0,
        clock_minutes: 0,
        variables: BTreeMap::new(),
        entities: BTreeMap::new(),
        relationships: BTreeMap::new(),
        events: Vec::new(),
        counters: BTreeMap::new(),
    }
}

fn readouts(readout: &world_sim::BodyReadout) -> [i32; 9] {
    [
        readout.touch,
        readout.heat,
        readout.arousal,
        readout.inhibition,
        readout.recovery,
        readout.pain,
        readout.itch,
        readout.constraint,
        readout.reflex,
    ]
}

fn full_input(value: i32) -> Vec<i32> {
    vec![value; CHANNELS.len()]
}

fn index_of(name: &str) -> usize {
    CHANNELS
        .iter()
        .position(|c| c.name == name)
        .unwrap_or_else(|| panic!("通道 {name} 不存在"))
}

fn mean(samples: &[i32]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    samples.iter().map(|&v| f64::from(v)).sum::<f64>() / samples.len() as f64
}

#[test]
fn t01_same_input_reproduces_readouts_and_snapshot() {
    let params = BodyParams::default();
    let mut a = BodyReflex::new();
    let mut b = BodyReflex::new();
    let mut rng = Lcg::new(7);
    let inputs: Vec<Vec<i32>> = (0..200).map(|_| rng.next_input(CHANNELS.len())).collect();
    for input in &inputs {
        let ra = a.step(&params, input);
        let rb = b.step(&params, input);
        assert_eq!(ra, rb, "同输入读数必须逐字一致");
    }
    assert_eq!(
        a.to_json().to_json_string(),
        b.to_json().to_json_string(),
        "同输入快照必须逐字节一致"
    );
}

#[test]
fn t02_sustained_max_input_stays_bounded() {
    let params = BodyParams::default();
    let mut reflex = BodyReflex::new();
    let input = full_input(1_000);
    for step in 0..200 {
        let readout = reflex.step(&params, &input);
        for (i, value) in readouts(&readout).iter().enumerate() {
            assert!(
                (0..=100).contains(value),
                "第 {step} 步第 {i} 个读数越界：{value}"
            );
        }
    }
    assert!(reflex.snapshot_bytes() <= SNAPSHOT_MAX_BYTES);
}

#[test]
fn t03_refractory_blocks_respike_for_five_steps() {
    // 单通道 + 极低阈值：8 个神经元同拍齐射，便于观察不应期窗口。
    // 阈值取 10 是为了让权重 8–52 的单通道满输入在首拍就能越过有效阈值（6–13）。
    let layout = vec![ChannelSpec {
        name: "pressure",
        group: 0,
    }];
    let params = BodyParams {
        threshold_mv: 10,
        refractory_ticks: 5,
        inhibit_permille: 0,
        adapt_step: 0,
        ..BodyParams::default()
    };
    let mut reflex = BodyReflex::with_channels(layout);
    let input = [1_000];
    let mut fired: Vec<u8> = Vec::new();
    for _ in 0..7 {
        let readout = reflex.step(&params, &input);
        fired.push(readout.fired[0]);
    }
    assert_eq!(fired[0], 8, "首拍应 8 个神经元齐射，实际 {fired:?}");
    for (i, count) in fired.iter().enumerate().take(6).skip(1) {
        assert_eq!(*count, 0, "第 {} 步仍在不应期，不应发放：{fired:?}", i + 1);
    }
    assert_eq!(fired[6], 8, "不应期 5 步后第 6 步应可再发：{fired:?}");
}

#[test]
fn t04_lateral_inhibition_suppresses_neighbors() {
    let params = BodyParams::default();
    // 基线：只喂 G2（heat）通道到中等强度（避免饱和，便于看出抑制量）。
    let mut base_input = vec![0; CHANNELS.len()];
    for name in ["skin_temp", "blood_flow", "pulse", "sweat"] {
        base_input[index_of(name)] = 500;
    }
    // 实验：同上，再加满 G3（arousal）三通道。
    let mut with_g3 = base_input.clone();
    for name in ["stimulus_sum", "pleasure", "rhythm_slope"] {
        with_g3[index_of(name)] = 800;
    }

    let run = |input: &[i32]| -> Vec<[i32; 9]> {
        let mut reflex = BodyReflex::new();
        (0..80)
            .map(|_| readouts(&reflex.step(&params, input)))
            .collect()
    };
    let base = run(&base_input);
    let excited = run(&with_g3);

    let tail = |rows: &[[i32; 9]], idx: usize| -> f64 {
        mean(&rows[60..80].iter().map(|r| r[idx]).collect::<Vec<_>>())
    };
    // 索引：0 touch / 1 heat / 2 arousal / 3 inhibition / 4 recovery
    let base_heat = tail(&base, 1);
    let g3 = tail(&excited, 2);
    let heat = tail(&excited, 1);
    let inhibition = tail(&excited, 3);
    let touch = tail(&excited, 0);
    let reflex = tail(&excited, 8);

    assert!(g3 > 10.0, "G3 被刺激后应有读数，实际 {g3}");
    assert!(
        base_heat - heat >= 5.0,
        "G2 应被 G3 侧抑制压低：{heat} vs 基线 {base_heat}"
    );
    assert!(
        inhibition < 5.0,
        "G4 与 G3 相邻，被抑制后不应起量：{inhibition}"
    );
    assert!(touch < 5.0, "G1 未受刺激且非相邻，读数应基本不动：{touch}");
    assert!(reflex < 5.0, "G8 离 G3 较远，读数应基本不动：{reflex}");
}

#[test]
fn t05_adaptation_settles_then_recovers() {
    let params = BodyParams::default();
    let mut reflex = BodyReflex::new();
    let strong = full_input(800);
    let mut series = Vec::new();
    for _ in 0..200 {
        series.push(reflex.step(&params, &strong).touch);
    }
    assert!(
        series[10] > series[0],
        "读数应先升：{} -> {}",
        series[0],
        series[10]
    );
    assert!(series.iter().all(|v| (0..=100).contains(v)));

    let early = mean(&series[60..80]);
    let late = mean(&series[160..180]);
    assert!(
        (early - late).abs() <= 8.0,
        "恒定输入下读数应趋稳（不无限上升）：{early} vs {late}"
    );

    let zero = full_input(0);
    for _ in 0..60 {
        reflex.step(&params, &zero);
    }
    let recovered_floor = reflex.step(&params, &zero).touch;
    assert!(
        recovered_floor < 5,
        "长时间零输入应回落到 <5：{recovered_floor}"
    );

    let mut after = Vec::new();
    for _ in 0..20 {
        after.push(reflex.step(&params, &strong).touch);
    }
    assert!(
        mean(&after) >= late * 0.5,
        "适应衰减后应能恢复响应：{} vs 稳态 {late}",
        mean(&after)
    );
}

#[test]
fn t06_structure_is_layout_independent() {
    let minimal = vec![
        ChannelSpec {
            name: "pressure",
            group: 0,
        },
        ChannelSpec {
            name: "itch",
            group: 5,
        },
    ];
    let a = BodyReflex::with_channels(minimal.clone());
    let b = BodyReflex::with_channels(CHANNELS.to_vec());
    assert_eq!(a.neuron_count(), BODY_NEURONS);
    assert_eq!(b.neuron_count(), BODY_NEURONS);
    assert_eq!(
        a.snapshot_bytes(),
        b.snapshot_bytes(),
        "通道布局不应改变快照字节数"
    );

    // 各自可复现：同布局同输入 → 同样读数。
    let params = BodyParams::default();
    let run = |layout: &[ChannelSpec], input: &[i32]| -> Vec<[i32; 9]> {
        let mut reflex = BodyReflex::with_channels(layout.to_vec());
        (0..60)
            .map(|_| readouts(&reflex.step(&params, input)))
            .collect()
    };
    let minimal_input = [900, 400];
    let first = run(&minimal, &minimal_input);
    let second = run(&minimal, &minimal_input);
    assert_eq!(first, second, "同布局同输入必须可复现");

    let full = run(&CHANNELS, &full_input(400));
    let full_again = run(&CHANNELS, &full_input(400));
    assert_eq!(full, full_again);
}

#[test]
fn t07_g6_splits_pain_and_itch() {
    let params = BodyParams::default();
    let mut itch_input = vec![0; CHANNELS.len()];
    itch_input[index_of("itch")] = 1_000;
    let mut pain_input = vec![0; CHANNELS.len()];
    pain_input[index_of("pain")] = 1_000;

    let mut itch_reflex = BodyReflex::new();
    let mut pain_reflex = BodyReflex::new();
    let mut itch_peak = 0;
    let mut pain_peak = 0;
    for _ in 0..40 {
        let itch = itch_reflex.step(&params, &itch_input);
        let pain = pain_reflex.step(&params, &pain_input);
        itch_peak = itch_peak.max(itch.itch);
        pain_peak = pain_peak.max(pain.pain);
        assert_eq!(pain.itch, 0, "只喂疼痛通道时 itch 必须为 0");
        assert_eq!(itch.pain, 0, "只喂虫咬/刺痒通道时 pain 必须为 0");
    }
    assert!(itch_peak > 10, "虫咬通道应推动 itch 读数：{itch_peak}");
    assert!(pain_peak > 10, "疼痛通道应推动 pain 读数：{pain_peak}");
}

#[test]
fn t08_out_of_range_and_missing_channels_do_not_panic() {
    let params = BodyParams::default();
    let mut reflex = BodyReflex::new();
    for input in [full_input(-500), full_input(5_000), vec![0, 0], Vec::new()] {
        let readout = reflex.step(&params, &input);
        for value in readouts(&readout) {
            assert!(
                (0..=100).contains(&value),
                "越界输入后读数仍须有界：{value}"
            );
        }
    }

    // 强刺激后再长时间零输入：读数回落。
    for _ in 0..40 {
        reflex.step(&params, &full_input(1_000));
    }
    let mut zero = full_input(0);
    zero[index_of("breath_hold")] = 0;
    for _ in 0..100 {
        reflex.step(&params, &zero);
    }
    let readout = reflex.step(&params, &zero);
    for (i, value) in readouts(&readout).iter().enumerate() {
        assert!(*value < 5, "长时间零输入后第 {i} 个读数应回落：{value}");
    }
    assert!(!readout.flags.tremor);
    assert!(!readout.flags.garment_strain);
}

#[test]
fn t09_step_is_read_only_for_world_state() {
    let params = BodyParams::default();
    let mut reflex = BodyReflex::new();
    let world = empty_world();
    let before_hash = world.content_hash();
    let before_json = world.to_json().to_json_string();
    let readout = reflex.step(&params, &full_input(600));
    assert!((0..=100).contains(&readout.touch));
    assert_eq!(world.content_hash(), before_hash, "体感核不得改写世界真值");
    assert_eq!(world.to_json().to_json_string(), before_json);
    // `step` 不接受 `&mut WorldState`：只读性由签名保证（本行即编译期断言）。
    let _typed: fn(&mut BodyReflex, &BodyParams, &[i32]) -> world_sim::BodyReadout =
        BodyReflex::step;
}

#[test]
fn t10_snapshot_roundtrip_continues_identically() {
    let params = BodyParams::default();
    let mut reflex = BodyReflex::new();
    let mut rng = Lcg::new(99);
    for _ in 0..30 {
        let input = rng.next_input(CHANNELS.len());
        reflex.step(&params, &input);
    }
    let snapshot = reflex.to_json();
    let mut restored = BodyReflex::from_json(&snapshot);
    assert_eq!(
        restored.snapshot_bytes(),
        reflex.snapshot_bytes(),
        "往返后快照字节数必须一致"
    );
    assert_eq!(
        restored.to_json().to_json_string(),
        snapshot.to_json_string(),
        "快照往返必须逐字节稳定"
    );

    let mut rng_a = Lcg::new(4242);
    let mut rng_b = Lcg::new(4242);
    for step in 0..100 {
        let ra = reflex.step(&params, &rng_a.next_input(CHANNELS.len()));
        let rb = restored.step(&params, &rng_b.next_input(CHANNELS.len()));
        assert_eq!(ra, rb, "第 {step} 步读数在往返后必须一致");
    }
    assert_eq!(
        reflex.to_json().to_json_string(),
        restored.to_json().to_json_string()
    );
}

#[test]
fn t11_flags_follow_group_firing_and_constraint() {
    let params = BodyParams::default();
    let mut reflex = BodyReflex::new();
    let mut input = vec![0; CHANNELS.len()];
    for name in [
        "fabric_tension",
        "compression",
        "wet_mark",
        "exposure",
        "position_valid",
    ] {
        input[index_of(name)] = 1_000;
    }
    input[index_of("breath_hold")] = 1_000;
    for name in ["breath", "tremor", "twitch", "shiver"] {
        input[index_of(name)] = 1_000;
    }
    let mut saw_tremor = false;
    let mut saw_breath = false;
    let mut saw_strain = false;
    for _ in 0..80 {
        let readout = reflex.step(&params, &input);
        assert_eq!(
            readout.flags.garment_strain,
            readout.constraint >= GARMENT_STRAIN_THRESHOLD,
            "garment_strain 必须跟随 G7 读数"
        );
        if readout.flags.tremor {
            saw_tremor = true;
        }
        if readout.flags.holding_breath {
            saw_breath = true;
        }
        if readout.flags.garment_strain {
            saw_strain = true;
        }
    }
    assert!(saw_tremor, "G8 连射时应置 tremor");
    assert!(saw_breath, "屏息通道高时应置 holding_breath");
    assert!(saw_strain, "G7 满负荷应置 garment_strain");
}

#[test]
fn t12_snapshot_encoding_is_json_stable() {
    let params = BodyParams::default();
    let mut reflex = BodyReflex::new();
    reflex.step(&params, &full_input(300));
    let text = reflex.to_json().to_json_string();
    let parsed = world_core::json::parse_str(&text).expect("快照应是合法 JSON");
    assert!(matches!(parsed, Json::Object(_)));
    let again = BodyReflex::from_json(&parsed);
    assert_eq!(again.to_json().to_json_string(), text);
    assert_eq!(GROUPS, 8);
}
