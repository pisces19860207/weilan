// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜作者 MCP 的主题工具 §11.50。
//!
//! 本文件职责：主题包创建 / 校验 / 读取 / token 更新 / 资源登记与移除 / 预览 / Silly 转换 / diff /
//! bundle / export / 绑定与解绑内容包 / 按引用计数清理。
//! 口径：主题 JSON 写入走「先提议后应用」patch（默认仅生成 pending patch，`apply=true` 才落盘并备份）；
//! 复用 `world_theme::ThemePack::from_json` + `validate` 本地校验；不执行外部 CSS/JS、不访问网络；
//! 删除主题仅在无内容包引用（引用计数 0）时允许。
//! 依赖边界：std + world-core + world-theme + world-card（Base64 解码）+ 本 crate patch/workspace/util。

use crate::McpError;
use crate::patch::{self, apply_patch, propose_patch};
use crate::util::{json_sha256, obj_insert, opt_bool, opt_str, parse_json_arg, req_str};
use crate::workspace::{ALLOWED_READ_PREFIXES, ALLOWED_WRITE_PREFIXES, Workspace};
use std::collections::BTreeMap;
use std::fs;
use world_core::{Json, sha256_hex};
use world_theme::{TOKEN_KEYS, ThemePack, ThemeRegistry};

pub fn call(ws: &Workspace, name: &str, args: &Json) -> Result<Json, McpError> {
    match name {
        "create_theme" => create_theme(ws, args),
        "validate_theme" => validate_theme_tool(ws, args),
        "read_theme" => read_theme(ws, args),
        "upsert_theme_tokens" => upsert_theme_tokens(ws, args),
        "set_theme_asset" => set_theme_asset(ws, args),
        "remove_theme_asset" => remove_theme_asset(ws, args),
        "preview_theme" => preview_theme(ws, args),
        "convert_silly_theme" => convert_silly_theme(ws, args),
        "diff_theme" => diff_theme(ws, args),
        "bundle_theme" => bundle_theme(ws, args),
        "export_theme" => export_theme(ws, args),
        "attach_theme_to_pack" => attach_theme_to_pack(ws, args),
        "detach_theme_from_pack" => detach_theme_from_pack(ws, args),
        "delete_theme" => delete_theme(ws, args),
        _ => Err(McpError::new(
            "UNKNOWN_TOOL",
            format!("未知主题工具：{name}"),
        )),
    }
}

