// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! S9：原样例《序列公路 · 玩家信息》的 HTML 配置器抽取回归。
#![forbid(unsafe_code)]

use world_card::web_configurator::import_html;
use world_core::Json;

const SAMPLE: &str = include_str!("../../../../spec/fixtures/web_configurator_serial_highway.html");

fn field<'a>(result: &'a Json, id: &str) -> &'a Json {
    result
        .get("configurator_fields")
        .and_then(Json::as_array)
        .unwrap()
        .iter()
        .find(|field| field.get("id").and_then(Json::as_str) == Some(id))
        .unwrap_or_else(|| panic!("missing field {id}"))
}

#[test]
fn serial_highway_sample_extracts_every_form_field_and_composite() {
    let original = SAMPLE.to_string();
    let result = import_html(SAMPLE, None).unwrap();
    assert_eq!(SAMPLE, original, "输入 HTML 文本不得被改写");

    let summary = result.get("report").and_then(|r| r.get("summary")).unwrap();
    assert_eq!(summary.get("input").and_then(Json::as_u64), Some(13));
    assert_eq!(summary.get("select").and_then(Json::as_u64), Some(6));
    assert_eq!(summary.get("textarea").and_then(Json::as_u64), Some(5));
    assert_eq!(summary.get("composite").and_then(Json::as_u64), Some(3));
    assert_eq!(
        summary.get("configurator_fields").and_then(Json::as_u64),
        Some(27)
    );
    assert_eq!(
        summary.get("options_total").and_then(Json::as_u64),
        Some(74)
    );
    assert_eq!(summary.get("presets").and_then(Json::as_u64), Some(18));
    assert_eq!(
        summary.get("preview_templates").and_then(Json::as_u64),
        Some(1)
    );
    assert_eq!(
        summary.get("html_modified").and_then(Json::as_bool),
        Some(false)
    );

    let name = field(&result, "charName");
    assert_eq!(
        name.get("label").and_then(Json::as_str),
        Some("姓名 / 代号")
    );
    assert_eq!(name.get("required").and_then(Json::as_bool), Some(true));
    assert_eq!(
        name.get("placeholder").and_then(Json::as_str),
        Some("例：陈野 / 野子 / 车队里的代号")
    );

    let age = field(&result, "charAge");
    assert_eq!(age.get("label").and_then(Json::as_str), Some("年龄外观"));
    assert_eq!(age.get("required").and_then(Json::as_bool), Some(true));

    let gender = field(&result, "charGender");
    assert_eq!(gender.get("label").and_then(Json::as_str), Some("性别"));
    let gender_options = gender.get("options").and_then(Json::as_array).unwrap();
    assert_eq!(gender_options.len(), 4);
    assert_eq!(
        gender_options[1].get("value").and_then(Json::as_str),
        Some("男")
    );

    let sequence = field(&result, "charSequence");
    assert_eq!(sequence.get("required").and_then(Json::as_bool), Some(true));
    let sequence_options = sequence.get("options").and_then(Json::as_array).unwrap();
    assert_eq!(sequence_options.len(), 19);
    assert_eq!(
        sequence_options[2].get("group").and_then(Json::as_str),
        Some("战斗序列")
    );

    let fleet_role = field(&result, "fleet-role");
    assert_eq!(
        fleet_role.get("default_value").and_then(Json::as_str),
        Some("队长")
    );

    let personality = field(&result, "personality-tags");
    assert_eq!(
        personality.get("type").and_then(Json::as_str),
        Some("chips")
    );
    assert_eq!(
        personality.get("label").and_then(Json::as_str),
        Some("性格底色（点击选择）")
    );
    let personality_values = personality
        .get("options")
        .and_then(Json::as_array)
        .unwrap()
        .iter()
        .map(|option| option.get("value").and_then(Json::as_str).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(personality_values.len(), 9);
    assert_eq!(personality_values[0], "谨慎");
    assert_eq!(personality_values[8], "孤僻");

    let skills = field(&result, "skill-list");
    assert_eq!(skills.get("type").and_then(Json::as_str), Some("list"));
    let skill_options = skills.get("options").and_then(Json::as_array).unwrap();
    assert_eq!(skill_options.len(), 8);
    assert_eq!(
        skill_options[0].get("value").and_then(Json::as_str),
        Some("塔罗占卜")
    );
    assert_eq!(
        skill_options[0].get("description").and_then(Json::as_str),
        Some("初级，能模糊感知危险方向")
    );

    let stories = field(&result, "story-grid");
    assert_eq!(stories.get("type").and_then(Json::as_str), Some("cards"));
    assert_eq!(stories.get("required").and_then(Json::as_bool), Some(true));
    assert_eq!(
        stories.get("label").and_then(Json::as_str),
        Some("起源事件（选择一个主要起点）")
    );
    let story_options = stories.get("options").and_then(Json::as_array).unwrap();
    assert_eq!(story_options.len(), 4);
    let story_values = story_options
        .iter()
        .map(|option| option.get("value").and_then(Json::as_str).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        story_values,
        vec!["system", "sequence", "convoy", "revenge"]
    );
    assert_eq!(
        story_options[0].get("label").and_then(Json::as_str),
        Some("系统觉醒")
    );
    assert_eq!(
        story_options[0].get("name").and_then(Json::as_str),
        Some("升级万物")
    );
    assert!(
        story_options[0]
            .get("description")
            .and_then(Json::as_str)
            .is_some_and(|text| text.contains("升级系统"))
    );
    let extra = story_options[0].get("extra").unwrap();
    assert_eq!(extra.get("icon").and_then(Json::as_str), Some("⚙️"));
    assert!(
        extra
            .get("meta")
            .and_then(Json::as_str)
            .is_some_and(|text| text.contains("物资升级流"))
    );
}

#[test]
fn serial_highway_sample_keeps_preview_template_presets_and_drops_ui_shell() {
    let result = import_html(SAMPLE, None).unwrap();
    let templates = result
        .get("preview_template")
        .and_then(Json::as_array)
        .unwrap();
    assert_eq!(templates.len(), 1);
    assert_eq!(
        templates[0].get("name").and_then(Json::as_str),
        Some("generatePreview")
    );
    let source = templates[0].get("source").and_then(Json::as_str).unwrap();
    assert!(source.contains("【序列公路 · 玩家信息】"));
    assert!(source.contains("第一铁律：不要掉队。"));
    assert!(SAMPLE.contains(source), "固定模板必须逐字取自原 HTML");

    let presets = result.get("presets").and_then(Json::as_array).unwrap();
    assert_eq!(presets.len(), 18);
    let names = presets
        .iter()
        .map(|preset| preset.get("name").and_then(Json::as_str).unwrap())
        .collect::<Vec<_>>();
    assert!(names.contains(&"PERSONALITY_PRESETS"));
    assert!(names.contains(&"STORIES"));
    assert!(names.contains(&"RANDOM_SKILLS"));
    assert!(names.contains(&"RANDOM_ORIGIN_SUPPLEMENTS"));
    let stories = presets
        .iter()
        .find(|preset| preset.get("name").and_then(Json::as_str) == Some("STORIES"))
        .unwrap();
    assert_eq!(
        stories.get("value").and_then(Json::as_array).map(Vec::len),
        Some(4)
    );

    let report = result.get("report").unwrap();
    let dynamic = report
        .get("unparsed_dynamic_logic")
        .and_then(Json::as_array)
        .unwrap();
    assert_eq!(dynamic.len(), 1);
    assert_eq!(
        dynamic[0].get("kind").and_then(Json::as_str),
        Some("script_block")
    );
    assert_eq!(
        dynamic[0].get("dropped").and_then(Json::as_bool),
        Some(true)
    );
    let dropped = dynamic[0]
        .get("dropped_functions")
        .and_then(Json::as_array)
        .unwrap()
        .iter()
        .filter_map(Json::as_str)
        .collect::<Vec<_>>();
    assert!(dropped.contains(&"randomGenerate"));
    assert!(dropped.contains(&"goToStep"));
    assert!(!dropped.contains(&"generatePreview"));
    let preserved = dynamic[0]
        .get("preserved_templates")
        .and_then(Json::as_array)
        .unwrap();
    assert_eq!(preserved.len(), 1);
    assert_eq!(preserved[0].as_str(), Some("generatePreview"));

    let draft = result.get("draft_persona").unwrap();
    assert_eq!(
        draft.get("status").and_then(Json::as_str),
        Some("draft_requires_review")
    );
    assert_eq!(
        draft.get("requires_human_review").and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        draft
            .get("persona")
            .and_then(|persona| persona.get("meta"))
            .and_then(|meta| meta.get("applied_to_save"))
            .and_then(Json::as_bool),
        Some(false)
    );
}
