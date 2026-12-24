// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜 M7 基准命令（只读测量；全部走既有 Rust 内核 / FFI，不新增业务语义）。
//!
//! 职责：`weilan-cli` 的 M7 参数输出与压测子命令（`m7-params` / `bench-lore` / `bench-sim` / `bench-store`）；
//! 口径：每条命令输出一份 JSON 读数（微秒耗时、字节数、命中/错误码），供 `tools/m7_perf_bench.py` 做 P95 与汇总；
//! 依赖边界：world-core / world-lore / world-sim / world-ffi / world-card；不联网、不读密钥、不引第三方库。
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use world_core::Json;
use world_core::json::parse_str;
use world_core::now_iso8601;
use world_core::records::{ChatMessage, MessageRole};
use world_ffi::{Engine, FfiError};
use world_lore::{LoreQuery, LoreScope, LoreSource, parse_lorebook, query_lore};
use world_rules::npc::register_lore_npcs;
use world_sim::{PerfParams, SimConfig, SimState, SimTickInput, sim_tick};
use world_store::SaveStore;

/// M7 子命令分派；不是 M7 命令时返回 `None`，交回 `main` 处理。
pub fn dispatch(cmd: &str, args: &[String]) -> Option<i32> {
    match cmd {
        "m7-params" => Some(cmd_m7_params(args)),
        "bench-lore" => Some(cmd_bench_lore(args)),
        "bench-sim" => Some(cmd_bench_sim(args)),
        "bench-store" => Some(cmd_bench_store(args)),
        "bench-recall" => Some(cmd_bench_recall(args)),
        "bench-scale" => Some(cmd_bench_scale(args)),
        "llm-drill" => Some(cmd_llm_drill(args)),
        "headless-century" => Some(cmd_headless_century(args)),
        "bench-neuron" => Some(cmd_bench_neuron(args)),
        "bench-body" => Some(cmd_bench_body(args)),
        _ => None,
    }
}

fn repo_root() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest.join("../../..").canonicalize().unwrap_or(manifest)
}

fn read_json(path: &Path) -> Result<Json, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}：{e}", path.display()))?;
    parse_str(&text).map_err(|e| format!("{}：{e:?}", path.display()))
}

// ---------- 通用参数解析 ----------

struct Args {
    kv: BTreeMap<String, String>,
    flags: BTreeSet<String>,
}

impl Args {
    fn parse(args: &[String], allowed: &[&str]) -> Result<Self, String> {
        let mut kv = BTreeMap::new();
        let mut flags = BTreeSet::new();
        let mut i = 0;
        while i < args.len() {
            let arg = &args[i];
            let Some(key) = arg.strip_prefix("--") else {
                return Err(format!("未知参数：{arg}"));
            };
            if !allowed.contains(&key) {
                return Err(format!("未知参数：{arg}"));
            }
            if i + 1 < args.len() && !args[i + 1].starts_with("--") {
                kv.insert(key.to_string(), args[i + 1].clone());
                i += 2;
            } else {
                flags.insert(key.to_string());
                i += 1;
            }
        }
        Ok(Self { kv, flags })
    }

    fn has(&self, key: &str) -> bool {
        self.flags.contains(key)
    }

    fn str(&self, key: &str) -> Option<&str> {
        self.kv.get(key).map(String::as_str)
    }

    fn usize_or(&self, key: &str, default: usize) -> Result<usize, String> {
        match self.kv.get(key) {
            Some(v) => v
                .parse::<usize>()
                .map_err(|_| format!("--{key} 需要非负整数，收到 {v}")),
            None => Ok(default),
        }
    }
}

// ---------- 通用读数工具 ----------

fn ju(n: u64) -> Json {
    Json::from_u64(n)
}

fn us(n: u128) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

fn stats_json(samples: &[u64]) -> Json {
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let pct = |p: f64| -> u64 {
        if sorted.is_empty() {
            return 0;
        }
        let rank = (p * sorted.len() as f64).ceil() as usize;
        sorted[rank.saturating_sub(1).min(sorted.len() - 1)]
    };
    let sum: u128 = sorted.iter().map(|&v| u128::from(v)).sum();
    let mean = if sorted.is_empty() {
        0.0
    } else {
        sum as f64 / sorted.len() as f64
    };
    let mut fields = vec![
        ("count", ju(sorted.len() as u64)),
        ("min_us", ju(sorted.first().copied().unwrap_or(0))),
        ("p50_us", ju(pct(0.50))),
        ("p95_us", ju(pct(0.95))),
        ("max_us", ju(sorted.last().copied().unwrap_or(0))),
        ("mean_us", Json::from_f64(mean).unwrap_or(Json::Null)),
        ("total_us", ju(us(sum))),
    ];
    if sorted.len() <= 64 {
        fields.push((
            "samples_us",
            Json::Array(sorted.iter().map(|&v| ju(v)).collect()),
        ));
    }
    Json::object(fields)
}

/// `--hold-stdin` 协议：打印 `READY` 并等待父进程回一行，用于父进程在检查点采样内存。
fn checkpoint(hold: bool) {
    if !hold {
        return;
    }
    println!("READY");
    let _ = io::stdout().flush();
    let mut line = String::new();
    let _ = io::stdin().lock().read_line(&mut line);
}

fn dir_stats(root: &Path) -> Result<(usize, u64), String> {
    let mut count = 0usize;
    let mut bytes = 0u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let meta = match entry.metadata() {
                Ok(meta) => meta,
                Err(_) => continue,
            };
            if meta.is_dir() {
                stack.push(path);
            } else {
                count += 1;
                bytes += meta.len();
            }
        }
    }
    Ok((count, bytes))
}

fn list_files(root: &Path) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                let rel = path
                    .strip_prefix(root)
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_else(|_| path.to_string_lossy().to_string());
                out.push(rel);
            }
        }
    }
    out.sort();
    Ok(out)
}

// ---------- m7-params ----------

fn cmd_m7_params(args: &[String]) -> i32 {
    match run_m7_params(args) {
        Ok(json) => {
            println!("{}", json.to_json_string());
            0
        }
        Err(err) => {
            eprintln!("m7-params 失败：{err}");
            1
        }
    }
}

fn run_m7_params(args: &[String]) -> Result<Json, String> {
    let parsed = Args::parse(args, &["check", "recommended"])?;
    let params = if parsed.has("recommended") {
        PerfParams::recommended()
    } else {
        PerfParams::default()
    };
    if let Some(path) = parsed.str("check") {
        let value = read_json(Path::new(path))?;
        let loaded = PerfParams::from_json(&value);
        loaded.validate()?;
        return Ok(Json::object(vec![
            ("valid", Json::from(true)),
            ("params", loaded.to_json()),
        ]));
    }
    params.validate()?;
    Ok(params.to_json())
}

// ---------- bench-lore ----------

fn cmd_bench_lore(args: &[String]) -> i32 {
    match run_bench_lore(args) {
        Ok(json) => {
            println!("{}", json.to_json_string());
            0
        }
        Err(err) => {
            eprintln!("bench-lore 失败：{err}");
            1
        }
    }
}

fn synth_lore_book(book: usize, entries: usize) -> Result<world_lore::LoreBook, String> {
    let mut entry_values = Vec::with_capacity(entries);
    for e in 0..entries {
        let idx = book * entries + e;
        let kind = idx % 7;
        let content = match kind {
            0 => "长条目正文：潮水在码头下反复涌动。".repeat(200),
            1..=4 => "中等条目正文：港务局的人认得这条旧船。".repeat(20),
            _ => "短条目正文：林晚在码头等船。".repeat(6),
        };
        let mut keys = vec![format!("词条{idx}")];
        if idx % 10 == 0 {
            keys.push("码头".to_string());
        }
        let mut fields: Vec<(&str, Json)> = vec![
            ("id", Json::from(format!("e-{book}-{e}"))),
            (
                "keys",
                Json::Array(keys.iter().map(|k| Json::from(k.clone())).collect()),
            ),
            ("content", Json::from(content)),
            ("priority", ju((100 - (idx % 100)) as u64)),
        ];
        match kind {
            1 => fields.push((
                "recursion",
                Json::object(vec![("enabled", Json::from(true)), ("max_hops", ju(2))]),
            )),
            2 => fields.push((
                "timed",
                Json::object(vec![
                    ("sticky", ju(3)),
                    ("cooldown", ju(2)),
                    ("delay", ju(1)),
                ]),
            )),
            3 => fields.push(("inclusion_group", Json::from(format!("grp-{}", idx % 20)))),
            4 => fields.push(("probability", Json::from_f64(0.65).unwrap_or(Json::Null))),
            _ => {}
        }
        entry_values.push(Json::object(fields));
    }
    let book_json = Json::object(vec![
        ("schema_version", ju(1)),
        ("lore_id", Json::from(format!("bench-lore-{book}"))),
        ("scope", Json::from("world")),
        ("entries", Json::Array(entry_values)),
    ]);
    parse_lorebook(&book_json).map_err(|errors| errors.join("; "))
}

