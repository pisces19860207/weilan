// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 自研 PNG 文本块解析（只读块结构，不要求解码像素，std-only，零第三方依赖）。
//!
//! 校验 PNG 签名、逐块校验 CRC32（IEEE），提取 `tEXt` 块（`chara` / `ccv3` 等）。
//! 原图字节由调用方原样复制到 `assets/<card_id>/`，本模块不修改像素数据。
#![forbid(unsafe_code)]

use crate::base64::decode_base64;

pub const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
/// 单块长度上限（防御异常/恶意 PNG）。
pub const MAX_CHUNK_LEN: usize = 64 * 1024 * 1024;

/// 一个 `tEXt` 文本块。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PngTextBlock {
    pub keyword: String,
    pub text: String,
}

/// PNG 解析结果（只包含导入所需信息）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PngInfo {
    pub width: u32,
    pub height: u32,
    pub text_blocks: Vec<PngTextBlock>,
    pub chunk_count: usize,
}

/// IEEE 802.3 CRC-32（PNG 块校验用）。
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

/// 解析 PNG 全部块并提取 tEXt 文本块；CRC 不匹配或结构非法返回错误。
pub fn parse_png(bytes: &[u8]) -> Result<PngInfo, String> {
    if bytes.len() < PNG_SIGNATURE.len() || bytes[..8] != PNG_SIGNATURE {
        return Err("不是合法 PNG（签名不匹配）".to_string());
    }
    let mut offset = 8usize;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut saw_ihdr = false;
    let mut saw_iend = false;
    let mut text_blocks = Vec::new();
    let mut chunk_count = 0usize;

    while offset < bytes.len() {
        if offset + 12 > bytes.len() {
            return Err(format!("PNG 块头被截断（偏移 {offset}）"));
        }
        let length = u32::from_be_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ]) as usize;
        if length > MAX_CHUNK_LEN {
            return Err(format!("PNG 块过大（{length} 字节）"));
        }
        let chunk_type = &bytes[offset + 4..offset + 8];
        let data_start = offset + 8;
        let data_end = data_start
            .checked_add(length)
            .ok_or_else(|| "PNG 块长度溢出".to_string())?;
        if data_end + 4 > bytes.len() {
            return Err(format!("PNG 块数据被截断（偏移 {offset}）"));
        }
        let expected_crc = u32::from_be_bytes([
            bytes[data_end],
            bytes[data_end + 1],
            bytes[data_end + 2],
            bytes[data_end + 3],
        ]);
        let actual_crc = crc32(&bytes[offset + 4..data_end]);
        if actual_crc != expected_crc {
            return Err(format!(
                "PNG 块 {} CRC 校验失败（期望 {expected_crc:08x}，实际 {actual_crc:08x}）",
                String::from_utf8_lossy(chunk_type)
            ));
        }
        let data = &bytes[data_start..data_end];
        match chunk_type {
            b"IHDR" => {
                if chunk_count != 0 || data.len() != 13 {
                    return Err("PNG IHDR 块位置或长度非法".to_string());
                }
                width = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
                height = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
                saw_ihdr = true;
            }
            b"tEXt" => {
                if let Some(nul) = data.iter().position(|&b| b == 0) {
                    let keyword = String::from_utf8_lossy(&data[..nul]).to_string();
                    let text = String::from_utf8_lossy(&data[nul + 1..]).to_string();
                    text_blocks.push(PngTextBlock { keyword, text });
                } else {
                    return Err("PNG tEXt 块缺少关键字分隔符".to_string());
                }
            }
            b"IEND" => {
                saw_iend = true;
                chunk_count += 1;
                break;
            }
            _ => {}
        }
        chunk_count += 1;
        if !saw_ihdr {
            return Err("PNG 首块必须是 IHDR".to_string());
        }
        offset = data_end + 4;
    }

    if !saw_ihdr || !saw_iend {
        return Err("PNG 缺少 IHDR 或 IEND 块".to_string());
    }
    Ok(PngInfo {
        width,
        height,
        text_blocks,
        chunk_count,
    })
}

/// 在 tEXt 块中按关键字（大小写不敏感）查找文本块。
pub fn find_text_block<'a>(info: &'a PngInfo, keyword: &str) -> Option<&'a PngTextBlock> {
    info.text_blocks
        .iter()
        .find(|block| block.keyword.eq_ignore_ascii_case(keyword))
}

