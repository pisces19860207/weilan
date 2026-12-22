// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 自研 Base64 解码/编码（标准字母表，std-only，零第三方依赖）。
//!
//! 用于解析 PNG `tEXt` 中的 `chara` / `ccv3` 文本块与 V3 资产 `data:*;base64,...`。
#![forbid(unsafe_code)]

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn value_of(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// 解码标准 Base64；忽略 ASCII 空白，严格要求 4 的倍数与正确填充。
pub fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    let bytes: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    if bytes.len() % 4 != 0 {
        return Err(format!("Base64 长度不是 4 的倍数（{}）", bytes.len()));
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    let chunks = bytes.len() / 4;
    for (chunk_index, chunk) in bytes.chunks_exact(4).enumerate() {
        let is_last = chunk_index + 1 == chunks;
        let pad = if chunk[2] == b'=' && chunk[3] == b'=' {
            2
        } else if chunk[3] == b'=' {
            1
        } else {
            0
        };
        if pad > 0 && !is_last {
            return Err("Base64 填充符只能出现在末尾".to_string());
        }
        let v0 = value_of(chunk[0]).ok_or_else(|| "Base64 含非法字符".to_string())?;
        let v1 = value_of(chunk[1]).ok_or_else(|| "Base64 含非法字符".to_string())?;
        let v2 = if pad == 2 {
            0
        } else {
            value_of(chunk[2]).ok_or_else(|| "Base64 含非法字符".to_string())?
        };
        let v3 = if pad >= 1 {
            0
        } else {
            value_of(chunk[3]).ok_or_else(|| "Base64 含非法字符".to_string())?
        };
        let triple =
            (u32::from(v0) << 18) | (u32::from(v1) << 12) | (u32::from(v2) << 6) | u32::from(v3);
        out.push(((triple >> 16) & 0xff) as u8);
        if pad < 2 {
            out.push(((triple >> 8) & 0xff) as u8);
        }
        if pad == 0 {
            out.push((triple & 0xff) as u8);
        }
        if pad == 2 && (v1 & 0x0f) != 0 {
            return Err("Base64 末尾填充位非零".to_string());
        }
        if pad == 1 && (v2 & 0x03) != 0 {
            return Err("Base64 末尾填充位非零".to_string());
        }
    }
    Ok(out)
}

/// 标准 Base64 编码（带 `=` 填充，无换行）。
pub fn encode_base64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        let triple = (u32::from(b0) << 16) | (u32::from(b1) << 8) | u32::from(b2);
        out.push(ALPHABET[((triple >> 18) & 0x3f) as usize] as char);
        out.push(ALPHABET[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_rfc4648_vectors() {
        assert_eq!(decode_base64("").expect("空"), b"");
        assert_eq!(decode_base64("Zg==").expect("Zg"), b"f");
        assert_eq!(decode_base64("Zm8=").expect("Zm8"), b"fo");
        assert_eq!(decode_base64("Zm9v").expect("Zm9v"), b"foo");
        assert_eq!(decode_base64("Zm9vYmFy").expect("Zm9vYmFy"), b"foobar");
        assert_eq!(
            decode_base64("5Lit5paH").expect("中文 UTF-8"),
            "中文".as_bytes()
        );
        assert_eq!(decode_base64(" Zm9v\nYmFy ").expect("空白"), b"foobar");
    }

    #[test]
    fn rejects_malformed_base64() {
        for bad in ["A", "Zg", "Zg=", "====", "Zg==Zg==", "Zm9!", "Zm8=="] {
            assert!(decode_base64(bad).is_err(), "应拒绝：{bad}");
        }
    }

    #[test]
    fn encode_decode_roundtrip() {
        for data in [
            &b""[..],
            b"a",
            b"ab",
            b"abc",
            b"weilan",
            "中文测试".as_bytes(),
        ] {
            let encoded = encode_base64(data);
            assert_eq!(decode_base64(&encoded).expect("roundtrip"), data);
        }
    }
}