fn escape_ptr(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

fn theme_refs(ws: &Workspace, theme_id: &str) -> Result<Vec<String>, McpError> {
    let mut owners = Vec::new();
    for pack_id in ws.list_pack_ids()? {
        if let Ok(pack) = ws.read_pack(&pack_id) {
            let referenced = pack
                .get("themes")
                .and_then(Json::as_array)
                .map(|items| items.iter().any(|item| item.as_str() == Some(theme_id)))
                .unwrap_or(false);
            if referenced {
                owners.push(pack_id);
            }
        }
    }
    Ok(owners)
}

fn build_registry(ws: &Workspace) -> Result<(ThemeRegistry, Vec<String>), McpError> {
    let mut registry = ThemeRegistry::new();
    let mut errors = Vec::new();
    for id in ws.list_theme_ids()? {
        match ws.read_theme(&id).and_then(|value| {
            ThemePack::from_json(&value).map_err(|err| McpError::new(&err.code, err.message))
        }) {
            Ok(pack) => {
                if let Err(err) = registry.insert(pack) {
                    errors.push(format!("{id}: {} {}", err.code, err.message));
                }
            }
            Err(err) => errors.push(format!("{id}: {} {}", err.code, err.message)),
        }
    }
    Ok((registry, errors))
}

fn resolve_theme_json(ws: &Workspace, theme_id: &str) -> Result<Json, McpError> {
    let (registry, _errors) = build_registry(ws)?;
    let resolved = registry
        .resolve(theme_id)
        .map_err(|err| McpError::new(&err.code, err.message))?;
    Ok(resolved.to_json())
}

fn propose_then_maybe_apply(
    ws: &Workspace,
    target_type: &str,
    target_id: &str,
    ops: Vec<Json>,
    summary: &str,
    apply: bool,
) -> Result<Json, McpError> {
    let preview = propose_patch(ws, target_type, target_id, ops, Some(summary))?;
    let patch_id = preview
        .get("patch_id")
        .and_then(Json::as_str)
        .ok_or_else(|| McpError::new("INTERNAL", "preview_patch 未返回 patch_id"))?
        .to_string();
    let mut fields = vec![
        ("patch_id", Json::from(patch_id.clone())),
        ("proposed", Json::from(true)),
        ("apply_requested", Json::from(apply)),
    ];
    if let Some(obj) = preview.as_object() {
        for (key, value) in obj {
            if key != "patch_id" {
                fields.push((key.as_str(), value.clone()));
            }
        }
    }
    if apply {
        let applied = apply_patch(ws, &patch_id, false, true)?;
        fields.push(("applied", Json::from(true)));
        fields.push(("apply_result", applied));
    } else {
        fields.push(("applied", Json::from(false)));
        fields.push((
            "next_step",
            Json::from(format!("apply_patch with patch_id={patch_id}")),
        ));
    }
    Ok(Json::object(fields))
}

fn create_theme(ws: &Workspace, args: &Json) -> Result<Json, McpError> {
    let theme_id = req_str(args, "theme_id")?;
    if !Workspace::valid_id(&theme_id) {
        return Err(McpError::invalid_params(format!(
            "非法 theme_id：{theme_id}"
        )));
    }
    if ws.theme_exists(&theme_id) {
        return Err(McpError::conflict(format!("主题包已存在：{theme_id}")));
    }
    let name = opt_str(args, "name").unwrap_or_else(|| theme_id.clone());
    let version = opt_str(args, "version").unwrap_or_else(|| "1.0.0".to_string());
    let tokens = if args.get("tokens").is_some() {
        parse_json_arg(args, "tokens")?
    } else {
        Json::object(vec![(
            "app",
            Json::object(vec![
                ("bg", Json::from("#F7F2E7")),
                ("fg", Json::from("#2B2B2B")),
            ]),
        )])
    };
    let mut fields = vec![
        ("theme_id", Json::from(theme_id.clone())),
        ("name", Json::from(name)),
        ("version", Json::from(version)),
        ("revision", Json::from(0u64)),
        ("tokens", tokens),
        ("assets", Json::Array(Vec::new())),
        ("created_at", Json::from(world_core::now_iso8601())),
    ];
    if let Some(parent) = opt_str(args, "extends") {
        fields.push(("extends", Json::from(parent)));
    }
    let theme = Json::object(fields);
    let validation = patch::validate_theme(ws, &theme_id, &theme)?;
    ws.write_theme(&theme_id, &theme)?;
    Ok(Json::object(vec![
        ("theme_id", Json::from(theme_id)),
        ("created", Json::from(true)),
        ("theme", theme),
        ("validation", validation),
    ]))
}

fn validate_theme_tool(ws: &Workspace, args: &Json) -> Result<Json, McpError> {
    if let Some(theme_id) = opt_str(args, "theme_id") {
        let theme = ws.read_theme(&theme_id)?;
        let validation = patch::validate_theme(ws, &theme_id, &theme)?;
        return Ok(Json::object(vec![
            ("ok", Json::from(true)),
            ("theme_id", Json::from(theme_id)),
            ("validation", validation),
            ("allowed_token_regions", token_regions_json()),
        ]));
    }
    let theme = parse_json_arg(args, "theme")?;
    let parsed =
        ThemePack::from_json(&theme).map_err(|err| McpError::new(&err.code, err.message))?;
    let result = parsed
        .validate()
        .map_err(|err| McpError::new(&err.code, err.message))?;
    let warnings: Vec<Json> = result
        .warnings
        .iter()
        .map(|w| {
            Json::object(vec![
                ("code", Json::from(w.code.clone())),
                ("field", Json::from(w.field.clone())),
                ("message", Json::from(w.message.clone())),
            ])
        })
        .collect();
    Ok(Json::object(vec![
        ("ok", Json::from(true)),
        ("theme_id", Json::from(parsed.theme_id.clone())),
        ("warnings", Json::Array(warnings)),
        ("total_asset_bytes", Json::from(result.total_asset_bytes)),
        ("allowed_token_regions", token_regions_json()),
    ]))
}

fn token_regions_json() -> Json {
    Json::Array(TOKEN_KEYS.iter().map(|key| Json::from(*key)).collect())
}

fn read_theme(ws: &Workspace, args: &Json) -> Result<Json, McpError> {
    let theme_id = req_str(args, "theme_id")?;
    let theme = ws.read_theme(&theme_id)?;
    let validation = patch::validate_theme(ws, &theme_id, &theme)?;
    let assets = ws.list_theme_assets(&theme_id)?;
    let owners = theme_refs(ws, &theme_id)?;
    let resolved = resolve_theme_json(ws, &theme_id).unwrap_or(Json::Null);
    Ok(Json::object(vec![
        ("theme_id", Json::from(theme_id)),
        ("theme", theme),
        (
            "assets",
            Json::Array(assets.into_iter().map(Json::from).collect()),
        ),
        ("resolved", resolved),
        ("ref_count", Json::from(owners.len() as u64)),
        (
            "owners",
            Json::Array(owners.into_iter().map(Json::from).collect()),
        ),
        ("validation", validation),
    ]))
}

fn upsert_theme_tokens(ws: &Workspace, args: &Json) -> Result<Json, McpError> {
    let theme_id = req_str(args, "theme_id")?;
    let tokens = parse_json_arg(args, "tokens")?;
    let Some(token_map) = tokens.as_object() else {
        return Err(McpError::invalid_params(
            "tokens 必须是对象（region -> 标量映射）",
        ));
    };
    if token_map.is_empty() {
        return Err(McpError::invalid_params("tokens 不能为空"));
    }
    let apply = opt_bool(args, "apply", false)?;
    let current = ws.read_theme(&theme_id)?;
    let current_tokens = current
        .get("tokens")
        .and_then(Json::as_object)
        .cloned()
        .unwrap_or_default();
    let mut ops = Vec::new();
    for (region, region_value) in token_map {
        if !TOKEN_KEYS.contains(&region.as_str()) {
            return Err(McpError::new(
                "THEME_INVALID",
                format!("未知 token 分区：{region}"),
            ));
        }
        let Some(region_obj) = region_value.as_object() else {
            return Err(McpError::invalid_params(format!(
                "tokens.{region} 必须是标量映射对象"
            )));
        };
        if region_obj.is_empty() {
            return Err(McpError::invalid_params(format!(
                "tokens.{region} 不能为空对象"
            )));
        }
        for (key, value) in region_obj {
            if value.is_array() || value.is_object() {
                return Err(McpError::invalid_params(format!(
                    "tokens.{region}.{key} 只接受标量值"
                )));
            }
        }
        let region_exists = current_tokens
            .get(region)
            .and_then(Json::as_object)
            .is_some();
        if region_exists {
            for (key, value) in region_obj {
                ops.push(Json::object(vec![
                    ("op", Json::from("add")),
                    (
                        "path",
                        Json::from(format!(
                            "/tokens/{}/{}",
                            escape_ptr(region),
                            escape_ptr(key)
                        )),
                    ),
                    ("value", value.clone()),
                ]));
            }
        } else {
            ops.push(Json::object(vec![
                ("op", Json::from("add")),
                (
                    "path",
                    Json::from(format!("/tokens/{}", escape_ptr(region))),
                ),
                ("value", Json::Object(region_obj.clone())),
            ]));
        }
    }
    let mut result =
        propose_then_maybe_apply(ws, "theme", &theme_id, ops, "upsert_theme_tokens", apply)?;
    obj_insert(&mut result, "theme_id", Json::from(theme_id));
    Ok(result)
}

fn set_theme_asset(ws: &Workspace, args: &Json) -> Result<Json, McpError> {
    let theme_id = req_str(args, "theme_id")?;
    let name = req_str(args, "name")?;
    if !Workspace::is_allowed_asset_name(&name) {
        return Err(McpError::new(
            "THEME_ASSET_TYPE",
            format!("资源名或扩展名不在白名单：{name}"),
        ));
    }
    let bytes = if let Some(source_path) = opt_str(args, "source_path") {
        let resolved = ws.resolve_read(&source_path, ALLOWED_READ_PREFIXES)?;
        fs::read(&resolved)?
    } else if let Some(data) = opt_str(args, "data_base64") {
        world_card::decode_base64(&data)
            .map_err(|err| McpError::invalid_params(format!("data_base64 解码失败：{err}")))?
    } else {
        return Err(McpError::invalid_params(
            "set_theme_asset 需要 source_path（inbox 内文件）或 data_base64",
        ));
    };
    if bytes.is_empty() {
        return Err(McpError::invalid_params("资源文件不能为空"));
    }
    if bytes.len() as u64 > world_theme::MAX_THEME_ASSET_BYTES {
        return Err(McpError::new(
            "THEME_TOO_LARGE",
            format!(
                "资源 {} 大小 {} 超过单文件上限 {}",
                name,
                bytes.len(),
                world_theme::MAX_THEME_ASSET_BYTES
            ),
        ));
    }
    let current = ws.read_theme(&theme_id)?;
    let existing_assets = current
        .get("assets")
        .and_then(Json::as_array)
        .cloned()
        .unwrap_or_default();
    let mut total_other = 0u64;
    let mut new_assets: Vec<Json> = Vec::new();
    for asset in &existing_assets {
        let asset_name = asset.get("name").and_then(Json::as_str).unwrap_or("");
        if asset_name == name {
            continue;
        }
        total_other =
            total_other.saturating_add(asset.get("bytes").and_then(Json::as_u64).unwrap_or(0));
        new_assets.push(asset.clone());
    }
    if total_other + bytes.len() as u64 > world_theme::MAX_THEME_TOTAL_BYTES {
        return Err(McpError::new(
            "THEME_TOO_LARGE",
            "主题资源总大小超过 32 MiB 上限",
        ));
    }
    let digest = sha256_hex(&bytes);
    new_assets.push(Json::object(vec![
        ("name", Json::from(name.clone())),
        ("bytes", Json::from(bytes.len() as u64)),
        ("sha256", Json::from(digest.clone())),
    ]));
    new_assets.sort_by_key(|a| {
        a.get("name")
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_string()
    });
    let asset_path = ws.theme_asset_path(&theme_id, &name)?;
    let existed = asset_path.exists();
    if let Some(parent) = asset_path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&asset_path, &bytes)?;
    let ops = vec![Json::object(vec![
        ("op", Json::from("replace")),
        ("path", Json::from("/assets")),
        ("value", Json::Array(new_assets)),
    ])];
    let apply = opt_bool(args, "apply", false)?;
    match propose_then_maybe_apply(ws, "theme", &theme_id, ops, "set_theme_asset", apply) {
        Ok(mut result) => {
            obj_insert(&mut result, "theme_id", Json::from(theme_id));
            obj_insert(&mut result, "asset_name", Json::from(name));
            obj_insert(&mut result, "asset_sha256", Json::from(digest));
            Ok(result)
        }
        Err(err) => {
            if !existed {
                let _ = fs::remove_file(&asset_path);
            }
            Err(err)
        }
    }
}