fn run_bench_lore(args: &[String]) -> Result<Json, String> {
    let parsed = Args::parse(
        args,
        &[
            "books",
            "entries",
            "queries",
            "seed",
            "scan-messages",
            "max-hops",
            "budget-chars",
            "hold-stdin",
        ],
    )?;
    let hold = parsed.has("hold-stdin");
    let books = parsed.usize_or("books", 4)?;
    let entries = parsed.usize_or("entries", 250)?;
    let queries = parsed.usize_or("queries", 20)?;
    let seed = parsed.str("seed").unwrap_or("m7-bench-seed").to_string();
    let scan_messages = parsed.usize_or("scan-messages", 6)?;
    let max_hops_u = parsed.usize_or("max-hops", 2)?;
    let budget_chars = parsed.usize_or("budget-chars", 4_000)?;
    let max_hops = u8::try_from(max_hops_u).map_err(|_| "--max-hops 过大".to_string())?;

    let build_start = Instant::now();
    let mut sources = Vec::with_capacity(books);
    let mut total_content_chars = 0usize;
    for b in 0..books {
        let book = synth_lore_book(b, entries)?;
        total_content_chars += book
            .entries
            .iter()
            .map(|e| e.content.chars().count())
            .sum::<usize>();
        sources.push(LoreSource {
            card_id: format!("card-bench-{b}"),
            book,
        });
    }
    let build_us = us(build_start.elapsed().as_micros());
    checkpoint(hold);

    let mut query_us = Vec::with_capacity(queries);
    let mut hits = Vec::with_capacity(queries);
    let mut used_chars = Vec::with_capacity(queries);
    let mut dropped = Vec::with_capacity(queries);
    let mut trace = Vec::with_capacity(queries);
    let total_entries = books * entries;
    for q in 0..queries {
        let idx = if entries == 0 { 0 } else { (q * 37) % entries };
        let text = format!(
            "玩家在码头闲逛，听人提起词条{}与旧船的事。最近几轮：林晚说潮水要涨了。",
            idx
        );
        let query = LoreQuery {
            scopes: vec![LoreScope::World],
            card_id: None,
            text,
            seed: seed.clone(),
            turn_id: format!("turn-{q}"),
            max_hops,
            budget_chars,
            scan_messages,
            case_sensitive: false,
            message_index: q as i64,
            state_terms: Vec::new(),
        };
        let start = Instant::now();
        let slice = query_lore(&sources, &query, None);
        query_us.push(us(start.elapsed().as_micros()));
        hits.push(slice.hits.len());
        used_chars.push(slice.used_chars);
        dropped.push(slice.dropped.len());
        trace.push(slice.trace.len());
    }
    Ok(Json::object(vec![
        ("books", ju(books as u64)),
        ("entries_per_book", ju(entries as u64)),
        ("entries_total", ju(total_entries as u64)),
        ("total_content_chars", ju(total_content_chars as u64)),
        ("budget_chars", ju(budget_chars as u64)),
        ("scan_messages", ju(scan_messages as u64)),
        ("max_hops", ju(u64::from(max_hops))),
        ("build_us", ju(build_us)),
        ("query", stats_json(&query_us)),
        (
            "hits",
            Json::Array(hits.into_iter().map(|v| ju(v as u64)).collect()),
        ),
        (
            "used_chars",
            Json::Array(used_chars.into_iter().map(|v| ju(v as u64)).collect()),
        ),
        (
            "dropped",
            Json::Array(dropped.into_iter().map(|v| ju(v as u64)).collect()),
        ),
        (
            "trace",
            Json::Array(trace.into_iter().map(|v| ju(v as u64)).collect()),
        ),
    ]))
}

// ---------- bench-sim ----------

fn cmd_bench_sim(args: &[String]) -> i32 {
    match run_bench_sim(args) {
        Ok(json) => {
            println!("{}", json.to_json_string());
            0
        }
        Err(err) => {
            eprintln!("bench-sim 失败：{err}");
            1
        }
    }
}

fn synth_npc_book(npcs: usize, tier: &str) -> Result<world_lore::LoreBook, String> {
    let mut entry_values = Vec::with_capacity(npcs);
    for i in 0..npcs {
        let name = format!("市民{i}");
        let npc = Json::object(vec![
            ("npc_id", Json::from(format!("npc-bench-{i}"))),
            ("name", Json::from(name.clone())),
            ("age", ju(20 + (i as u64 % 50))),
            ("occupation", Json::from("码头工人")),
            ("neuron_tier", Json::from(tier.to_string())),
            ("location", Json::from("harbor-dock")),
        ]);
        entry_values.push(Json::object(vec![
            ("id", Json::from(format!("npc-entry-{i}"))),
            ("keys", Json::Array(vec![Json::from(name)])),
            (
                "content",
                Json::from("码头上的普通市民，按时刻表在集市与码头之间往返。"),
            ),
            ("priority", ju(10)),
            ("npc", npc),
        ]));
    }
    let book_json = Json::object(vec![
        ("schema_version", ju(1)),
        ("lore_id", Json::from("bench-rich-npcs")),
        ("scope", Json::from("world")),
        ("entries", Json::Array(entry_values)),
    ]);
    parse_lorebook(&book_json).map_err(|errors| errors.join("; "))
}

fn run_bench_sim(args: &[String]) -> Result<Json, String> {
    let parsed = Args::parse(
        args,
        &["npcs", "ticks", "seed", "params", "tier", "hold-stdin"],
    )?;
    let hold = parsed.has("hold-stdin");
    let npcs = parsed.usize_or("npcs", 1_000)?;
    let ticks = parsed.usize_or("ticks", 10)?;
    let tier = parsed.str("tier").unwrap_or("simple").to_string();
    if !matches!(tier.as_str(), "simple" | "small" | "medium" | "large") {
        return Err(format!(
            "--tier 只接受 simple|small|medium|large，收到 {tier}"
        ));
    }
    let root = repo_root();
    let world_json = read_json(&root.join("spec/fixtures/sim/world.json"))?;
    let mut world = world_state_from_json(&world_json)?;
    if let Some(seed) = parsed.str("seed") {
        world.seed = seed.to_string();
    }
    let cfg = match parsed.str("params") {
        Some(path) => {
            let value = read_json(Path::new(path))?;
            let params = PerfParams::from_json(&value);
            params.validate()?;
            params.sim
        }
        None => SimConfig::default(),
    };
    let build_start = Instant::now();
    let book = synth_npc_book(npcs, &tier)?;
    let build_us = us(build_start.elapsed().as_micros());

    let mut sim = SimState::new(world.world_id.clone(), &cfg);
    let register_start = Instant::now();
    let outcome = register_lore_npcs(
        "card:m7-bench",
        &book.lore_id,
        &book.entries,
        &mut world,
        &mut sim.registry,
    )
    .map_err(|e| format!("NPC 导入失败：{e:?}"))?;
    let register_us = us(register_start.elapsed().as_micros());
    let registered = outcome.registered_entity_ids.len();
    checkpoint(hold);

    let mut tick_us = Vec::with_capacity(ticks);
    for _ in 0..ticks {
        let input = SimTickInput::idle();
        let start = Instant::now();
        sim_tick(&mut world, &mut sim, &cfg, &input)
            .map_err(|e| format!("sim_tick 失败：{e:?}"))?;
        tick_us.push(us(start.elapsed().as_micros()));
    }
    checkpoint(hold);

    Ok(Json::object(vec![
        ("npcs", ju(npcs as u64)),
        ("tier", Json::from(tier)),
        ("ticks", ju(ticks as u64)),
        ("build_us", ju(build_us)),
        ("register_us", ju(register_us)),
        ("registered", ju(registered as u64)),
        ("entities", ju(world.entities.len() as u64)),
        ("tick", stats_json(&tick_us)),
    ]))
}

/// 复用 world-core 的 `WorldState::from_json`；这里只把错误转成字符串。
fn world_state_from_json(value: &Json) -> Result<world_core::WorldState, String> {
    world_core::WorldState::from_json(value).map_err(|e| format!("world.json 非法：{e}"))
}

// ---------- bench-store ----------

