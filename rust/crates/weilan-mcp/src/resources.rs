// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜作者 MCP 的只读规格资源（MCP resources/list 与 resources/read）。
//!
//! 本文件职责：内置只读规格文本、示例卡/主题/关系图与资源清单，按 `weilan://spec/...` URI 返回。
//! 口径：资源只读、内嵌随二进制分发，不访问网络；规格与设计稿 v1.70 §11.46 / §11.47 / §11.50 对齐。
//! 依赖边界：std + world-core。

use crate::McpError;
use world_core::Json;

pub struct ResourceSpec {
    pub uri: &'static str,
    pub name: &'static str,
    pub mime_type: &'static str,
    pub description: &'static str,
    pub text: &'static str,
}

pub const RESOURCES: &[ResourceSpec] = &[
    ResourceSpec {
        uri: "weilan://spec/card-formats",
        name: "V2/V3 卡字段与映射",
        mime_type: "text/markdown",
        description: "V2/V3 角色卡字段去向、PNG 规则、标准微澜卡与导入报告口径",
        text: include_str!("../resources/card-formats.md"),
    },
    ResourceSpec {
        uri: "weilan://spec/card-v2",
        name: "V2 角色卡规范",
        mime_type: "text/markdown",
        description: "chara_card_v2 JSON / PNG chara 字段与映射",
        text: include_str!("../resources/card-formats.md"),
    },
    ResourceSpec {
        uri: "weilan://spec/card-v3",
        name: "V3 角色卡规范",
        mime_type: "text/markdown",
        description: "chara_card_v3 JSON / PNG ccv3 字段、assets 与 group_only_greetings",
        text: include_str!("../resources/card-formats.md"),
    },
    ResourceSpec {
        uri: "weilan://spec/png-card",
        name: "PNG 内嵌卡读取规则",
        mime_type: "text/markdown",
        description: "PNG chara/ccv3 文本块优先级、资源落盘与拒绝路径",
        text: include_str!("../resources/png-card.md"),
    },
    ResourceSpec {
        uri: "weilan://spec/weilan-card",
        name: "标准微澜卡规格",
        mime_type: "text/markdown",
        description: "V2/V3 + weilan.json + .dot 扩展规格与示例",
        text: include_str!("../resources/weilan-card.md"),
    },
    ResourceSpec {
        uri: "weilan://spec/weilan-json-example",
        name: "weilan.json 示例",
        mime_type: "application/json",
        description: "标准微澜卡 weilan.json 最小示例",
        text: include_str!("../resources/weilan.json"),
    },
    ResourceSpec {
        uri: "weilan://spec/graph-dot-example",
        name: "DOT 关系图示例",
        mime_type: "text/vnd.graphviz",
        description: "关系 / 状态机蓝图最小 DOT 示例",
        text: include_str!("../resources/graph-example.dot"),
    },
    ResourceSpec {
        uri: "weilan://spec/lore-entry",
        name: "世界书条目标准（lore-entry.v1）",
        mime_type: "text/markdown",
        description: "条目完整字段说明：group 展示分组、keys/aliases、keysecondary/logic、inclusion_group 运行互斥组、constant/priority/timed/recursion/probability/content 等",
        text: include_str!("../resources/lore-entry.md"),
    },
    ResourceSpec {
        uri: "weilan://spec/lore-classification",
        name: "世界书条目分类规范",
        mime_type: "text/markdown",
        description: "静态设定 / 实体档案 / 规则约束 / 特殊节点 / 氛围描写分类与字段映射（字段标准见 lore-entry）",
        text: include_str!("../resources/lore-classification.md"),
    },
    ResourceSpec {
        uri: "weilan://spec/import-report",
        name: "导入报告格式",
        mime_type: "text/markdown",
        description: "ImportReport 固定字段与解释口径",
        text: include_str!("../resources/import-report.md"),
    },
    ResourceSpec {
        uri: "weilan://spec/lint-rules",
        name: "作者侧 Lint 规则",
        mime_type: "text/markdown",
        description: "世界书 lint 稳定 code 与校验复用边界",
        text: include_str!("../resources/lint-rules.md"),
    },
    ResourceSpec {
        uri: "weilan://spec/theme",
        name: "主题包规范",
        mime_type: "text/markdown",
        description: "theme.json 字段、token 分区、资源白名单与体积上限",
        text: include_str!("../resources/theme-spec.md"),
    },
    ResourceSpec {
        uri: "weilan://spec/theme-example",
        name: "主题包示例",
        mime_type: "application/json",
        description: "最小主题包 theme.json 示例",
        text: include_str!("../resources/theme-example.json"),
    },
    ResourceSpec {
        uri: "weilan://spec/silly-theme-conversion",
        name: "Silly 主题转换规则",
        mime_type: "text/markdown",
        description: "可提取变量、映射表与不支持字段说明",
        text: include_str!("../resources/silly-theme-conversion.md"),
    },
    ResourceSpec {
        uri: "weilan://spec/web-platform",
        name: "网络平台制卡数据规格",
        mime_type: "text/markdown",
        description: "网络平台世界书导出 profile（WebPlatformBook）、变量四件（WebPlatformVars）与条目展示分组/运行期互斥组口径",
        text: include_str!("../resources/web-platform.md"),
    },
    ResourceSpec {
        uri: "weilan://spec/web-configurator",
        name: "网络平台 HTML 配置器导入口径",
        mime_type: "text/markdown",
        description: "只读抽取 HTML 配置器字段表/组合控件/固定文本模板/预设数据，Persona 映射建议与变量绑定校验报告字段",
        text: include_str!("../resources/web-configurator.md"),
    },
];