fn remove_theme_asset(ws: &Workspace, args: &Json) -> Result<Json, McpError> {
    let theme_id = req_str(args, "theme_id")?;
    let name = req_str(args, "name")?;
    if !Workspace::is_allowed_asset_name(&name) {
        return Err(McpError::invalid_params(format!("非法资源名：{name}")));
    }
    let current = ws.read_theme(&theme_id)?;
    let existing = current
        .get("assets")
        .and_then(Json::as_array)
        .cloned()
        .unwrap_or_default();
    let mut kept = Vec::new();
    let mut found = false;
    for asset in &existing {
        if asset.get("name").and_then(Json::as_str) == Some(name.as_str()) {
            found = true;
        } else {
            kept.push(asset.clone());
        }
    }
    if !found {
        return Err(McpError::not_found(format!(
            "主题 {theme_id} 未声明资源：{name}"
        )));
    }
    let apply = opt_bool(args, "apply", false)?;
    let ops = vec![Json::object(vec![
        ("op", Json::from("replace")),
        ("path", Json::from("/assets")),
        ("value", Json::Array(kept)),
    ])];
    let mut result =
        propose_then_maybe_apply(ws, "theme", &theme_id, ops, "remove_theme_asset", apply)?;
    if apply {
        let asset_path = ws.theme_asset_path(&theme_id, &name)?;
        if asset_path.is_file() {
            // 先归档再尽力清理，避免受限环境删除假成功导致资源残留在主题目录内。
            let removed_dir = ws
                .root()
                .join("backups")
                .join("themes")
                .join(&theme_id)
                .join("removed");
            fs::create_dir_all(&removed_dir)?;
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let archived = removed_dir.join(format!("{stamp}-{name}"));
            fs::rename(&asset_path, &archived)?;
            crate::util::remove_dir_best_effort(&archived);
        }
    }
    obj_insert(&mut result, "theme_id", Json::from(theme_id));
    obj_insert(&mut result, "asset_name", Json::from(name));
    obj_insert(&mut result, "file_deleted", Json::from(apply));
    Ok(result)
}

fn preview_theme(ws: &Workspace, args: &Json) -> Result<Json, McpError> {
    if let Some(pack_id) = opt_str(args, "pack_id") {
        let pack = ws.read_pack(&pack_id)?;
        let theme_ids = pack
            .get("themes")
            .and_then(Json::as_array)
            .cloned()
            .unwrap_or_default();
        let (registry, errors) = build_registry(ws)?;
        let mut themes = Vec::new();
        for item in &theme_ids {
            let Some(theme_id) = item.as_str() else {
                continue;
            };
            match registry.resolve(theme_id) {
                Ok(resolved) => themes.push(Json::object(vec![
                    ("theme_id", Json::from(theme_id)),
                    ("resolved", resolved.to_json()),
                ])),
                Err(err) => themes.push(Json::object(vec![
                    ("theme_id", Json::from(theme_id)),
                    ("error_code", Json::from(err.code)),
                    ("error_message", Json::from(err.message)),
                ])),
            }
        }
        return Ok(Json::object(vec![
            ("pack_id", Json::from(pack_id)),
            ("themes", Json::Array(themes)),
            (
                "registry_errors",
                Json::Array(errors.into_iter().map(Json::from).collect()),
            ),
        ]));
    }
    let theme_id = req_str(args, "theme_id")?;
    let theme = ws.read_theme(&theme_id)?;
    let validation = patch::validate_theme(ws, &theme_id, &theme)?;
    let resolved = resolve_theme_json(ws, &theme_id)?;
    Ok(Json::object(vec![
        ("theme_id", Json::from(theme_id)),
        ("resolved", resolved),
        ("validation", validation),
    ]))
}