fn cmd_bench_store(args: &[String]) -> i32 {
    match run_bench_store(args) {
        Ok(json) => {
            println!("{}", json.to_json_string());
            0
        }
        Err(err) => {
            eprintln!("bench-store 失败：{err}");
            1
        }
    }
}

fn call(engine: &mut Engine, method: &str, body: &str) -> Result<Json, String> {
    let req = parse_str(body).map_err(|e| format!("{method} 请求非法：{e:?}"))?;
    engine.call(method, &req).map_err(|e| {
        let code = match &e {
            FfiError::Validation(detail) => detail.code.clone(),
            other => other.error_code().to_string(),
        };
        format!("{method} 失败：{code}")
    })
}

fn call_code(engine: &mut Engine, method: &str, body: &str) -> String {
    match parse_str(body) {
        Err(_) => "BAD_REQUEST_JSON".to_string(),
        Ok(req) => match engine.call(method, &req) {
            Ok(_) => "ACCEPTED".to_string(),
            Err(FfiError::Validation(detail)) => detail.code,
            Err(other) => other.error_code().to_string(),
        },
    }
}

fn str_field<'a>(value: &'a Json, key: &str) -> Result<&'a str, String> {
    value
        .get(key)
        .and_then(Json::as_str)
        .ok_or_else(|| format!("响应缺少字符串字段 {key}"))
}

fn u64_field(value: &Json, key: &str) -> Result<u64, String> {
    value
        .get(key)
        .and_then(Json::as_u64)
        .ok_or_else(|| format!("响应缺少数字字段 {key}"))
}

fn array_len(value: &Json, key: &str) -> usize {
    value
        .get(key)
        .and_then(Json::as_array)
        .map(|a| a.len())
        .unwrap_or(0)
}

