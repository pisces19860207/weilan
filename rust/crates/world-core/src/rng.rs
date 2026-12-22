// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 自研 ChaCha8 与 `WorldRng`（std-only，零第三方依赖）。
//!
//! 布局采用 RFC 8439 的 ChaCha 状态布局（4 个常量字 + 8 个密钥字 + 32 位计数器 + 96 位 nonce），
//! 轮数固定为 8（4 个 double round）。世界随机统一走 `WorldRng::from_context(seed, turn_id, lore_id)`，
//! 同 seed、同输入得到同结果，不在 UI 层随机。
#![forbid(unsafe_code)]

use crate::sha256::Sha256;

/// ChaCha8 流式随机数发生器（64 字节块缓冲）。
#[derive(Debug, Clone)]
pub struct ChaCha8 {
    key: [u32; 8],
    nonce: [u32; 3],
    counter: u32,
    block: [u32; 16],
    index: usize,
}

impl ChaCha8 {
    /// 由 32 字节密钥与 12 字节 nonce 构造；计数器从 0 开始。
    pub fn new(key: [u8; 32], nonce: [u8; 12]) -> Self {
        let mut key_words = [0u32; 8];
        for (i, chunk) in key.chunks_exact(4).enumerate() {
            key_words[i] = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        let mut nonce_words = [0u32; 3];
        for (i, chunk) in nonce.chunks_exact(4).enumerate() {
            nonce_words[i] = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        Self {
            key: key_words,
            nonce: nonce_words,
            counter: 0,
            block: [0; 16],
            index: 16,
        }
    }

    /// 核心块函数：给定密钥、nonce、计数器与轮数（8 或 20），输出 16 个 32 位字。
    pub fn block_words(key: [u32; 8], nonce: [u32; 3], counter: u32, rounds: usize) -> [u32; 16] {
        let mut state = [
            0x6170_7865,
            0x3320_646e,
            0x7962_2d32,
            0x6b20_6574,
            key[0],
            key[1],
            key[2],
            key[3],
            key[4],
            key[5],
            key[6],
            key[7],
            counter,
            nonce[0],
            nonce[1],
            nonce[2],
        ];
        let initial = state;
        debug_assert!(rounds % 2 == 0);
        for _ in 0..(rounds / 2) {
            quarter_round(&mut state, 0, 4, 8, 12);
            quarter_round(&mut state, 1, 5, 9, 13);
            quarter_round(&mut state, 2, 6, 10, 14);
            quarter_round(&mut state, 3, 7, 11, 15);
            quarter_round(&mut state, 0, 5, 10, 15);
            quarter_round(&mut state, 1, 6, 11, 12);
            quarter_round(&mut state, 2, 7, 8, 13);
            quarter_round(&mut state, 3, 4, 9, 14);
        }
        for (word, base) in state.iter_mut().zip(initial) {
            *word = word.wrapping_add(base);
        }
        state
    }

    fn refill(&mut self) {
        let words = Self::block_words(self.key, self.nonce, self.counter, 8);
        self.block = words;
        self.counter = self.counter.wrapping_add(1);
        self.index = 0;
    }

    pub fn next_u32(&mut self) -> u32 {
        if self.index >= 16 {
            self.refill();
        }
        let value = self.block[self.index];
        self.index += 1;
        value
    }

    pub fn next_u64(&mut self) -> u64 {
        let low = u64::from(self.next_u32());
        let high = u64::from(self.next_u32());
        low | (high << 32)
    }

    pub fn fill_bytes(&mut self, out: &mut [u8]) {
        let mut offset = 0;
        while offset < out.len() {
            let word = self.next_u32().to_le_bytes();
            let take = (out.len() - offset).min(4);
            out[offset..offset + take].copy_from_slice(&word[..take]);
            offset += take;
        }
    }
}

#[inline]
fn quarter_round(state: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    state[a] = state[a].wrapping_add(state[b]);
    state[d] ^= state[a];
    state[d] = state[d].rotate_left(16);

    state[c] = state[c].wrapping_add(state[d]);
    state[b] ^= state[c];
    state[b] = state[b].rotate_left(12);

    state[a] = state[a].wrapping_add(state[b]);
    state[d] ^= state[a];
    state[d] = state[d].rotate_left(8);

    state[c] = state[c].wrapping_add(state[d]);
    state[b] ^= state[c];
    state[b] = state[b].rotate_left(7);
}

/// 世界 RNG：由 `seed + 上下文分片` 经 SHA-256 派生 ChaCha8 密钥。
///
/// 口径：`WorldRng::from_context(seed, turn_id, lore_id)` 固定等价于 `derive("weilan-world-rng-v1", &[seed, turn_id, lore_id])`；
/// 同一组输入在任何平台得到同一序列。
#[derive(Debug, Clone)]
pub struct WorldRng {
    inner: ChaCha8,
}

impl WorldRng {
    /// 直接由 32 字节密钥构造（nonce 全 0，计数器从 0 开始）。
    pub fn from_key(key: [u8; 32]) -> Self {
        Self {
            inner: ChaCha8::new(key, [0u8; 12]),
        }
    }

    /// 由领域分隔串 + 长度前缀分片派生密钥，避免 `"ab"+"c"` 与 `"a"+"bc"` 撞种子。
    pub fn derive(domain: &str, parts: &[&str]) -> Self {
        let mut hasher = Sha256::new();
        hasher.update(&(domain.len() as u32).to_le_bytes());
        hasher.update(domain.as_bytes());
        hasher.update(&(parts.len() as u32).to_le_bytes());
        for part in parts {
            hasher.update(&(part.len() as u32).to_le_bytes());
            hasher.update(part.as_bytes());
        }
        Self::from_key(hasher.finish())
    }

    /// 设计稿 §15.4 口径：`world_rng(seed + turn_id + lore_id)`（按有序分片派生）。
    pub fn from_context(seed: &str, turn_id: &str, lore_id: &str) -> Self {
        Self::derive("weilan-world-rng-v1", &[seed, turn_id, lore_id])
    }

    pub fn next_u32(&mut self) -> u32 {
        self.inner.next_u32()
    }

    pub fn next_u64(&mut self) -> u64 {
        self.inner.next_u64()
    }

    pub fn fill_bytes(&mut self, out: &mut [u8]) {
        self.inner.fill_bytes(out)
    }

    /// `[0, 1)` 区间的均匀浮点（53 位精度），用于概率条目掷骰。
    pub fn next_unit_f64(&mut self) -> f64 {
        let bits = self.next_u64() >> 11;
        (bits as f64) * (1.0 / ((1u64 << 53) as f64))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 8439 §2.3.2 ChaCha20 block test vector：验证状态布局与 quarter round 正确。
    #[test]
    fn chacha20_block_matches_rfc8439_vector() {
        // key = 00..1f，nonce = 00 00 00 09 00 00 00 4a 00 00 00 00，按小端拆为字。
        let key_words = [
            0x0302_0100,
            0x0706_0504,
            0x0b0a_0908,
            0x0f0e_0d0c,
            0x1312_1110,
            0x1716_1514,
            0x1b1a_1918,
            0x1f1e_1d1c,
        ];
        let nonce = [0x0900_0000, 0x4a00_0000, 0x0000_0000];
        let words = ChaCha8::block_words(key_words, nonce, 1, 20);
        let expected = [
            0xe4e7_f110,
            0x1559_3bd1,
            0x1fdd_0f50,
            0xc471_20a3,
            0xc7f4_d1c7,
            0x0368_c033,
            0x9aaa_2204,
            0x4e6c_d4c3,
            0x4664_82d2,
            0x09aa_9f07,
            0x05d7_c214,
            0xa202_8bd9,
            0xd19c_12b5,
            0xb94e_16de,
            0xe883_d0cb,
            0x4e3c_50a2,
        ];
        assert_eq!(words, expected);
    }

    #[test]
    fn world_rng_is_deterministic_and_seed_sensitive() {
        let mut a = WorldRng::from_context("seed-A", "turn-1", "lore-1");
        let mut b = WorldRng::from_context("seed-A", "turn-1", "lore-1");
        let mut c = WorldRng::from_context("seed-B", "turn-1", "lore-1");
        let seq_a: Vec<u64> = (0..8).map(|_| a.next_u64()).collect();
        let seq_b: Vec<u64> = (0..8).map(|_| b.next_u64()).collect();
        let seq_c: Vec<u64> = (0..8).map(|_| c.next_u64()).collect();
        assert_eq!(seq_a, seq_b);
        assert_ne!(seq_a, seq_c);
        let mut rng = WorldRng::from_context("seed", "turn", "lore");
        for _ in 0..100 {
            let value = rng.next_unit_f64();
            assert!((0.0..1.0).contains(&value));
        }
    }

    #[test]
    fn derive_separates_parts() {
        let x = WorldRng::derive("d", &["ab", "c"]);
        let y = WorldRng::derive("d", &["a", "bc"]);
        let mut x = x;
        let mut y = y;
        assert_ne!(x.next_u64(), y.next_u64());
    }

    #[test]
    fn chacha8_stream_matches_block_words() {
        let mut key = [0u8; 32];
        for (i, b) in key.iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(3).wrapping_add(1);
        }
        let key_words = [
            u32::from_le_bytes([key[0], key[1], key[2], key[3]]),
            u32::from_le_bytes([key[4], key[5], key[6], key[7]]),
            u32::from_le_bytes([key[8], key[9], key[10], key[11]]),
            u32::from_le_bytes([key[12], key[13], key[14], key[15]]),
            u32::from_le_bytes([key[16], key[17], key[18], key[19]]),
            u32::from_le_bytes([key[20], key[21], key[22], key[23]]),
            u32::from_le_bytes([key[24], key[25], key[26], key[27]]),
            u32::from_le_bytes([key[28], key[29], key[30], key[31]]),
        ];
        let expected = ChaCha8::block_words(key_words, [0, 0, 0], 0, 8);
        let mut rng = ChaCha8::new(key, [0; 12]);
        let actual: Vec<u32> = (0..16).map(|_| rng.next_u32()).collect();
        assert_eq!(actual, expected.to_vec());
        assert_eq!(
            rng.next_u32(),
            ChaCha8::block_words(key_words, [0, 0, 0], 1, 8)[0]
        );
    }
}