fn convert_silly_theme(ws: &Workspace, args: &Json) -> Result<Json, McpError> {
    let css_text = if let Some(css) = opt_str(args, "css") {
        css
    } else if let Some(path) = opt_str(args, "path") {
        if !path.to_ascii_lowercase().ends_with(".css") {
            return Err(McpError::invalid_params(
                "convert_silly_theme 的 path 必须是 .css",
            ));
        }
        let resolved = ws.resolve_read(&path, ALLOWED_READ_PREFIXES)?;
        let meta = fs::metadata(&resolved)?;
        if meta.len() > 256 * 1024 {
            return Err(McpError::invalid_params("CSS 源文件超过 256 KiB 上限"));
        }
        fs::read_to_string(&resolved)?
    } else {
        return Err(McpError::invalid_params(
            "convert_silly_theme 需要 css 或 path",
        ));
    };
    let stripped = strip_css_comments(&css_text);
    let mut tokens: BTreeMap<String, BTreeMap<String, Json>> = BTreeMap::new();
    let mut unsupported: Vec<Json> = Vec::new();
    let mut extracted = Vec::new();
    for raw_decl in stripped.split([';', '\n']) {
        let decl = raw_decl.trim();
        // 允许 `:root { --bg: ...` 这类带选择器/左花括号前缀的首条声明。
        let decl = match decl.find("--") {
            Some(index) => &decl[index..],
            None => continue,
        };
        let Some((name, value)) = decl.split_once(':') else {
            continue;
        };
        let var = name.trim();
        if !var.starts_with("--") {
            continue;
        }
        let raw_value = value
            .trim()
            .trim_end_matches('}')
            .trim()
            .trim_end_matches("!important")
            .trim();
        if raw_value.is_empty() {
            continue;
        }
        let Some((region, key, kind)) = silly_var_mapping(var) else {
            unsupported.push(Json::object(vec![
                ("var", Json::from(var)),
                ("value", Json::from(raw_value)),
                ("reason", Json::from("未支持变量（不映射）")),
            ]));
            continue;
        };
        match normalize_silly_value(raw_value, kind, region, key) {
            Some(json_value) => {
                // 用 world-theme 校验该分区 token，非法则列入 unsupported。
                let mut candidate = tokens.clone();
                candidate
                    .entry(region.to_string())
                    .or_default()
                    .insert(key.to_string(), json_value.clone());
                if validate_tokens_candidate(&candidate).is_ok() {
                    tokens = candidate;
                    extracted.push(Json::object(vec![
                        ("var", Json::from(var)),
                        ("target", Json::from(format!("{region}.{key}"))),
                        ("value", json_value),
                    ]));
                } else {
                    unsupported.push(Json::object(vec![
                        ("var", Json::from(var)),
                        ("value", Json::from(raw_value)),
                        ("reason", Json::from("值未通过 world-theme token 校验")),
                    ]));
                }
            }
            None => {
                unsupported.push(Json::object(vec![
                    ("var", Json::from(var)),
                    ("value", Json::from(raw_value)),
                    (
                        "reason",
                        Json::from("值含表达式/外链/非标量或不支持的颜色格式"),
                    ),
                ]));
            }
        }
    }
    if tokens.is_empty() {
        return Err(McpError::new(
            "THEME_INVALID",
            "未能从 CSS 变量中提取任何可映射 token",
        ));
    }
    if !tokens.contains_key("app") {
        tokens.insert(
            "app".to_string(),
            BTreeMap::from([
                ("bg".to_string(), Json::from("#F7F2E7")),
                ("fg".to_string(), Json::from("#2B2B2B")),
            ]),
        );
    }
    let theme_id = opt_str(args, "theme_id").unwrap_or_else(|| "converted-silly".to_string());
    if !Workspace::valid_id(&theme_id) {
        return Err(McpError::invalid_params(format!(
            "非法 theme_id：{theme_id}"
        )));
    }
    let name = opt_str(args, "name").unwrap_or_else(|| "Silly 主题转换".to_string());
    let token_json = Json::Object(
        tokens
            .into_iter()
            .map(|(region, map)| (region, Json::Object(map)))
            .collect(),
    );
    let theme = Json::object(vec![
        ("theme_id", Json::from(theme_id.clone())),
        ("name", Json::from(name)),
        ("version", Json::from("0.1.0")),
        ("tokens", token_json),
        ("assets", Json::Array(Vec::new())),
    ]);
    let parsed =
        ThemePack::from_json(&theme).map_err(|err| McpError::new(&err.code, err.message))?;
    parsed
        .validate()
        .map_err(|err| McpError::new(&err.code, err.message))?;
    Ok(Json::object(vec![
        ("converted", Json::from(true)),
        ("theme_id", Json::from(theme_id)),
        ("extracted_count", Json::from(extracted.len() as u64)),
        ("skipped_count", Json::from(unsupported.len() as u64)),
        ("extracted", Json::Array(extracted)),
        ("unsupported", Json::Array(unsupported)),
        ("theme", theme),
        (
            "note",
            Json::from("转换仅产出主题 JSON；请用 create_theme 或 preview_patch 写入工作区"),
        ),
    ]))
}