fn run_bench_store(args: &[String]) -> Result<Json, String> {
    let parsed = Args::parse(args, &["root", "turns", "variants", "hold-stdin"])?;
    let hold = parsed.has("hold-stdin");
    let turns = parsed.usize_or("turns", 50)?;
    let variants = parsed.usize_or("variants", 5)?;
    if variants == 0 {
        return Err("--variants 必须 >= 1".to_string());
    }
    let root = PathBuf::from(parsed.str("root").ok_or("缺少 --root")?);
    let restored_root = PathBuf::from(format!("{}-restored", root.display()));
    for dir in [&root, &restored_root] {
        if dir.exists() {
            fs::remove_dir_all(dir).map_err(|e| format!("清理 {} 失败：{e}", dir.display()))?;
        }
        fs::create_dir_all(dir).map_err(|e| format!("创建 {} 失败：{e}", dir.display()))?;
    }

    // 1) 导入最小角色卡 → 建会话。
    let card = r#"{"spec":"chara_card_v2","spec_version":"2.0","data":{"name":"M7基准角色","description":"基准用最小角色卡","first_mes":"你好，旅人。"}}"#;
    let import_body = Json::object(vec![(
        "content_base64",
        Json::from(world_card::encode_base64(card.as_bytes())),
    )])
    .to_json_string();
    let mut engine = Engine::open(&root).map_err(|e| format!("Engine::open 失败：{e:?}"))?;
    let start = Instant::now();
    let imported = call(&mut engine, "import_package", &import_body)?;
    let import_us = us(start.elapsed().as_micros());
    let card_id = imported
        .get("card")
        .and_then(|c| c.get("card_id"))
        .and_then(Json::as_str)
        .ok_or("import_package 未返回 card.card_id")?
        .to_string();

    let create_body = Json::object(vec![
        ("world_id", Json::from("w1")),
        ("title", Json::from("M7基准角色")),
        ("card_id", Json::from(card_id.clone())),
        ("card_kind", Json::from("character")),
        ("persona_id", Json::from("p1")),
    ])
    .to_json_string();
    let start = Instant::now();
    let created = call(&mut engine, "create_world", &create_body)?;
    let create_us = us(start.elapsed().as_micros());
    let epoch = u64_field(&created, "epoch")?;

    let begin_body = Json::object(vec![
        ("session_id", Json::from("w1")),
        ("epoch", ju(epoch)),
        ("player_input", Json::from("你好")),
    ])
    .to_json_string();
    let start = Instant::now();
    let draft = call(&mut engine, "begin_turn", &begin_body)?;
    let begin_us = us(start.elapsed().as_micros());
    let draft_id = str_field(&draft, "draft_id")?.to_string();

    // 2) 单草稿多候选：确认候选数受控、未提交前 rev 不变。
    let mut variant_us = Vec::with_capacity(variants);
    let mut variant_ids = Vec::with_capacity(variants);
    for i in 0..variants {
        let gen_body = Json::object(vec![
            ("session_id", Json::from("w1")),
            ("epoch", ju(epoch)),
            ("draft_id", Json::from(draft_id.clone())),
            ("raw_response", Json::from(format!("候选{i}：你好，旅人。"))),
        ])
        .to_json_string();
        let start = Instant::now();
        let generated = call(&mut engine, "generate_variant", &gen_body)?;
        variant_us.push(us(start.elapsed().as_micros()));
        variant_ids.push(str_field(&generated, "variant_id")?.to_string());
    }
    let (files_after_variants, bytes_after_variants) = dir_stats(&root)?;
    let variants_body = Json::object(vec![
        ("session_id", Json::from("w1")),
        ("draft_id", Json::from(draft_id.clone())),
    ])
    .to_json_string();
    let variants_resp = call(&mut engine, "list_variants", &variants_body)?;
    let variants_on_disk = array_len(&variants_resp, "variants");
    let opened_before = call(&mut engine, "open_world", r#"{"session_id":"w1"}"#)?;
    let rev_before_commit = u64_field(&opened_before, "rev")?;
    checkpoint(hold);

    // 3) 提交选中的候选。
    let commit_body = Json::object(vec![
        ("session_id", Json::from("w1")),
        ("epoch", ju(epoch)),
        ("draft_id", Json::from(draft_id.clone())),
        ("variant_id", Json::from(variant_ids[0].clone())),
    ])
    .to_json_string();
    let start = Instant::now();
    let committed = call(&mut engine, "commit_turn", &commit_body)?;
    let commit_us = us(start.elapsed().as_micros());
    let rev_after_commit = u64_field(&committed, "rev")?;

    // 4) 长历史：连续 turns 个完整回合（begin → generate → commit）。
    let mut turn_us = Vec::with_capacity(turns);
    for turn in 1..=turns {
        let start = Instant::now();
        let begin = Json::object(vec![
            ("session_id", Json::from("w1")),
            ("epoch", ju(epoch)),
            (
                "player_input",
                Json::from(format!("第{turn}回合：继续在码头等林晚。")),
            ),
        ])
        .to_json_string();
        let d = call(&mut engine, "begin_turn", &begin)?;
        let did = str_field(&d, "draft_id")?.to_string();
        let gen_body = Json::object(vec![
            ("session_id", Json::from("w1")),
            ("epoch", ju(epoch)),
            ("draft_id", Json::from(did.clone())),
            (
                "raw_response",
                Json::from(format!("第{turn}回合：风吹过码头，灯影摇晃。")),
            ),
        ])
        .to_json_string();
        let g = call(&mut engine, "generate_variant", &gen_body)?;
        let vid = str_field(&g, "variant_id")?.to_string();
        let commit = Json::object(vec![
            ("session_id", Json::from("w1")),
            ("epoch", ju(epoch)),
            ("draft_id", Json::from(did)),
            ("variant_id", Json::from(vid)),
        ])
        .to_json_string();
        call(&mut engine, "commit_turn", &commit)?;
        turn_us.push(us(start.elapsed().as_micros()));
    }
    let start = Instant::now();
    let msgs = call(&mut engine, "list_messages", r#"{"session_id":"w1"}"#)?;
    let list_messages_us = us(start.elapsed().as_micros());
    let message_count = array_len(&msgs, "messages");
    let (files_after_turns, bytes_after_turns) = dir_stats(&root)?;
    checkpoint(hold);

    // 5) 备份导出 / 恢复 / 失败路径。
    let start = Instant::now();
    let backup = call(&mut engine, "export_backup", "{}")?;
    let export_backup_us = us(start.elapsed().as_micros());
    let content = backup
        .get("content")
        .and_then(Json::as_str)
        .ok_or("export_backup 未返回 content")?
        .to_string();
    let contains_api_key = content.contains("api_key");
    let file_paths: Vec<String> = backup
        .get("backup")
        .and_then(|b| b.get("files"))
        .and_then(Json::as_array)
        .map(|files| {
            files
                .iter()
                .filter_map(|f| f.get("path").and_then(Json::as_str).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let backup_has_secret_file = file_paths.iter().any(|p| {
        let lower = p.to_ascii_lowercase();
        lower.contains("secret") || lower.contains("keychain")
    });

    let mut engine2 =
        Engine::open(&restored_root).map_err(|e| format!("Engine::open(restored) 失败：{e:?}"))?;
    let restore_body =
        Json::object(vec![("content", Json::from(content.clone()))]).to_json_string();
    let start = Instant::now();
    let restored_resp = call(&mut engine2, "import_backup", &restore_body)?;
    let import_backup_us = us(start.elapsed().as_micros());
    let restored_files = u64_field(&restored_resp, "files").unwrap_or(0);
    let sessions2 = call(&mut engine2, "list_sessions", "{}")?;
    let restored_sessions = array_len(&sessions2, "sessions");
    let cards2 = call(&mut engine2, "list_cards", "{}")?;
    let restored_cards = array_len(&cards2, "cards");
    let opened2 = call(&mut engine2, "open_world", r#"{"session_id":"w1"}"#)?;
    let restored_rev = u64_field(&opened2, "rev").unwrap_or(u64::MAX);
    let msgs2 = call(&mut engine2, "list_messages", r#"{"session_id":"w1"}"#)?;
    let restored_messages = array_len(&msgs2, "messages");

    let bad_format = call_code(
        &mut engine2,
        "import_backup",
        &Json::object(vec![(
            "content",
            Json::from(r#"{"format":"other","contains_keys":false,"files":[]}"#),
        )])
        .to_json_string(),
    );
    let has_keys = call_code(
        &mut engine2,
        "import_backup",
        &Json::object(vec![(
            "content",
            Json::from(r#"{"format":"weilan-backup-v1","contains_keys":true,"files":[]}"#),
        )])
        .to_json_string(),
    );
    let bad_path = call_code(
        &mut engine2,
        "import_backup",
        &Json::object(vec![(
            "content",
            Json::from(
                r#"{"format":"weilan-backup-v1","contains_keys":false,"files":[{"path":"../evil.db","data":""}]}"#,
            ),
        )])
        .to_json_string(),
    );
    let after_fail = call(&mut engine2, "open_world", r#"{"session_id":"w1"}"#)?;
    let rev_after_failures = u64_field(&after_fail, "rev").unwrap_or(u64::MAX);
    let msgs_after_fail = call(&mut engine2, "list_messages", r#"{"session_id":"w1"}"#)?;
    let messages_after_failures = array_len(&msgs_after_fail, "messages");

    // 6) 卸载卡级联清理回归。
    let remove_body = Json::object(vec![("card_id", Json::from(card_id.clone()))]).to_json_string();
    let start = Instant::now();
    let removed = call(&mut engine, "remove_card", &remove_body)?;
    let remove_card_us = us(start.elapsed().as_micros());
    let sessions_after = call(&mut engine, "list_sessions", "{}")?;
    let sessions_after_remove = array_len(&sessions_after, "sessions");
    let cards_after = call(&mut engine, "list_cards", "{}")?;
    let cards_after_remove = array_len(&cards_after, "cards");
    let remaining_files = list_files(&root)?;
    let leftover_save_dbs = remaining_files
        .iter()
        .filter(|p| p.starts_with("saves/") || (p.contains("save_") && p.ends_with(".db")))
        .count();
    // 还原目录（已恢复副本）保留供人工核对，体积计入读数。
    let (restored_files_on_disk, restored_bytes_on_disk) = dir_stats(&restored_root)?;

    Ok(Json::object(vec![
        ("turns", ju(turns as u64)),
        ("variants_per_draft", ju(variants as u64)),
        ("variants_on_disk", ju(variants_on_disk as u64)),
        ("import_us", ju(import_us)),
        ("create_us", ju(create_us)),
        ("begin_turn_us", ju(begin_us)),
        ("generate_variant", stats_json(&variant_us)),
        ("commit_us", ju(commit_us)),
        ("rev_before_commit", ju(rev_before_commit)),
        ("rev_after_commit", ju(rev_after_commit)),
        ("turn", stats_json(&turn_us)),
        ("list_messages_us", ju(list_messages_us)),
        ("message_count", ju(message_count as u64)),
        ("files_after_variants", ju(files_after_variants as u64)),
        ("bytes_after_variants", ju(bytes_after_variants)),
        ("files_after_turns", ju(files_after_turns as u64)),
        ("bytes_after_turns", ju(bytes_after_turns)),
        ("export_backup_us", ju(export_backup_us)),
        ("backup_chars", ju(content.chars().count() as u64)),
        ("backup_file_count", ju(file_paths.len() as u64)),
        ("contains_api_key", Json::from(contains_api_key)),
        ("backup_has_secret_file", Json::from(backup_has_secret_file)),
        ("import_backup_us", ju(import_backup_us)),
        ("restored_files", ju(restored_files)),
        ("restored_sessions", ju(restored_sessions as u64)),
        ("restored_cards", ju(restored_cards as u64)),
        ("restored_rev", ju(restored_rev)),
        ("restored_messages", ju(restored_messages as u64)),
        ("restored_files_on_disk", ju(restored_files_on_disk as u64)),
        ("restored_bytes_on_disk", ju(restored_bytes_on_disk)),
        ("fail_bad_format_code", Json::from(bad_format)),
        ("fail_contains_keys_code", Json::from(has_keys)),
        ("fail_path_traversal_code", Json::from(bad_path)),
        ("rev_after_failures", ju(rev_after_failures)),
        (
            "messages_after_failures",
            ju(messages_after_failures as u64),
        ),
        ("remove_card_us", ju(remove_card_us)),
        ("removed", removed),
        ("sessions_after_remove", ju(sessions_after_remove as u64)),
        ("cards_after_remove", ju(cards_after_remove as u64)),
        (
            "leftover_files_after_remove",
            ju(remaining_files.len() as u64),
        ),
        ("leftover_save_dbs", ju(leftover_save_dbs as u64)),
        (
            "remaining_files_after_remove",
            Json::Array(
                remaining_files
                    .iter()
                    .map(|p| Json::from(p.clone()))
                    .collect(),
            ),
        ),
    ]))
}
// ---------- bench-recall（M7-PERF-11 ⑤ 带标注合成召回集） ----------

fn cmd_bench_recall(args: &[String]) -> i32 {
    match run_bench_recall(args) {
        Ok(json) => {
            println!("{}", json.to_json_string());
            0
        }
        Err(err) => {
            eprintln!("bench-recall 失败：{err}");
            1
        }
    }
}

/// 带标注合成召回集：每条查询的标注答案就是它点名的 `词条{flat}` 所属条目 `e-{book}-{e}`；
/// 其余条目（含 idx%10==0 共享「码头」关键词的条目、递归/时效/概率条目）都是干扰项。
fn run_bench_recall(args: &[String]) -> Result<Json, String> {
    let parsed = Args::parse(
        args,
        &[
            "books",
            "entries",
            "queries",
            "seed",
            "scan-messages",
            "max-hops",
            "budget-chars",
            "no-noise",
            "hold-stdin",
        ],
    )?;
    let hold = parsed.has("hold-stdin");
    let noise = !parsed.has("no-noise");
    let books = parsed.usize_or("books", 4)?;
    let entries = parsed.usize_or("entries", 250)?;
    let queries = parsed.usize_or("queries", 100)?;
    if books == 0 || entries == 0 {
        return Err("--books 与 --entries 必须 >= 1".to_string());
    }
    if queries == 0 {
        return Err("--queries 必须 >= 1".to_string());
    }
    let seed = parsed.str("seed").unwrap_or("m7-recall-seed").to_string();
    let scan_messages = parsed.usize_or("scan-messages", 6)?;
    let max_hops_u = parsed.usize_or("max-hops", 2)?;
    let budget_chars = parsed.usize_or("budget-chars", 4_000)?;
    let max_hops = u8::try_from(max_hops_u).map_err(|_| "--max-hops 过大".to_string())?;

    let build_start = Instant::now();
    let mut sources = Vec::with_capacity(books);
    for b in 0..books {
        let book = synth_lore_book(b, entries)?;
        sources.push(LoreSource {
            card_id: format!("card-recall-{b}"),
            book,
        });
    }
    let build_us = us(build_start.elapsed().as_micros());
    checkpoint(hold);

    let flat_total = books * entries;
    let mut query_us = Vec::with_capacity(queries);
    let mut matched = 0usize;
    let mut total_hits = 0usize;
    let mut expected_hits = 0usize;
    let mut dropped_total = 0usize;
    let mut miss_sample: Vec<String> = Vec::new();
    for q in 0..queries {
        let flat = (q * 37) % flat_total;
        let book = flat / entries;
        let e = flat % entries;
        let expected = format!("e-{book}-{e}");
        let text = if noise {
            format!("玩家在码头闲逛，听人提起词条{flat}与旧船的事。最近几轮：林晚说潮水要涨了。")
        } else {
            format!("玩家听人提起词条{flat}与旧船的事。最近几轮：林晚说潮水要涨了。")
        };
        let query = LoreQuery {
            scopes: vec![LoreScope::World],
            card_id: None,
            text,
            seed: seed.clone(),
            turn_id: format!("recall-{q}"),
            max_hops,
            budget_chars,
            scan_messages,
            case_sensitive: false,
            message_index: q as i64,
            state_terms: Vec::new(),
        };
        let start = Instant::now();
        let slice = query_lore(&sources, &query, None);
        query_us.push(us(start.elapsed().as_micros()));
        let hit_expected = slice.hits.iter().filter(|h| h.entry_id == expected).count();
        total_hits += slice.hits.len();
        dropped_total += slice.dropped.len();
        expected_hits += hit_expected;
        if hit_expected > 0 {
            matched += 1;
        } else if miss_sample.len() < 10 {
            miss_sample.push(format!("{expected}@q{q}"));
        }
    }
    let recall = matched as f64 / queries as f64;
    let precision = if total_hits == 0 {
        0.0
    } else {
        expected_hits as f64 / total_hits as f64
    };
    let avg_hits = total_hits as f64 / queries as f64;
    let mut fields = vec![
        ("books", ju(books as u64)),
        ("entries_per_book", ju(entries as u64)),
        ("entries_total", ju(flat_total as u64)),
        ("labeled_queries", ju(queries as u64)),
        ("noise_key", Json::from(noise)),
        ("budget_chars", ju(budget_chars as u64)),
        ("scan_messages", ju(scan_messages as u64)),
        ("max_hops", ju(u64::from(max_hops))),
        ("build_us", ju(build_us)),
        ("query", stats_json(&query_us)),
        ("matched", ju(matched as u64)),
        ("misses", ju((queries - matched) as u64)),
        ("total_hits", ju(total_hits as u64)),
        ("dropped_total", ju(dropped_total as u64)),
        ("expected_hits", ju(expected_hits as u64)),
    ];
    if let Some(v) = Json::from_f64(recall) {
        fields.push(("recall", v));
    }
    if let Some(v) = Json::from_f64(precision) {
        fields.push(("precision", v));
    }
    if let Some(v) = Json::from_f64(avg_hits) {
        fields.push(("avg_hits", v));
    }
    fields.push((
        "miss_sample",
        Json::Array(miss_sample.into_iter().map(Json::from).collect()),
    ));
    Ok(Json::object(fields))
}

// ---------- bench-scale（M7-PERF-12 10 万 NPC 落库 + 10 万回合提交） ----------

fn cmd_bench_scale(args: &[String]) -> i32 {
    match run_bench_scale(args) {
        Ok(json) => {
            println!("{}", json.to_json_string());
            0
        }
        Err(err) => {
            eprintln!("bench-scale 失败：{err}");
            1
        }
    }
}

fn file_bytes(path: &Path) -> u64 {
    fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

/// Windows 上目录刚被 SQLite 边车文件释放时偶发 `ERROR_DIR_NOT_EMPTY`，这里退避重试几次。
fn remove_dir_all_retry(dir: &Path) -> Result<(), String> {
    for attempt in 0..5 {
        match fs::remove_dir_all(dir) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) if attempt == 4 => {
                return Err(format!("清理 {} 失败：{e}", dir.display()));
            }
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(200)),
        }
    }
    Ok(())
}

/// 规模落库合成工作负载（独立 `--root` 目录，测完可整目录删除）：
/// 1) NPC 档：把 `--npcs` 个合成 NPC 经 `register_lore_npcs` 写入会话世界态并 `SaveStore::save_state` 落库，
///    再量存档体积、冷打开/恢复耗时、存储层实体查找与 FFI `get_entity_profile` / `open_world` 查询耗时；
/// 2) 回合档：把 `--turns` 个合成回合按 `world_patch::commit_turn` 的同一批表写入（event_log + 2 条 chat_messages +
///    world_state rev/tick 推进；`world_state.events` 不在状态内累积——生产 `commit_turn` 会无上限 push，
///    其增长见输出 `ffi_probe`），再量存档体积、冷打开/恢复、`list_messages` 与 `get_message` 延迟；
/// 3) `ffi_probe`：用真实 FFI `begin_turn → generate_variant → commit_turn` 跑 `--ffi-probe-turns`（默认 50）回合，
///    记录每回合耗时与 `world_state.state_json` 首末字节数，作为「生产链路为何不能直接跑 10 万回合」的读数。
fn run_bench_scale(args: &[String]) -> Result<Json, String> {
    let parsed = Args::parse(
        args,
        &[
            "root",
            "npcs",
            "turns",
            "tier",
            "queries",
            "ffi-queries",
            "seed",
            "ffi-probe-turns",
            "hold-stdin",
        ],
    )?;
    let hold = parsed.has("hold-stdin");
    let root = PathBuf::from(parsed.str("root").ok_or("缺少 --root")?);
    remove_dir_all_retry(&root)?;
    fs::create_dir_all(&root).map_err(|e| format!("创建 {} 失败：{e}", root.display()))?;
    let npcs = parsed.usize_or("npcs", 100_000)?;
    let turns = parsed.usize_or("turns", 100_000)?;
    if npcs == 0 || turns == 0 {
        return Err("--npcs 与 --turns 必须 >= 1".to_string());
    }
    let queries = parsed.usize_or("queries", 20)?.max(1);
    // FFI get_entity_profile 每次都会整读并解析 world_state（见输出口径），大 NPC 档单次很慢，默认只抽 5 次。
    let ffi_queries = parsed.usize_or("ffi-queries", 5)?.max(1);
    let ffi_probe_turns = parsed.usize_or("ffi-probe-turns", 50)?;
    let tier = parsed.str("tier").unwrap_or("simple").to_string();
    if !matches!(tier.as_str(), "simple" | "small" | "medium" | "large") {
        return Err(format!(
            "--tier 只接受 simple|small|medium|large，收到 {tier}"
        ));
    }
    let seed = parsed.str("seed").unwrap_or("m7-scale-seed").to_string();

    // 0) 建库：content.db + 最小角色卡 + 两个规模会话（NPC 档 / 回合档）。
    let card = r#"{"spec":"chara_card_v2","spec_version":"2.0","data":{"name":"M7规模角色","description":"规模基准用最小角色卡","first_mes":"你好，旅人。"}}"#;
    let import_body = Json::object(vec![(
        "content_base64",
        Json::from(world_card::encode_base64(card.as_bytes())),
    )])
    .to_json_string();
    let mut engine = Engine::open(&root).map_err(|e| format!("Engine::open 失败：{e:?}"))?;
    let imported = call(&mut engine, "import_package", &import_body)?;
    let card_id = imported
        .get("card")
        .and_then(|c| c.get("card_id"))
        .and_then(Json::as_str)
        .ok_or("import_package 未返回 card.card_id")?
        .to_string();
    let create_session = |world_id: &str, title: &str| -> Json {
        Json::object(vec![
            ("world_id", Json::from(world_id)),
            ("session_id", Json::from(world_id)),
            ("title", Json::from(title)),
            ("card_id", Json::from(card_id.clone())),
            ("card_kind", Json::from("character")),
            ("persona_id", Json::from("p1")),
            ("seed", Json::from(seed.clone())),
        ])
    };
    let created_npc = call(
        &mut engine,
        "create_world",
        &create_session("scale-npc", "M7规模NPC").to_json_string(),
    )?;
    let npc_save_id = str_field(&created_npc, "save_id")?.to_string();
    let created_turn = call(
        &mut engine,
        "create_world",
        &create_session("scale-turns", "M7规模回合").to_json_string(),
    )?;
    let turn_save_id = str_field(&created_turn, "save_id")?.to_string();
    let content_db_bytes = file_bytes(&root.join("content.db"));
    drop(engine);

    // 1) NPC 档：合成 NPC 书 → 注册进世界态 → 落库。
    let mut save =
        SaveStore::open(&root, &npc_save_id).map_err(|e| format!("打开 NPC 存档失败：{e:?}"))?;
    let rec = save
        .load_state()
        .map_err(|e| format!("读取 NPC 初始状态失败：{e:?}"))?
        .ok_or("NPC 会话没有初始状态")?;
    let mut world = rec.state;
    let cfg = SimConfig::default();
    let mut sim = SimState::new(world.world_id.clone(), &cfg);
    let build_start = Instant::now();
    let book = synth_npc_book(npcs, &tier)?;
    let npc_build_us = us(build_start.elapsed().as_micros());
    let register_start = Instant::now();
    let outcome = register_lore_npcs(
        "card:m7-bench",
        &book.lore_id,
        &book.entries,
        &mut world,
        &mut sim.registry,
    )
    .map_err(|e| format!("NPC 导入失败：{e:?}"))?;
    let npc_register_us = us(register_start.elapsed().as_micros());
    let registered = outcome.registered_entity_ids.len();
    let npc_ids = outcome.registered_entity_ids.clone();
    if npc_ids.is_empty() {
        return Err("register_lore_npcs 未注册任何 NPC 实体".to_string());
    }
    let npc_entities = world.entities.len();
    let state_json_bytes = world.to_json().to_json_string().len();
    let save_start = Instant::now();
    save.save_state(&world)
        .map_err(|e| format!("NPC 世界态落库失败：{e:?}"))?;
    let npc_save_us = us(save_start.elapsed().as_micros());
    let npc_db_path = save.path().to_path_buf();
    let npc_db_bytes = file_bytes(&npc_db_path);
    checkpoint(hold);
    drop(save);
    drop(world);

    // 1b) 冷恢复 + 查询延迟：存储层（SaveStore 重开/load_state/实体查找）。
    let open_start = Instant::now();
    let npc_store =
        SaveStore::open(&root, &npc_save_id).map_err(|e| format!("重开 NPC 存档失败：{e:?}"))?;
    let npc_open_us = us(open_start.elapsed().as_micros());
    let restore_start = Instant::now();
    let loaded = npc_store
        .load_state()
        .map_err(|e| format!("恢复 NPC 状态失败：{e:?}"))?
        .ok_or("恢复后 NPC 状态为空")?;
    let npc_restore_us = us(restore_start.elapsed().as_micros());
    let mut npc_lookup_us = Vec::with_capacity(queries);
    for q in 0..queries {
        let id = npc_ids[(q * 4999) % npc_ids.len()].clone();
        let start = Instant::now();
        let exists = loaded.state.entities.contains_key(&id);
        npc_lookup_us.push(us(start.elapsed().as_micros()));
        if !exists {
            return Err(format!("规模 NPC 档缺少实体 {id}"));
        }
    }
    drop(loaded);
    drop(npc_store);

    // 2) 回合档：按 commit_turn 的同一批表写入 turns 个合成回合（存储层，状态内不累积事件）。
    let mut save =
        SaveStore::open(&root, &turn_save_id).map_err(|e| format!("打开回合存档失败：{e:?}"))?;
    let rec = save
        .load_state()
        .map_err(|e| format!("读取回合初始状态失败：{e:?}"))?
        .ok_or("回合会话没有初始状态")?;
    let mut state = rec.state;
    let turn_session = "scale-turns".to_string();
    let mut turn_us = Vec::with_capacity(turns);
    for _ in 0..turns {
        let start = Instant::now();
        let now = now_iso8601();
        let tx = save
            .begin()
            .map_err(|e| format!("回合开启事务失败：{e:?}"))?;
        let turn_seq = tx
            .next_counter("turn_seq")
            .map_err(|e| format!("回合计数失败：{e:?}"))?;
        let turn_id = format!("turn-{turn_seq:06}");
        let player_id = format!(
            "msg-{:06}",
            tx.next_counter("msg_seq")
                .map_err(|e| format!("消息计数失败：{e:?}"))?
        );
        let assistant_id = format!(
            "msg-{:06}",
            tx.next_counter("msg_seq")
                .map_err(|e| format!("消息计数失败：{e:?}"))?
        );
        let player_text = format!("第{turn_seq}回合：继续在码头等林晚。");
        let assistant_text = format!("第{turn_seq}回合：风吹过码头，灯影摇晃。");
        state.rev = state.rev.saturating_add(1);
        state.tick = state.tick.saturating_add(1);
        state.counters.insert("turn".to_string(), state.rev as i64);
        let event = Json::object(vec![
            ("event_id", Json::from(format!("evt-{turn_id}"))),
            ("world_id", Json::from(state.world_id.clone())),
            ("rev", ju(state.rev)),
            ("kind", Json::from("commit_turn")),
            ("session_id", Json::from(turn_session.clone())),
            ("turn_id", Json::from(turn_id.clone())),
            (
                "message_ids",
                Json::Array(vec![
                    Json::from(player_id.clone()),
                    Json::from(assistant_id.clone()),
                ]),
            ),
            ("effects", Json::Array(vec![])),
            ("created_at", Json::from(now.clone())),
        ]);
        tx.save_state(&state)
            .map_err(|e| format!("回合状态落库失败：{e:?}"))?;
        tx.append_event(&event, &now)
            .map_err(|e| format!("回合事件落库失败：{e:?}"))?;
        for (message_id, role, text) in [
            (player_id.clone(), MessageRole::User, player_text.clone()),
            (
                assistant_id.clone(),
                MessageRole::Assistant,
                assistant_text.clone(),
            ),
        ] {
            tx.insert_message(&ChatMessage {
                message_id,
                session_id: turn_session.clone(),
                role,
                speaker_id: None,
                text: text.clone(),
                raw_text: text,
                included_in_context: true,
                turn_id: Some(turn_id.clone()),
                variant_id: None,
                created_at: now.clone(),
            })
            .map_err(|e| format!("回合消息落库失败：{e:?}"))?;
        }
        tx.set_counter("committed_messages", turn_seq.saturating_mul(2))
            .map_err(|e| format!("回合计数落库失败：{e:?}"))?;
        tx.commit().map_err(|e| format!("回合提交失败：{e:?}"))?;
        turn_us.push(us(start.elapsed().as_micros()));
    }
    let turn_db_path = save.path().to_path_buf();
    let turn_db_bytes = file_bytes(&turn_db_path);
    checkpoint(hold);
    drop(save);
    let (dir_files, dir_bytes) = dir_stats(&root)?;

    // 2b) 长历史冷恢复 + 查询延迟：存储层。
    let open_start = Instant::now();
    let turn_store =
        SaveStore::open(&root, &turn_save_id).map_err(|e| format!("重开回合存档失败：{e:?}"))?;
    let turn_open_us = us(open_start.elapsed().as_micros());
    let restore_start = Instant::now();
    let loaded = turn_store
        .load_state()
        .map_err(|e| format!("恢复回合状态失败：{e:?}"))?
        .ok_or("恢复后回合状态为空")?;
    let turn_restore_us = us(restore_start.elapsed().as_micros());
    let list_start = Instant::now();
    let messages = turn_store
        .list_messages(&turn_session)
        .map_err(|e| format!("读取回合消息失败：{e:?}"))?;
    let turn_list_messages_us = us(list_start.elapsed().as_micros());
    let turn_message_count = messages.len();
    drop(messages);
    drop(loaded);
    let mut turn_get_message_us = Vec::with_capacity(queries);
    let total_messages = turns.saturating_mul(2).max(1);
    for q in 0..queries {
        let n = (q * 4999) % total_messages + 1;
        let id = format!("msg-{n:06}");
        let start = Instant::now();
        let found = turn_store
            .get_message(&id)
            .map_err(|e| format!("按 id 读消息失败：{e:?}"))?;
        turn_get_message_us.push(us(start.elapsed().as_micros()));
        if found.is_none() {
            return Err(format!("回合档缺少消息 {id}"));
        }
    }
    drop(turn_store);

    // 3) 恢复真实 FFI 引擎：open_world / get_entity_profile / list_messages 走 App 同一路径。
    let engine_start = Instant::now();
    let mut engine = Engine::open(&root).map_err(|e| format!("重开 Engine 失败：{e:?}"))?;
    let engine_open_us = us(engine_start.elapsed().as_micros());
    let open_world_start = Instant::now();
    let opened_npc = call(&mut engine, "open_world", r#"{"session_id":"scale-npc"}"#)?;
    let npc_open_world_us = us(open_world_start.elapsed().as_micros());
    let npc_open_world_entities = opened_npc
        .get("world")
        .and_then(|w| w.get("entities"))
        .and_then(Json::as_object)
        .map(|m| m.len())
        .unwrap_or(0);
    drop(opened_npc);
    let mut npc_ffi_lookup_us = Vec::with_capacity(ffi_queries);
    for q in 0..ffi_queries {
        let lookup_id = npc_ids[(q * 4999) % npc_ids.len()].clone();
        let body = Json::object(vec![
            ("session_id", Json::from("scale-npc")),
            ("entity_id", Json::from(lookup_id.clone())),
        ])
        .to_json_string();
        let start = Instant::now();
        let profile = call(&mut engine, "get_entity_profile", &body)?;
        npc_ffi_lookup_us.push(us(start.elapsed().as_micros()));
        if profile.as_object().map(|o| o.is_empty()).unwrap_or(true) {
            return Err(format!("get_entity_profile 返回空档案（{lookup_id}）"));
        }
    }
    checkpoint(hold);
    let turn_open_world_start = Instant::now();
    let opened_turn = call(&mut engine, "open_world", r#"{"session_id":"scale-turns"}"#)?;
    let turn_open_world_us = us(turn_open_world_start.elapsed().as_micros());
    drop(opened_turn);
    let ffi_list_start = Instant::now();
    let ffi_messages = call(
        &mut engine,
        "list_messages",
        r#"{"session_id":"scale-turns"}"#,
    )?;
    let turn_ffi_list_messages_us = us(ffi_list_start.elapsed().as_micros());
    let turn_ffi_message_count = array_len(&ffi_messages, "messages");
    drop(ffi_messages);

    // 4) FFI 探针：真实 commit_turn 链路的每回合耗时与 state_json 增长（仅小回合数）。
    let ffi_probe = if ffi_probe_turns == 0 {
        Json::Null
    } else {
        let created_ffi = call(
            &mut engine,
            "create_world",
            &create_session("scale-ffi", "M7规模FFI探针").to_json_string(),
        )?;
        let ffi_save_id = str_field(&created_ffi, "save_id")?.to_string();
        let epoch = u64_field(&created_ffi, "epoch")?;
        let mut ffi_turn_us = Vec::with_capacity(ffi_probe_turns);
        let mut state_bytes_first = 0usize;
        let mut state_bytes_last = 0usize;
        for t in 1..=ffi_probe_turns {
            let start = Instant::now();
            let begin_body = Json::object(vec![
                ("session_id", Json::from("scale-ffi")),
                ("epoch", ju(epoch)),
                (
                    "player_input",
                    Json::from(format!("探针第{t}回合：码头等船。")),
                ),
            ])
            .to_json_string();
            let draft = call(&mut engine, "begin_turn", &begin_body)?;
            let draft_id = str_field(&draft, "draft_id")?.to_string();
            let gen_body = Json::object(vec![
                ("session_id", Json::from("scale-ffi")),
                ("epoch", ju(epoch)),
                ("draft_id", Json::from(draft_id.clone())),
                (
                    "raw_response",
                    Json::from(format!("探针第{t}回合：潮水拍岸。")),
                ),
            ])
            .to_json_string();
            let generated = call(&mut engine, "generate_variant", &gen_body)?;
            let variant_id = str_field(&generated, "variant_id")?.to_string();
            let commit_body = Json::object(vec![
                ("session_id", Json::from("scale-ffi")),
                ("epoch", ju(epoch)),
                ("draft_id", Json::from(draft_id)),
                ("variant_id", Json::from(variant_id)),
            ])
            .to_json_string();
            call(&mut engine, "commit_turn", &commit_body)?;
            ffi_turn_us.push(us(start.elapsed().as_micros()));
            if t == 1 || t == ffi_probe_turns {
                let store = SaveStore::open(&root, &ffi_save_id)
                    .map_err(|e| format!("打开探针存档失败：{e:?}"))?;
                let bytes = store
                    .load_state()
                    .map_err(|e| format!("读取探针状态失败：{e:?}"))?
                    .map(|r| r.state.to_json().to_json_string().len())
                    .unwrap_or(0);
                if t == 1 {
                    state_bytes_first = bytes;
                } else {
                    state_bytes_last = bytes;
                }
            }
        }
        Json::object(vec![
            ("turns", ju(ffi_probe_turns as u64)),
            ("turn", stats_json(&ffi_turn_us)),
            ("state_json_bytes_after_first", ju(state_bytes_first as u64)),
            ("state_json_bytes_after_last", ju(state_bytes_last as u64)),
            (
                "note",
                Json::from(
                    "真实 FFI commit_turn 每回合把事件 push 进 world_state.events（无上限），state_json 随回合增长且每回合整块重写；10 万回合是 O(n²) 写放大，故 10 万回合读数取自存储层合成负载。",
                ),
            ),
        ])
    };
    drop(engine);

    Ok(Json::object(vec![
        ("npcs", ju(npcs as u64)),
        ("tier", Json::from(tier)),
        ("registered", ju(registered as u64)),
        ("npc_entities", ju(npc_entities as u64)),
        ("npc_state_json_bytes", ju(state_json_bytes as u64)),
        ("npc_build_us", ju(npc_build_us)),
        ("npc_register_us", ju(npc_register_us)),
        ("npc_save_us", ju(npc_save_us)),
        ("npc_db_bytes", ju(npc_db_bytes)),
        ("npc_open_us", ju(npc_open_us)),
        ("npc_restore_us", ju(npc_restore_us)),
        ("npc_lookup", stats_json(&npc_lookup_us)),
        ("content_db_bytes", ju(content_db_bytes)),
        ("engine_open_us", ju(engine_open_us)),
        ("npc_open_world_us", ju(npc_open_world_us)),
        (
            "npc_open_world_entities",
            ju(npc_open_world_entities as u64),
        ),
        ("npc_ffi_profile_lookup", stats_json(&npc_ffi_lookup_us)),
        ("turns", ju(turns as u64)),
        ("turn", stats_json(&turn_us)),
        ("state_events_trimmed_in_state", Json::from(true)),
        ("turn_db_bytes", ju(turn_db_bytes)),
        ("dir_files", ju(dir_files as u64)),
        ("dir_bytes", ju(dir_bytes)),
        ("turn_open_us", ju(turn_open_us)),
        ("turn_restore_us", ju(turn_restore_us)),
        ("turn_list_messages_us", ju(turn_list_messages_us)),
        ("turn_message_count", ju(turn_message_count as u64)),
        ("turn_get_message", stats_json(&turn_get_message_us)),
        ("turn_open_world_us", ju(turn_open_world_us)),
        ("turn_ffi_list_messages_us", ju(turn_ffi_list_messages_us)),
        ("turn_ffi_message_count", ju(turn_ffi_message_count as u64)),
        ("ffi_probe", ffi_probe),
    ]))
}
// ---------- llm-drill ----------

fn cmd_llm_drill(args: &[String]) -> i32 {
    match run_llm_drill(args) {
        Ok(json) => {
            println!("{}", json.to_json_string());
            0
        }
        Err(err) => {
            eprintln!("llm-drill 失败：{err}");
            1
        }
    }
}

/// 用真实 `OpenAiCompatibleBackend` + `StdHttpTransport` 向指定 `--api-base` 发一次请求。
/// 只接受回环 `http://127.0.0.1` 用途的演练（不读真实密钥；`https://` 会被内核按现状拒绝）。
fn run_llm_drill(args: &[String]) -> Result<Json, String> {
    use world_narrate::llm::{
        LlmBackend, LlmOptions, LlmRequest, MemorySecretResolver, OpenAiCompatibleBackend,
    };
    use world_narrate::transport::{CancelFlag, StdHttpTransport};

    let parsed = Args::parse(
        args,
        &[
            "api-base",
            "model",
            "timeout-seconds",
            "retry-count",
            "stream",
            "cancel-after-ms",
        ],
    )?;
    let api_base = parsed.str("api-base").ok_or("缺少 --api-base")?.to_string();
    let model = parsed.str("model").unwrap_or("mock-narrator").to_string();
    let timeout_seconds = parsed.usize_or("timeout-seconds", 5)? as u64;
    let retry_count = parsed.usize_or("retry-count", 0)? as u64;
    let cancel_after_ms = parsed.usize_or("cancel-after-ms", 0)?;
    let stream = parsed.has("stream");

    let options = LlmOptions {
        api_base,
        model,
        secret_ref: Some("env:M7_DRILL_KEY".to_string()),
        timeout_seconds,
        retry_count,
        stream,
        ..LlmOptions::default()
    };

    let resolver = MemorySecretResolver::new().with("env:M7_DRILL_KEY", "sk-drill-local-only");
    let backend = OpenAiCompatibleBackend::new(
        StdHttpTransport {
            poll_interval_ms: 10,
        },
        resolver,
    );
    let cancel = CancelFlag::new();
    if cancel_after_ms > 0 {
        let flag = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(cancel_after_ms as u64));
            flag.cancel();
        });
    }
    let request = LlmRequest {
        messages: vec![
            ("system".to_string(), "你是叙事者。".to_string()),
            ("user".to_string(), "潮汐是不是要涨了？".to_string()),
        ],
        options,
        cancel,
    };
    let start = Instant::now();
    let outcome = if stream {
        let mut chunks = 0usize;
        backend
            .generate_streaming(&request, &mut |_| chunks += 1)
            .map(|resp| (resp, chunks))
    } else {
        backend.generate(&request).map(|resp| (resp, 0))
    };
    let elapsed_us = us(start.elapsed().as_micros());
    match outcome {
        Ok((resp, chunks)) => Ok(Json::object(vec![
            ("ok", Json::from(true)),
            ("code", Json::from("OK")),
            ("elapsed_us", ju(elapsed_us)),
            ("text_chars", ju(resp.text.chars().count() as u64)),
            ("streamed", Json::from(resp.streamed)),
            ("delta_count", ju(resp.delta_count as u64)),
            ("chunks", ju(chunks as u64)),
        ])),
        Err(err) => Ok(Json::object(vec![
            ("ok", Json::from(false)),
            ("code", Json::from(err.code().to_string())),
            ("elapsed_us", ju(elapsed_us)),
            ("cancelled", Json::from(err.code() == "LLM_CANCELLED")),
        ])),
    }
}

// ---------- M3.1 无头百年推演 / 神经元 LOD 压测 ----------

fn cmd_headless_century(args: &[String]) -> i32 {
    let parsed = match Args::parse(args, &["seed", "years", "lat", "altitude", "population"]) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("headless-century 参数错误：{e}");
            return 2;
        }
    };
    let seed = parsed.str("seed").unwrap_or("weilan-century");
    let years = match parsed.usize_or("years", 100) {
        Ok(v) => v as u32,
        Err(e) => {
            eprintln!("{e}");
            return 2;
        }
    };
    let lat = parsed
        .str("lat")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(300);
    let altitude = parsed
        .str("altitude")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(50);
    let population = parsed
        .str("population")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(1200);
    let cfg = world_sim::WorldLoopConfig {
        lat_deg_x10: lat,
        altitude_m: altitude,
        initial_population: population,
        ..world_sim::WorldLoopConfig::default()
    };
    let started = Instant::now();
    let (state, days) = world_sim::run_world_loop(seed, &cfg, years);
    let elapsed_ms = started.elapsed().as_millis();
    let mut summary = world_sim::summarize_loop(seed, years, &cfg, &state);
    if let Json::Object(obj) = &mut summary {
        obj.insert("days_expected".to_string(), ju(days));
    }
    println!("{}", summary.to_json_string());
    eprintln!("headless-century elapsed_ms={elapsed_ms} days={days}");
    0
}

fn cmd_bench_neuron(args: &[String]) -> i32 {
    let parsed = match Args::parse(args, &["n", "rounds", "active-limit"]) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("bench-neuron 参数错误：{e}");
            return 2;
        }
    };
    let n = match parsed.usize_or("n", 100_000) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("{e}");
            return 2;
        }
    };
    let rounds = match parsed.usize_or("rounds", 12) {
        Ok(v) => v.max(1),
        Err(e) => {
            eprintln!("{e}");
            return 2;
        }
    };
    let mut policy = world_sim::LodPolicy::default();
    if let Ok(limit) = parsed.usize_or("active-limit", policy.max_active_npcs) {
        if limit > 0 {
            policy.max_active_npcs = limit;
        }
    }
    let cands: Vec<world_sim::NpcCandidate> = (0..n)
        .map(|i| world_sim::NpcCandidate {
            entity_id: format!("npc:{i:06}"),
            location: format!("loc{}", i % 97),
            distance_hops: (i % 9) as u8,
            salience_milli: (i as i64 % 1000) - 500,
            is_core: i % 10_000 == 0,
        })
        .collect();
    let mut samples = Vec::new();
    let mut active_count = 0usize;
    let mut memory_len = 0usize;
    let mut fingerprint = String::new();
    for round in 0..rounds {
        let mut memory = world_sim::WorkingMemory::new(policy.working_memory_slots);
        let mut emotion = world_sim::EmotionField::new(policy.max_emotion_cells);
        let graph = world_sim::RelationshipGraph::new(policy.max_graph_edges);
        let started = Instant::now();
        let hint = world_sim::neuron_tick_hint(
            "bench-neuron",
            &policy,
            &cands,
            Some("loc3"),
            &mut memory,
            &graph,
            &mut emotion,
            round as u64 + 1,
            &[("npc:000001", 500)],
        );
        samples.push(us(started.elapsed().as_micros()));
        active_count = hint.active_ids.len();
        memory_len = memory.len();
        fingerprint = format!(
            "{}|{}",
            hint.active_ids.first().cloned().unwrap_or_default(),
            hint.focus_order.len()
        );
    }
    let out = Json::object(vec![
        ("n", ju(n as u64)),
        ("rounds", ju(rounds as u64)),
        ("active_limit", ju(policy.max_active_npcs as u64)),
        ("active_count", ju(active_count as u64)),
        ("working_memory_len", ju(memory_len as u64)),
        ("lod_radius", ju(u64::from(policy.lod_radius))),
        ("fingerprint", Json::from(fingerprint)),
        ("stats", stats_json(&samples)),
    ]);
    println!("{}", out.to_json_string());
    0
}

/// `bench-body`：体感小核（8 组 × 8 LIF = 64 神经元）单步耗时与快照体积。
///
/// 只读压测：不读写 `WorldState`，只推进 `BodyReflex`，用于确认 64 神经元挂载开销
/// 相对一帧预算可忽略，并给出快照字节数（设计稿 §11.67 要求 1–2 KB 内）。
fn cmd_bench_body(args: &[String]) -> i32 {
    let parsed = match Args::parse(
        args,
        &[
            "steps",
            "rounds",
            "input",
            "threshold",
            "refractory",
            "inhibit",
        ],
    ) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("bench-body 参数错误：{e}");
            return 2;
        }
    };
    let steps = match parsed.usize_or("steps", 10_000) {
        Ok(v) => v.max(1),
        Err(e) => {
            eprintln!("{e}");
            return 2;
        }
    };
    let rounds = match parsed.usize_or("rounds", 12) {
        Ok(v) => v.max(1),
        Err(e) => {
            eprintln!("{e}");
            return 2;
        }
    };
    let input_level = match parsed.usize_or("input", 600) {
        Ok(v) => v.min(1_000),
        Err(e) => {
            eprintln!("{e}");
            return 2;
        }
    };
    // M3.2-S3 / M7-PERF-11 ③：扫参用，默认取 BodyParams::default()，只覆盖显式传入的项。
    let mut params = world_sim::BodyParams::default();
    if let Ok(v) = parsed.usize_or("threshold", params.threshold_mv as usize) {
        params.threshold_mv = v as i64;
    }
    if let Ok(v) = parsed.usize_or("refractory", params.refractory_ticks as usize) {
        params.refractory_ticks = v as u64;
    }
    if let Ok(v) = parsed.usize_or("inhibit", params.inhibit_permille as usize) {
        params.inhibit_permille = v as i64;
    }
    let input = vec![input_level as i32; world_sim::BODY_CHANNELS.len()];
    let mut samples = Vec::new();
    let mut snapshot_bytes = 0usize;
    let mut last = None;
    for round in 0..rounds {
        let mut reflex = world_sim::BodyReflex::new();
        let started = Instant::now();
        for _ in 0..steps {
            last = Some(reflex.step(&params, &input));
        }
        samples.push(us(started.elapsed().as_micros()));
        if round + 1 == rounds {
            snapshot_bytes = reflex.snapshot_bytes();
        }
    }
    let readout = last.unwrap_or_else(|| world_sim::BodyReflex::new().step(&params, &input));
    let out = Json::object(vec![
        ("steps", ju(steps as u64)),
        ("rounds", ju(rounds as u64)),
        ("input", ju(input_level as u64)),
        ("neurons", ju(world_sim::BODY_NEURONS as u64)),
        ("snapshot_bytes", ju(snapshot_bytes as u64)),
        ("touch", ju(readout.touch as u64)),
        ("heat", ju(readout.heat as u64)),
        ("arousal", ju(readout.arousal as u64)),
        ("constraint", ju(readout.constraint as u64)),
        ("stats", stats_json(&samples)),
    ]);
    println!("{}", out.to_json_string());
    eprintln!(
        "bench-body steps={steps} rounds={rounds} input={input_level} snapshot_bytes={snapshot_bytes}"
    );
    0
}