fn push_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_input = Vec::with_capacity(4 + data.len());
    crc_input.extend_from_slice(kind);
    crc_input.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
}

fn adler32(data: &[u8]) -> u32 {
    let mut a = 1u32;
    let mut b = 0u32;
    for &byte in data {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

/// 生成 1×1 占位 PNG，并写入给定 `tEXt` 文本块（key=value，关键字不得含 NUL）。
/// 自研零依赖编码：IHDR + 单个 stored-deflate IDAT + tEXt + IEND。
pub fn make_minimal_png_with_text(blocks: &[(&str, &str)]) -> Vec<u8> {
    let mut out = Vec::from(PNG_SIGNATURE.as_slice());
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&1u32.to_be_bytes());
    ihdr.extend_from_slice(&1u32.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    push_chunk(&mut out, b"IHDR", &ihdr);

    // 1×1 RGB：filter=0 + 3 字节暖纸色像素。
    let raw_pixels = [0u8, 0xf4, 0xef, 0xe4];
    let mut zlib = Vec::new();
    zlib.extend_from_slice(&[0x78, 0x01]); // zlib header (no compression preset)
    zlib.push(0x01); // final stored block
    let len = raw_pixels.len() as u16;
    zlib.extend_from_slice(&len.to_le_bytes());
    zlib.extend_from_slice(&(!len).to_le_bytes());
    zlib.extend_from_slice(&raw_pixels);
    zlib.extend_from_slice(&adler32(&raw_pixels).to_be_bytes());
    push_chunk(&mut out, b"IDAT", &zlib);

    for (keyword, text) in blocks {
        let mut data = Vec::from(keyword.as_bytes());
        data.push(0);
        data.extend_from_slice(text.as_bytes());
        push_chunk(&mut out, b"tEXt", &data);
    }
    push_chunk(&mut out, b"IEND", &[]);
    out
}

/// 从文本块中解码 Base64 JSON 文本（不解码 JSON，调用方再解析）。
pub fn decode_text_block_json(block: &PngTextBlock) -> Result<String, String> {
    let bytes = decode_base64(&block.text)
        .map_err(|err| format!("PNG tEXt 块 {} 的 Base64 非法：{err}", block.keyword))?;
    String::from_utf8(bytes)
        .map_err(|_| format!("PNG tEXt 块 {} 解码后不是合法 UTF-8", block.keyword))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base64::encode_base64;

    fn make_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        let mut crc_input = Vec::from(kind.as_slice());
        crc_input.extend_from_slice(data);
        out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
        out
    }

    fn make_png(text_blocks: &[(&str, &str)]) -> Vec<u8> {
        let mut out = Vec::from(PNG_SIGNATURE.as_slice());
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&1u32.to_be_bytes());
        ihdr.extend_from_slice(&1u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
        out.extend_from_slice(&make_chunk(b"IHDR", &ihdr));
        for (keyword, text) in text_blocks {
            let mut data = Vec::from(keyword.as_bytes());
            data.push(0);
            data.extend_from_slice(text.as_bytes());
            out.extend_from_slice(&make_chunk(b"tEXt", &data));
        }
        out.extend_from_slice(&make_chunk(b"IEND", &[]));
        out
    }

    #[test]
    fn crc32_matches_known_vector() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn parses_png_text_blocks_and_rejects_bad_crc() {
        let card = encode_base64(br#"{"spec":"chara_card_v2"}"#);
        let png = make_png(&[("chara", &card), ("Comment", "hello")]);
        let info = parse_png(&png).expect("PNG 应可解析");
        assert_eq!(info.width, 1);
        assert_eq!(info.height, 1);
        assert_eq!(info.text_blocks.len(), 2);
        let block = find_text_block(&info, "chara").expect("chara 块");
        assert_eq!(
            decode_text_block_json(block).expect("解码"),
            r#"{"spec":"chara_card_v2"}"#
        );

        let mut broken = png.clone();
        let last = broken.len() - 1;
        broken[last] ^= 0xff;
        assert!(parse_png(&broken).is_err(), "CRC 破坏必须报错");
        assert!(parse_png(b"not a png").is_err());
    }
}