fn strip_css_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
        } else {
            let ch = text[i..].chars().next().unwrap_or(' ');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

#[derive(Clone, Copy)]
enum TokenKind {
    Color,
    Number,
    Text,
}

fn silly_var_mapping(var: &str) -> Option<(&'static str, &'static str, TokenKind)> {
    let mapping = match var {
        "--bg" | "--background" | "--SmartThemeBlurTintColor" => ("app", "bg", TokenKind::Color),
        "--text" | "--color" | "--SmartThemeBodyColor" => ("app", "fg", TokenKind::Color),
        "--accent" | "--primary" => ("button", "bg", TokenKind::Color),
        "--panel" => ("panel", "bg", TokenKind::Color),
        "--card" => ("card", "bg", TokenKind::Color),
        "--panel-border" | "--border" | "--SmartThemeBorderColor" => {
            ("divider", "color", TokenKind::Color)
        }
        "--name" => ("app", "accent", TokenKind::Color),
        "--quote" | "--SmartThemeQuoteColor" => ("bubble_ai", "bg", TokenKind::Color),
        "--bubble-user" | "--SmartThemeUserMesBlurTintColor" => {
            ("bubble_user", "bg", TokenKind::Color)
        }
        "--bubble-ai" | "--SmartThemeBotMesBlurTintColor" => ("bubble_ai", "bg", TokenKind::Color),
        "--radius" => ("radius", "md", TokenKind::Number),
        "--font" | "--SmartThemeFontFamily" | "--mainFontFamily" => {
            ("font", "sans", TokenKind::Text)
        }
        _ => return None,
    };
    Some(mapping)
}

/// 把 `rgb(r,g,b)` / `rgba(r,g,b,a)` 归一为 `#RRGGBB` / `#RRGGBBAA`。
/// 支持 0..=255 整数通道与百分比通道；alpha 支持 0..=1 小数或百分比。
/// 不解析 CSS 表达式/变量/外链；任何越界或非法输入返回 None。
fn parse_rgb_color(value: &str) -> Option<String> {
    let v = value.trim();
    let lower = v.to_ascii_lowercase();
    let (inner, has_alpha) = if let Some(rest) = lower.strip_prefix("rgba(") {
        (rest, true)
    } else {
        (lower.strip_prefix("rgb(")?, false)
    };
    let inner = inner.strip_suffix(')')?;
    let parts: Vec<&str> = inner
        .split(|c: char| c == ',' || c == '/' || c.is_whitespace())
        .filter(|p| !p.is_empty())
        .collect();
    if (has_alpha && parts.len() != 4) || (!has_alpha && parts.len() != 3) {
        return None;
    }
    let mut channels: Vec<u8> = Vec::with_capacity(4);
    for part in &parts[..3] {
        let channel = if let Some(pct) = part.strip_suffix('%') {
            let p: f64 = pct.parse().ok()?;
            if !(0.0..=100.0).contains(&p) {
                return None;
            }
            (p * 255.0 / 100.0).round() as u8
        } else {
            let n: f64 = part.parse().ok()?;
            if !(0.0..=255.0).contains(&n) {
                return None;
            }
            n.round() as u8
        };
        channels.push(channel);
    }
    let alpha: u8 = if has_alpha {
        let part = parts[3];
        let a: f64 = if let Some(pct) = part.strip_suffix('%') {
            let p: f64 = pct.parse().ok()?;
            if !(0.0..=100.0).contains(&p) {
                return None;
            }
            p / 100.0
        } else {
            let n: f64 = part.parse().ok()?;
            if !(0.0..=1.0).contains(&n) {
                return None;
            }
            n
        };
        (a * 255.0).round() as u8
    } else {
        255
    };
    if !has_alpha || alpha == 255 {
        Some(format!(
            "#{:02X}{:02X}{:02X}",
            channels[0], channels[1], channels[2]
        ))
    } else {
        Some(format!(
            "#{:02X}{:02X}{:02X}{:02X}",
            channels[0], channels[1], channels[2], alpha
        ))
    }
}

fn normalize_silly_value(raw: &str, kind: TokenKind, region: &str, key: &str) -> Option<Json> {
    let value = raw.trim();
    let lower = value.to_ascii_lowercase();
    if lower.is_empty()
        || lower.contains("url(")
        || lower.contains("javascript:")
        || lower.contains("<script")
        || lower.contains("expression(")
        || lower.contains("http://")
        || lower.contains("https://")
        || lower.contains("var(")
        || lower.contains("calc(")
        || lower.contains("gradient(")
    {
        return None;
    }
    match kind {
        TokenKind::Color => {
            let v = value.trim_matches(['"', '\'']);
            if v == "transparent" {
                return Some(Json::from("transparent"));
            }
            if let Some(hex_color) = parse_rgb_color(v) {
                return Some(Json::from(hex_color));
            }
            if let Some(hex) = v.strip_prefix('#') {
                if hex.len() == 3 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
                    let expanded: String = hex.chars().flat_map(|c| [c, c]).collect();
                    return Some(Json::from(format!("#{expanded}")));
                }
                if (hex.len() == 6 || hex.len() == 8) && hex.chars().all(|c| c.is_ascii_hexdigit())
                {
                    return Some(Json::from(format!("#{}", hex.to_ascii_uppercase())));
                }
            }
            None
        }
        TokenKind::Number => {
            let v = value.trim_matches(['"', '\'']);
            let number_part = v.strip_suffix("px").unwrap_or(v);
            number_part
                .trim()
                .parse::<i64>()
                .ok()
                .filter(|n| (0..=96).contains(n))
                .map(Json::from)
        }
        TokenKind::Text => {
            let mut v = value.trim_matches(['"', '\'']).trim();
            if region == "font" && key == "sans" {
                // CSS 字体族列表只取首个字体名，保持主题 token 为单一可用字体。
                v = v.split(',').next().unwrap_or(v).trim();
                v = v.trim_matches(['"', '\'']).trim();
            }
            if v.is_empty() || v.len() > 160 {
                None
            } else {
                Some(Json::from(v.to_string()))
            }
        }
    }
}

fn validate_tokens_candidate(
    tokens: &BTreeMap<String, BTreeMap<String, Json>>,
) -> Result<(), String> {
    let token_json = Json::Object(
        tokens
            .iter()
            .map(|(region, map)| (region.clone(), Json::Object(map.clone())))
            .collect(),
    );
    let theme = Json::object(vec![
        ("theme_id", Json::from("candidate")),
        ("tokens", token_json),
    ]);
    let pack = ThemePack::from_json(&theme).map_err(|err| err.message)?;
    pack.validate().map_err(|err| err.message)?;
    Ok(())
}

fn diff_theme(ws: &Workspace, args: &Json) -> Result<Json, McpError> {
    let theme_id = req_str(args, "theme_id")?;
    if let Some(other_id) = opt_str(args, "other_theme_id") {
        let before = ws.read_theme(&theme_id)?;
        let after = ws.read_theme(&other_id)?;
        let mut diff = Vec::new();
        patch::diff_json(Some(&before), Some(&after), "", &mut diff);
        return Ok(Json::object(vec![
            ("before", Json::from(theme_id)),
            ("after", Json::from(other_id)),
            ("diff", Json::Array(diff)),
        ]));
    }
    patch::diff_pack(ws, "theme", &theme_id, opt_str(args, "patch_id").as_deref())
}