pub fn list_resources() -> Json {
    Json::Array(
        RESOURCES
            .iter()
            .map(|r| {
                Json::object(vec![
                    ("uri", Json::from(r.uri)),
                    ("name", Json::from(r.name)),
                    ("description", Json::from(r.description)),
                    ("mimeType", Json::from(r.mime_type)),
                ])
            })
            .collect(),
    )
}

pub fn read_resource(uri: &str) -> Result<Json, McpError> {
    let spec = RESOURCES
        .iter()
        .find(|r| r.uri == uri)
        .ok_or_else(|| McpError::new("RESOURCE_NOT_FOUND", format!("未找到资源：{uri}")))?;
    Ok(Json::object(vec![(
        "contents",
        Json::Array(vec![Json::object(vec![
            ("uri", Json::from(spec.uri)),
            ("mimeType", Json::from(spec.mime_type)),
            ("text", Json::from(spec.text)),
        ])]),
    )]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resource_list_and_read_cover_required_specs() {
        let list = list_resources();
        let items = list.as_array().unwrap();
        assert!(items.len() >= 10);
        for uri in [
            "weilan://spec/card-formats",
            "weilan://spec/png-card",
            "weilan://spec/weilan-card",
            "weilan://spec/lore-entry",
            "weilan://spec/lore-classification",
            "weilan://spec/import-report",
            "weilan://spec/lint-rules",
            "weilan://spec/theme",
            "weilan://spec/theme-example",
            "weilan://spec/web-platform",
            "weilan://spec/web-configurator",
        ] {
            let read = read_resource(uri).unwrap();
            let contents = read.get("contents").and_then(Json::as_array).unwrap();
            let text = contents[0].get("text").and_then(Json::as_str).unwrap();
            assert!(!text.trim().is_empty(), "资源 {uri} 不应为空");
        }
        let lore_entry = read_resource("weilan://spec/lore-entry").unwrap();
        let lore_entry_text = lore_entry
            .get("contents")
            .and_then(Json::as_array)
            .and_then(|items| items.first())
            .and_then(|item| item.get("text"))
            .and_then(Json::as_str)
            .unwrap();
        for field in [
            "group",
            "inclusion_group",
            "keys",
            "aliases",
            "keysecondary",
            "logic",
            "conditions",
            "priority",
            "timed",
            "recursion",
            "probability",
            "content",
            "constant",
        ] {
            assert!(
                lore_entry_text.contains(field),
                "lore-entry 标准说明缺少字段：{field}"
            );
        }
        assert!(lore_entry_text.contains("展示分组"));
        assert!(lore_entry_text.contains("运行期互斥组"));
        assert!(lore_entry_text.contains("未分组"));

        let web_configurator = read_resource("weilan://spec/web-configurator").unwrap();
        let web_configurator_text = web_configurator
            .get("contents")
            .and_then(Json::as_array)
            .and_then(|items| items.first())
            .and_then(|item| item.get("text"))
            .and_then(Json::as_str)
            .unwrap();
        for needle in [
            "import_web_configurator",
            "draft_persona",
            "configurator_fields",
            "preview_template",
            "presets",
            "missing",
            "undefined",
            "unused",
            "type_mismatch",
        ] {
            assert!(
                web_configurator_text.contains(needle),
                "web-configurator 规格缺少：{needle}"
            );
        }

        let web_platform = read_resource("weilan://spec/web-platform").unwrap();
        let web_platform_text = web_platform
            .get("contents")
            .and_then(Json::as_array)
            .and_then(|items| items.first())
            .and_then(|item| item.get("text"))
            .and_then(Json::as_str)
            .unwrap();
        for token in [
            "group",
            "inclusion_group",
            "展示分组",
            "运行期互斥组",
            "1000",
            "20000",
            "whole_package",
            "裸数组",
            "ai_variable_json",
            "ai_variable_template",
            "ai_variable_prompt",
            "extend.ai_variable_enabled",
            "Handlebars",
            "export_web_book",
            "check_web_vars",
        ] {
            assert!(
                web_platform_text.contains(token),
                "web-platform 资源缺少说明：{token}"
            );
        }
        assert!(read_resource("weilan://spec/unknown").is_err());
    }
}