fn bundle_theme(ws: &Workspace, args: &Json) -> Result<Json, McpError> {
    let theme_id = req_str(args, "theme_id")?;
    let theme = ws.read_theme(&theme_id)?;
    let validation = patch::validate_theme(ws, &theme_id, &theme)?;
    let pack = ThemePack::from_json(&theme).map_err(|err| McpError::new(&err.code, err.message))?;
    let mut assets = Vec::new();
    for asset in &pack.assets {
        let path = ws.theme_asset_path(&theme_id, &asset.name)?;
        let bytes = fs::read(&path)?;
        assets.push(Json::object(vec![
            ("name", Json::from(asset.name.clone())),
            ("bytes", Json::from(bytes.len() as u64)),
            ("sha256", Json::from(sha256_hex(&bytes))),
            ("base64", Json::from(world_card::encode_base64(&bytes))),
        ]));
    }
    let bundle = Json::object(vec![
        ("format", Json::from("weilan-theme-bundle")),
        ("version", Json::from(1u64)),
        ("theme", theme),
        ("assets", Json::Array(assets)),
    ]);
    let out = opt_str(args, "out")
        .unwrap_or_else(|| format!("exports/theme-{theme_id}.weilan-theme.json"));
    let target = ws.resolve_write(&out, ALLOWED_WRITE_PREFIXES)?;
    let text = bundle.to_json_string();
    fs::write(&target, text.as_bytes())?;
    Ok(Json::object(vec![
        ("bundled", Json::from(true)),
        ("theme_id", Json::from(theme_id)),
        ("path", Json::from(out)),
        ("bytes", Json::from(text.len() as u64)),
        ("sha256", Json::from(sha256_hex(text.as_bytes()))),
        ("bundle_sha256", Json::from(json_sha256(&bundle))),
        ("asset_count", Json::from(pack.assets.len() as u64)),
        ("validation", validation),
    ]))
}

fn export_theme(ws: &Workspace, args: &Json) -> Result<Json, McpError> {
    let theme_id = req_str(args, "theme_id")?;
    let theme = ws.read_theme(&theme_id)?;
    let validation = patch::validate_theme(ws, &theme_id, &theme)?;
    let pack = ThemePack::from_json(&theme).map_err(|err| McpError::new(&err.code, err.message))?;
    let out_dir = opt_str(args, "out_dir").unwrap_or_else(|| format!("exports/theme-{theme_id}"));
    let mut files = Vec::new();
    let theme_out = format!("{out_dir}/theme.json");
    let target = ws.resolve_write(&theme_out, ALLOWED_WRITE_PREFIXES)?;
    fs::write(&target, theme.to_json_string().as_bytes())?;
    files.push(Json::from(theme_out));
    let mut asset_hashes = Vec::new();
    for asset in &pack.assets {
        let src = ws.theme_asset_path(&theme_id, &asset.name)?;
        let bytes = fs::read(&src)?;
        let rel = format!("{out_dir}/assets/{}", asset.name);
        let dst = ws.resolve_write(&rel, ALLOWED_WRITE_PREFIXES)?;
        fs::write(&dst, &bytes)?;
        files.push(Json::from(rel));
        asset_hashes.push(Json::object(vec![
            ("name", Json::from(asset.name.clone())),
            ("bytes", Json::from(bytes.len() as u64)),
            ("sha256", Json::from(sha256_hex(&bytes))),
        ]));
    }
    Ok(Json::object(vec![
        ("exported", Json::from(true)),
        ("theme_id", Json::from(theme_id)),
        ("out_dir", Json::from(out_dir)),
        ("files", Json::Array(files)),
        ("assets", Json::Array(asset_hashes)),
        ("validation", validation),
    ]))
}

fn attach_theme_to_pack(ws: &Workspace, args: &Json) -> Result<Json, McpError> {
    let pack_id = req_str(args, "pack_id")?;
    let theme_id = req_str(args, "theme_id")?;
    if !ws.theme_exists(&theme_id) {
        return Err(McpError::not_found(format!("主题包不存在：{theme_id}")));
    }
    let theme_value = ws.read_theme(&theme_id)?;
    patch::validate_theme(ws, &theme_id, &theme_value)?;
    let pack = ws.read_pack(&pack_id)?;
    let current = pack
        .get("themes")
        .and_then(Json::as_array)
        .cloned()
        .unwrap_or_default();
    let already = current
        .iter()
        .any(|item| item.as_str() == Some(theme_id.as_str()));
    if already {
        let owners = theme_refs(ws, &theme_id)?;
        return Ok(Json::object(vec![
            ("pack_id", Json::from(pack_id)),
            ("theme_id", Json::from(theme_id)),
            ("already_attached", Json::from(true)),
            ("changed", Json::from(false)),
            ("ref_count", Json::from(owners.len() as u64)),
            (
                "owners",
                Json::Array(owners.into_iter().map(Json::from).collect()),
            ),
        ]));
    }
    let ops = if pack.get("themes").and_then(Json::as_array).is_some() {
        vec![Json::object(vec![
            ("op", Json::from("add")),
            ("path", Json::from("/themes/-")),
            ("value", Json::from(theme_id.clone())),
        ])]
    } else {
        vec![Json::object(vec![
            ("op", Json::from("add")),
            ("path", Json::from("/themes")),
            ("value", Json::Array(vec![Json::from(theme_id.clone())])),
        ])]
    };
    let apply = opt_bool(args, "apply", false)?;
    let mut result =
        propose_then_maybe_apply(ws, "pack", &pack_id, ops, "attach_theme_to_pack", apply)?;
    let owners = theme_refs(ws, &theme_id)?;
    obj_insert(&mut result, "pack_id", Json::from(pack_id));
    obj_insert(&mut result, "theme_id", Json::from(theme_id));
    obj_insert(&mut result, "already_attached", Json::from(false));
    obj_insert(&mut result, "changed", Json::from(true));
    obj_insert(
        &mut result,
        "ref_count_after_apply",
        Json::from(owners.len() as u64),
    );
    Ok(result)
}

fn detach_theme_from_pack(ws: &Workspace, args: &Json) -> Result<Json, McpError> {
    let pack_id = req_str(args, "pack_id")?;
    let theme_id = req_str(args, "theme_id")?;
    let pack = ws.read_pack(&pack_id)?;
    let current = pack
        .get("themes")
        .and_then(Json::as_array)
        .cloned()
        .unwrap_or_default();
    let Some(index) = current
        .iter()
        .position(|item| item.as_str() == Some(theme_id.as_str()))
    else {
        return Err(McpError::not_found(format!(
            "内容包 {pack_id} 未绑定主题 {theme_id}"
        )));
    };
    let ops = vec![Json::object(vec![
        ("op", Json::from("remove")),
        ("path", Json::from(format!("/themes/{index}"))),
    ])];
    let apply = opt_bool(args, "apply", false)?;
    let before = theme_refs(ws, &theme_id)?.len();
    let mut result =
        propose_then_maybe_apply(ws, "pack", &pack_id, ops, "detach_theme_from_pack", apply)?;
    let after_apply = theme_refs(ws, &theme_id)?.len();
    obj_insert(&mut result, "pack_id", Json::from(pack_id));
    obj_insert(&mut result, "theme_id", Json::from(theme_id));
    obj_insert(&mut result, "ref_count_before", Json::from(before as u64));
    obj_insert(
        &mut result,
        "ref_count_if_applied",
        Json::from(before.saturating_sub(1) as u64),
    );
    obj_insert(
        &mut result,
        "ref_count_after_apply",
        Json::from(after_apply as u64),
    );
    Ok(result)
}

fn delete_theme(ws: &Workspace, args: &Json) -> Result<Json, McpError> {
    let theme_id = req_str(args, "theme_id")?;
    if !ws.theme_exists(&theme_id) {
        return Err(McpError::not_found(format!("主题包不存在：{theme_id}")));
    }
    let owners = theme_refs(ws, &theme_id)?;
    if !owners.is_empty() {
        return Err(McpError::new(
            "THEME_IN_USE",
            format!(
                "主题 {theme_id} 仍被 {} 个内容包引用（{}），请先 detach_theme_from_pack",
                owners.len(),
                owners.join(", ")
            ),
        ));
    }
    let assets = ws.list_theme_assets(&theme_id)?;
    let dir = ws.theme_dir(&theme_id)?;
    if dir.exists() {
        // 删除前移入 backups/themes/trash/ 归档（可回滚，也不依赖受限环境下可能假成功的 remove_file）。
        let trash_root = ws.root().join("backups").join("themes").join("trash");
        fs::create_dir_all(&trash_root)?;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let trash = trash_root.join(format!("{theme_id}-{stamp}"));
        fs::rename(&dir, &trash).map_err(|err| {
            McpError::new(
                "IO",
                format!("归档待删除主题 {} 失败：{err}", dir.display()),
            )
        })?;
        crate::util::remove_dir_best_effort(&trash);
    }
    Ok(Json::object(vec![
        ("deleted", Json::from(true)),
        ("theme_id", Json::from(theme_id)),
        ("ref_count", Json::from(0u64)),
        ("removed_assets", Json::from(assets.len() as u64)),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_ws(tag: &str) -> (Workspace, std::path::PathBuf) {
        let dir = crate::util::scratch_dir(&format!(
            "weilan-mcp-theme-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let ws = Workspace::open(&dir).unwrap();
        (ws, dir)
    }

    #[test]
    fn silly_theme_conversion_and_theme_flow() {
        let (ws, dir) = temp_ws("flow");
        let css = ":root { --bg: #f7f2e7; --text: #2b2b2b; --accent: #9c4a1a; --radius: 12px; --bad: url(https://evil.example/x); --grad: linear-gradient(#fff,#000); }";
        let converted = convert_silly_theme(
            &ws,
            &Json::object(vec![
                ("css", Json::from(css)),
                ("theme_id", Json::from("silly-daylight")),
                ("name", Json::from("日光纸")),
            ]),
        )
        .unwrap();
        assert!(
            converted
                .get("extracted_count")
                .and_then(Json::as_u64)
                .unwrap()
                >= 4
        );
        assert!(
            converted
                .get("skipped_count")
                .and_then(Json::as_u64)
                .unwrap()
                >= 2
        );
        let theme = converted.get("theme").unwrap().clone();

        // 用转换结果创建主题
        let created = create_theme(
            &ws,
            &Json::object(vec![
                ("theme_id", Json::from("silly-daylight")),
                ("name", Json::from("日光纸")),
                ("tokens", theme.get("tokens").unwrap().clone()),
            ]),
        )
        .unwrap();
        assert_eq!(created.get("created").and_then(Json::as_bool), Some(true));

        // 登记背景图（不 apply）：文件落盘但主题 JSON 尚未变；apply 后才登记
        let payload = world_card::encode_base64(b"fake-png-bytes");
        let staged = set_theme_asset(
            &ws,
            &Json::object(vec![
                ("theme_id", Json::from("silly-daylight")),
                ("name", Json::from("paper.png")),
                ("data_base64", Json::from(payload)),
            ]),
        )
        .unwrap();
        let patch_id = staged
            .get("patch_id")
            .and_then(Json::as_str)
            .unwrap()
            .to_string();
        assert_eq!(staged.get("applied").and_then(Json::as_bool), Some(false));
        let applied = apply_patch(&ws, &patch_id, false, true).unwrap();
        assert_eq!(applied.get("applied").and_then(Json::as_bool), Some(true));

        // 非法 token（脚本）被拒绝且不落库
        let bad = upsert_theme_tokens(
            &ws,
            &Json::object(vec![
                ("theme_id", Json::from("silly-daylight")),
                (
                    "tokens",
                    Json::object(vec![(
                        "app",
                        Json::object(vec![("bg", Json::from("javascript:alert(1)"))]),
                    )]),
                ),
            ]),
        );
        assert!(bad.is_err());

        // 有效 token 更新：默认 pending，apply=true 才落盘
        let upd = upsert_theme_tokens(
            &ws,
            &Json::object(vec![
                ("theme_id", Json::from("silly-daylight")),
                (
                    "tokens",
                    Json::object(vec![(
                        "panel",
                        Json::object(vec![("bg", Json::from("#FFFDF7"))]),
                    )]),
                ),
                ("apply", Json::from(true)),
            ]),
        )
        .unwrap();
        assert_eq!(upd.get("applied").and_then(Json::as_bool), Some(true));
        let after = ws.read_theme("silly-daylight").unwrap();
        assert_eq!(
            after
                .get("tokens")
                .unwrap()
                .get("panel")
                .unwrap()
                .get("bg")
                .and_then(Json::as_str),
            Some("#FFFDF7")
        );

        // 预览 + bundle + export
        let preview = preview_theme(
            &ws,
            &Json::object(vec![("theme_id", Json::from("silly-daylight"))]),
        )
        .unwrap();
        assert!(preview.get("resolved").is_some());
        let bundle = bundle_theme(
            &ws,
            &Json::object(vec![("theme_id", Json::from("silly-daylight"))]),
        )
        .unwrap();
        assert_eq!(bundle.get("asset_count").and_then(Json::as_u64), Some(1));
        let exported = export_theme(
            &ws,
            &Json::object(vec![("theme_id", Json::from("silly-daylight"))]),
        )
        .unwrap();
        assert!(
            exported
                .get("files")
                .and_then(Json::as_array)
                .unwrap()
                .len()
                >= 2
        );

        // 删除：被引用时拒绝（先造一个引用它的 pack）
        let card = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../../spec/fixtures/import/st-card-v2.json"),
        )
        .unwrap();
        let card_json = world_core::json::parse_str(&card).unwrap();
        let pack = Json::object(vec![
            ("pack_id", Json::from("theme-pack")),
            ("version", Json::from("0.1.0")),
            ("revision", Json::from(0u64)),
            ("card", card_json),
            ("lorebooks", Json::Array(Vec::new())),
            ("themes", Json::Array(Vec::new())),
        ]);
        ws.write_pack("theme-pack", &pack).unwrap();
        let attach = attach_theme_to_pack(
            &ws,
            &Json::object(vec![
                ("pack_id", Json::from("theme-pack")),
                ("theme_id", Json::from("silly-daylight")),
                ("apply", Json::from(true)),
            ]),
        )
        .unwrap();
        assert_eq!(attach.get("applied").and_then(Json::as_bool), Some(true));
        let err = delete_theme(
            &ws,
            &Json::object(vec![("theme_id", Json::from("silly-daylight"))]),
        )
        .unwrap_err();
        assert_eq!(err.code, "THEME_IN_USE");
        let detach = detach_theme_from_pack(
            &ws,
            &Json::object(vec![
                ("pack_id", Json::from("theme-pack")),
                ("theme_id", Json::from("silly-daylight")),
                ("apply", Json::from(true)),
            ]),
        )
        .unwrap();
        assert_eq!(
            detach.get("ref_count_after_apply").and_then(Json::as_u64),
            Some(0)
        );
        let deleted = delete_theme(
            &ws,
            &Json::object(vec![("theme_id", Json::from("silly-daylight"))]),
        )
        .unwrap();
        assert_eq!(deleted.get("deleted").and_then(Json::as_bool), Some(true));
        crate::util::remove_dir_best_effort(&dir);
    }

    #[test]
    fn silly_theme_rgb_rgba_and_common_variables_are_deterministic() {
        let (ws, dir) = temp_ws("rgb");
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../spec/fixtures/silly-theme-sample.css");
        let css = std::fs::read_to_string(&fixture).unwrap();
        let args = Json::object(vec![
            ("css", Json::from(css.clone())),
            ("theme_id", Json::from("silly-rgb")),
            ("name", Json::from("Silly RGB 样本")),
        ]);
        let first = convert_silly_theme(&ws, &args).unwrap();
        let second = convert_silly_theme(&ws, &args).unwrap();
        assert_eq!(
            first.to_json_string(),
            second.to_json_string(),
            "同一输入必须产出确定结果"
        );
        let tokens = first.get("theme").and_then(|t| t.get("tokens")).unwrap();
        assert_eq!(
            tokens
                .get("app")
                .and_then(|a| a.get("fg"))
                .and_then(Json::as_str),
            Some("#2B2B2BE6")
        );
        assert_eq!(
            tokens
                .get("app")
                .and_then(|a| a.get("bg"))
                .and_then(Json::as_str),
            Some("#F7F2E7")
        );
        assert_eq!(
            tokens
                .get("divider")
                .and_then(|a| a.get("color"))
                .and_then(Json::as_str),
            Some("#9C4A1A59")
        );
        assert_eq!(
            tokens
                .get("bubble_user")
                .and_then(|a| a.get("bg"))
                .and_then(Json::as_str),
            Some("#4F8CFF29")
        );
        assert_eq!(
            tokens
                .get("bubble_ai")
                .and_then(|a| a.get("bg"))
                .and_then(Json::as_str),
            Some("#FAF5EB")
        );
        assert_eq!(
            tokens
                .get("font")
                .and_then(|a| a.get("sans"))
                .and_then(Json::as_str),
            Some("Noto Serif SC")
        );
        let unsupported = first.get("unsupported").and_then(Json::as_array).unwrap();
        let refused: Vec<String> = unsupported
            .iter()
            .filter_map(|u| u.get("var").and_then(Json::as_str))
            .map(str::to_string)
            .collect();
        assert!(refused.contains(&"--SmartThemeBadUrl".to_string()));
        assert!(refused.contains(&"--SmartThemeGradient".to_string()));
        assert!(refused.contains(&"--SmartThemeBadScript".to_string()));
        assert!(refused.contains(&"--SmartThemeUnmappedAnimation".to_string()));

        // 转换结果应能通过 validate_theme 并可创建。
        let theme = first.get("theme").unwrap().clone();
        create_theme(
            &ws,
            &Json::object(vec![
                ("theme_id", Json::from("silly-rgb")),
                ("name", Json::from("Silly RGB 样本")),
                ("tokens", theme.get("tokens").unwrap().clone()),
            ]),
        )
        .unwrap();
        let validated = validate_theme_tool(
            &ws,
            &Json::object(vec![("theme_id", Json::from("silly-rgb"))]),
        )
        .unwrap();
        assert_eq!(
            validated.get("ok").and_then(Json::as_bool),
            Some(true),
            "validate_theme 应通过：{validated:?}"
        );
        // 解析器边界：越界/缺参/百分比与空白。
        assert_eq!(parse_rgb_color("rgb(0, 0, 0)"), Some("#000000".into()));
        assert_eq!(
            parse_rgb_color("rgba(255, 255, 255, 1)"),
            Some("#FFFFFF".into())
        );
        assert_eq!(
            parse_rgb_color("rgba(10 20 30 / 50%)"),
            Some("#0A141E80".into())
        );
        assert_eq!(parse_rgb_color("rgb(256, 0, 0)"), None);
        assert_eq!(parse_rgb_color("rgba(0,0,0)"), None);
        assert_eq!(parse_rgb_color("rgb(var(--x),0,0)"), None);
        crate::util::remove_dir_best_effort(&dir);
    }
}
