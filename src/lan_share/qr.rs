//! 纯 Rust ISO/IEC 18004 QR 码编码器（Byte 模式，纠错等级 M，支持 Version 1..=8，最长 152 字节 UTF-8）。
//! 零外部依赖，跨 Windows / Linux 通用。

use eframe::egui::{self, Color32, Pos2, Rect, Vec2};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QrMatrix {
    pub size: usize,
    pub modules: Vec<bool>,
}

fn mark_func(base: &mut [bool], is_func: &mut [bool], size: usize, x: usize, y: usize, val: bool) {
    let idx = y * size + x;
    base[idx] = val;
    is_func[idx] = true;
}

impl QrMatrix {
    pub fn encode(data: &[u8]) -> Option<Self> {
        let spec = SPECS.iter().find(|s| data.len() <= s.max_bytes)?;
        let size = 17 + 4 * spec.version;
        let codewords = build_codewords(data, spec);

        let mut base = vec![false; size * size];
        let mut is_func = vec![false; size * size];

        // 3 个定位图形（含 1 模块白边分隔符）
        for &(ox, oy) in &[(0usize, 0usize), (size - 7, 0), (0, size - 7)] {
            for dy in -1isize..=7 {
                for dx in -1isize..=7 {
                    let px = ox as isize + dx;
                    let py = oy as isize + dy;
                    if px < 0 || py < 0 || px >= size as isize || py >= size as isize {
                        continue;
                    }
                    let in_box = (0..=6).contains(&dx) && (0..=6).contains(&dy);
                    let dark = in_box
                        && (dx == 0
                            || dx == 6
                            || dy == 0
                            || dy == 6
                            || ((2..=4).contains(&dx) && (2..=4).contains(&dy)));
                    mark_func(&mut base, &mut is_func, size, px as usize, py as usize, dark);
                }
            }
        }

        // 定位点间的时序图形
        for i in 8..size - 8 {
            let dark = i % 2 == 0;
            if !is_func[6 * size + i] {
                mark_func(&mut base, &mut is_func, size, i, 6, dark);
            }
            if !is_func[i * size + 6] {
                mark_func(&mut base, &mut is_func, size, 6, i, dark);
            }
        }

        // 校正图形（Version 2..=8）
        for &ay in spec.align {
            for &ax in spec.align {
                if (ax <= 8 && ay <= 8)
                    || (ax <= 8 && ay >= size - 8)
                    || (ax >= size - 8 && ay <= 8)
                {
                    continue;
                }
                for dy in -2isize..=2 {
                    for dx in -2isize..=2 {
                        let px = (ax as isize + dx) as usize;
                        let py = (ay as isize + dy) as usize;
                        let dark = dx.abs() == 2 || dy.abs() == 2 || (dx == 0 && dy == 0);
                        mark_func(&mut base, &mut is_func, size, px, py, dark);
                    }
                }
            }
        }

        // 暗模块
        mark_func(&mut base, &mut is_func, size, 8, 4 * spec.version + 9, true);

        // 预留格式信息区
        for i in 0..=8 {
            if !is_func[8 * size + i] {
                mark_func(&mut base, &mut is_func, size, i, 8, false);
            }
            if !is_func[i * size + 8] {
                mark_func(&mut base, &mut is_func, size, 8, i, false);
            }
        }
        for i in 0..8 {
            mark_func(&mut base, &mut is_func, size, size - 1 - i, 8, false);
        }
        for i in 0..7 {
            mark_func(&mut base, &mut is_func, size, 8, size - 1 - i, false);
        }

        // Version 7..=8 版本信息区
        if spec.version >= 7 {
            let vbits = bch_version(spec.version as u32);
            for i in 0..18 {
                let dark = ((vbits >> i) & 1) != 0;
                let a = i / 3;
                let b = size - 11 + (i % 3);
                mark_func(&mut base, &mut is_func, size, a, b, dark);
                mark_func(&mut base, &mut is_func, size, b, a, dark);
            }
        }

        // 之字形填充数据与纠错码字
        let total_bits = codewords.len() * 8;
        let mut bit_idx = 0usize;
        let mut right = size as isize - 1;
        let mut upward = true;
        while right >= 1 {
            if right == 6 {
                right -= 1;
            }
            for step in 0..size {
                let y = if upward { size - 1 - step } else { step };
                for j in 0..2 {
                    let x = (right - j) as usize;
                    let idx = y * size + x;
                    if !is_func[idx] {
                        let bit = if bit_idx < total_bits {
                            ((codewords[bit_idx / 8] >> (7 - (bit_idx % 8))) & 1) != 0
                        } else {
                            false
                        };
                        base[idx] = bit;
                        bit_idx += 1;
                    }
                }
            }
            upward = !upward;
            right -= 2;
        }

        // 在 8 种掩模中挑选罚分最低者
        let mut best_score = u32::MAX;
        let mut best_modules = Vec::new();
        for mask in 0u8..8 {
            let mut candidate = base.clone();
            for y in 0..size {
                for x in 0..size {
                    let idx = y * size + x;
                    if !is_func[idx] && mask_bit(mask, x, y) {
                        candidate[idx] = !candidate[idx];
                    }
                }
            }
            apply_format_info(&mut candidate, size, mask);
            let score = penalty_score(&candidate, size);
            if score < best_score {
                best_score = score;
                best_modules = candidate;
            }
        }

        Some(Self {
            size,
            modules: best_modules,
        })
    }

    pub fn get(&self, x: usize, y: usize) -> bool {
        if x >= self.size || y >= self.size {
            return false;
        }
        self.modules[y * self.size + x]
    }
}

/// 在 egui 画布上绘制像素对齐、带静音白边的高对比度 QR 码卡片。
pub fn paint_qr(
    painter: &egui::Painter,
    rect: Rect,
    qr: &QrMatrix,
    fg: Color32,
    bg: Color32,
    rounding: f32,
) {
    painter.rect_filled(rect, rounding, bg);
    let quiet = 2.0_f32;
    let total = qr.size as f32 + quiet * 2.0;
    let side = rect.width().min(rect.height());
    let cell = (side / total).max(1.0);
    let draw_side = cell * total;
    let ox = rect.center().x - draw_side * 0.5 + quiet * cell;
    let oy = rect.center().y - draw_side * 0.5 + quiet * cell;

    for y in 0..qr.size {
        let mut x = 0usize;
        while x < qr.size {
            if !qr.get(x, y) {
                x += 1;
                continue;
            }
            let x0 = x;
            while x < qr.size && qr.get(x, y) {
                x += 1;
            }
            // 按行合并连续暗模块，减少 draw call 并杜绝抗锯齿白缝。
            let r = Rect::from_min_max(
                Pos2::new(ox + x0 as f32 * cell, oy + y as f32 * cell),
                Pos2::new(ox + x as f32 * cell, oy + (y + 1) as f32 * cell),
            );
            painter.rect_filled(r.expand(0.05), 0.0, fg);
        }
    }
    let _ = Vec2::ZERO;
}

struct VersionSpec {
    version: usize,
    max_bytes: usize,
    data_codewords: usize,
    ec_per_block: usize,
    g1_blocks: usize,
    g1_data: usize,
    g2_blocks: usize,
    g2_data: usize,
    align: &'static [usize],
}

// ISO/IEC 18004 EC Level M (00), Versions 1..=8
const SPECS: [VersionSpec; 8] = [
    VersionSpec {
        version: 1,
        max_bytes: 14,
        data_codewords: 16,
        ec_per_block: 10,
        g1_blocks: 1,
        g1_data: 16,
        g2_blocks: 0,
        g2_data: 0,
        align: &[],
    },
    VersionSpec {
        version: 2,
        max_bytes: 26,
        data_codewords: 28,
        ec_per_block: 16,
        g1_blocks: 1,
        g1_data: 28,
        g2_blocks: 0,
        g2_data: 0,
        align: &[6, 18],
    },
    VersionSpec {
        version: 3,
        max_bytes: 42,
        data_codewords: 44,
        ec_per_block: 26,
        g1_blocks: 1,
        g1_data: 44,
        g2_blocks: 0,
        g2_data: 0,
        align: &[6, 22],
    },
    VersionSpec {
        version: 4,
        max_bytes: 62,
        data_codewords: 64,
        ec_per_block: 18,
        g1_blocks: 2,
        g1_data: 32,
        g2_blocks: 0,
        g2_data: 0,
        align: &[6, 26],
    },
    VersionSpec {
        version: 5,
        max_bytes: 84,
        data_codewords: 86,
        ec_per_block: 24,
        g1_blocks: 2,
        g1_data: 43,
        g2_blocks: 0,
        g2_data: 0,
        align: &[6, 30],
    },
    VersionSpec {
        version: 6,
        max_bytes: 106,
        data_codewords: 108,
        ec_per_block: 16,
        g1_blocks: 4,
        g1_data: 27,
        g2_blocks: 0,
        g2_data: 0,
        align: &[6, 34],
    },
    VersionSpec {
        version: 7,
        max_bytes: 122,
        data_codewords: 124,
        ec_per_block: 18,
        g1_blocks: 4,
        g1_data: 31,
        g2_blocks: 0,
        g2_data: 0,
        align: &[6, 22, 38],
    },
    VersionSpec {
        version: 8,
        max_bytes: 152,
        data_codewords: 154,
        ec_per_block: 22,
        g1_blocks: 2,
        g1_data: 38,
        g2_blocks: 2,
        g2_data: 39,
        align: &[6, 24, 42],
    },
];

fn build_codewords(data: &[u8], spec: &VersionSpec) -> Vec<u8> {
    let mut bits = Vec::with_capacity(spec.data_codewords * 8);
    let push_bits = |buf: &mut Vec<bool>, val: u32, count: usize| {
        for i in (0..count).rev() {
            buf.push(((val >> i) & 1) != 0);
        }
    };
    // Byte mode indicator: 0100
    push_bits(&mut bits, 0b0100, 4);
    // Version 1..=9 byte count is 8 bits
    push_bits(&mut bits, data.len() as u32, 8);
    for &b in data {
        push_bits(&mut bits, b as u32, 8);
    }
    let cap_bits = spec.data_codewords * 8;
    let term = (cap_bits - bits.len()).min(4);
    push_bits(&mut bits, 0, term);
    while bits.len() % 8 != 0 {
        bits.push(false);
    }

    let mut data_cw = Vec::with_capacity(spec.data_codewords);
    for chunk in bits.chunks(8) {
        let mut byte = 0u8;
        for &b in chunk {
            byte = (byte << 1) | u8::from(b);
        }
        data_cw.push(byte);
    }
    let mut pad_idx = 0usize;
    while data_cw.len() < spec.data_codewords {
        data_cw.push(if pad_idx % 2 == 0 { 0xEC } else { 0x11 });
        pad_idx += 1;
    }

    // 分块并计算 Reed-Solomon 纠错码字
    let mut data_blocks = Vec::with_capacity(spec.g1_blocks + spec.g2_blocks);
    let mut ec_blocks = Vec::with_capacity(spec.g1_blocks + spec.g2_blocks);
    let gen = rs_generator(spec.ec_per_block);
    let mut offset = 0usize;
    for _ in 0..spec.g1_blocks {
        let blk = &data_cw[offset..offset + spec.g1_data];
        offset += spec.g1_data;
        data_blocks.push(blk.to_vec());
        ec_blocks.push(rs_remainder(blk, &gen));
    }
    for _ in 0..spec.g2_blocks {
        let blk = &data_cw[offset..offset + spec.g2_data];
        offset += spec.g2_data;
        data_blocks.push(blk.to_vec());
        ec_blocks.push(rs_remainder(blk, &gen));
    }

    let max_data_len = data_blocks.iter().map(Vec::len).max().unwrap_or(0);
    let mut out = Vec::with_capacity(spec.data_codewords + ec_blocks.len() * spec.ec_per_block);
    for i in 0..max_data_len {
        for blk in &data_blocks {
            if let Some(&b) = blk.get(i) {
                out.push(b);
            }
        }
    }
    for i in 0..spec.ec_per_block {
        for blk in &ec_blocks {
            out.push(blk[i]);
        }
    }
    out
}

fn gf_mul(mut a: u8, mut b: u8) -> u8 {
    let mut res = 0u8;
    for _ in 0..8 {
        if (b & 1) != 0 {
            res ^= a;
        }
        let hi = (a & 0x80) != 0;
        a <<= 1;
        if hi {
            a ^= 0x1D;
        }
        b >>= 1;
    }
    res
}

fn rs_generator(degree: usize) -> Vec<u8> {
    let mut poly = vec![1u8];
    let mut root = 1u8;
    for _ in 0..degree {
        let mut next = vec![0u8; poly.len() + 1];
        for (i, &c) in poly.iter().enumerate() {
            next[i] ^= c;
            next[i + 1] ^= gf_mul(c, root);
        }
        poly = next;
        root = gf_mul(root, 2);
    }
    poly
}

fn rs_remainder(data: &[u8], gen: &[u8]) -> Vec<u8> {
    let ec_len = gen.len() - 1;
    let mut rem = vec![0u8; ec_len];
    for &b in data {
        let factor = b ^ rem[0];
        rem.rotate_left(1);
        rem[ec_len - 1] = 0;
        for (i, &g) in gen[1..].iter().enumerate() {
            rem[i] ^= gf_mul(g, factor);
        }
    }
    rem
}

fn bch_format(mask: u8) -> u32 {
    // EC Level M = 0b00
    let data = (0b00u32 << 3) | (mask as u32 & 0x07);
    let mut rem = data << 10;
    for i in (10..15).rev() {
        if ((rem >> i) & 1) != 0 {
            rem ^= 0x537 << (i - 10);
        }
    }
    ((data << 10) | rem) ^ 0x5412
}

fn bch_version(version: u32) -> u32 {
    let mut rem = version << 12;
    for i in (12..18).rev() {
        if ((rem >> i) & 1) != 0 {
            rem ^= 0x1F25 << (i - 12);
        }
    }
    (version << 12) | rem
}

fn apply_format_info(grid: &mut [bool], size: usize, mask: u8) {
    let bits = bch_format(mask);
    let b = |idx: u32| ((bits >> idx) & 1) != 0;

    // Copy 1 (左上定位点周边)
    grid[8 * size + 0] = b(14);
    grid[8 * size + 1] = b(13);
    grid[8 * size + 2] = b(12);
    grid[8 * size + 3] = b(11);
    grid[8 * size + 4] = b(10);
    grid[8 * size + 5] = b(9);
    grid[8 * size + 7] = b(8);
    grid[8 * size + 8] = b(7);
    grid[7 * size + 8] = b(6);
    grid[5 * size + 8] = b(5);
    grid[4 * size + 8] = b(4);
    grid[3 * size + 8] = b(3);
    grid[2 * size + 8] = b(2);
    grid[1 * size + 8] = b(1);
    grid[0 * size + 8] = b(0);

    // Copy 2 (左下与右上定位点周边)
    for i in 0..7usize {
        grid[(size - 1 - i) * size + 8] = b(14 - i as u32);
    }
    for i in 0..8usize {
        grid[8 * size + (size - 8 + i)] = b(7 - i as u32);
    }
}

fn mask_bit(mask: u8, x: usize, y: usize) -> bool {
    match mask {
        0 => (x + y) % 2 == 0,
        1 => y % 2 == 0,
        2 => x % 3 == 0,
        3 => (x + y) % 3 == 0,
        4 => ((y / 2) + (x / 3)) % 2 == 0,
        5 => ((x * y) % 2) + ((x * y) % 3) == 0,
        6 => (((x * y) % 2) + ((x * y) % 3)) % 2 == 0,
        7 => (((x + y) % 2) + ((x * y) % 3)) % 2 == 0,
        _ => false,
    }
}

fn penalty_score(grid: &[bool], size: usize) -> u32 {
    let mut score = 0u32;

    // Rule 1: 连续同色模块 >= 5
    for y in 0..size {
        let mut run = 1u32;
        for x in 1..size {
            if grid[y * size + x] == grid[y * size + x - 1] {
                run += 1;
            } else {
                if run >= 5 {
                    score += run - 2;
                }
                run = 1;
            }
        }
        if run >= 5 {
            score += run - 2;
        }
    }
    for x in 0..size {
        let mut run = 1u32;
        for y in 1..size {
            if grid[y * size + x] == grid[(y - 1) * size + x] {
                run += 1;
            } else {
                if run >= 5 {
                    score += run - 2;
                }
                run = 1;
            }
        }
        if run >= 5 {
            score += run - 2;
        }
    }

    // Rule 2: 2x2 同色块
    for y in 0..size - 1 {
        for x in 0..size - 1 {
            let v = grid[y * size + x];
            if grid[y * size + x + 1] == v
                && grid[(y + 1) * size + x] == v
                && grid[(y + 1) * size + x + 1] == v
            {
                score += 3;
            }
        }
    }

    // Rule 3: 类似定位图形序列 1:1:3:1:1
    const PAT_A: [bool; 11] = [true, false, true, true, true, false, true, false, false, false, false];
    const PAT_B: [bool; 11] = [false, false, false, false, true, false, true, true, true, false, true];
    for y in 0..size {
        for x in 0..=size.saturating_sub(11) {
            if (0..11).all(|k| grid[y * size + x + k] == PAT_A[k])
                || (0..11).all(|k| grid[y * size + x + k] == PAT_B[k])
            {
                score += 40;
            }
        }
    }
    for x in 0..size {
        for y in 0..=size.saturating_sub(11) {
            if (0..11).all(|k| grid[(y + k) * size + x] == PAT_A[k])
                || (0..11).all(|k| grid[(y + k) * size + x] == PAT_B[k])
            {
                score += 40;
            }
        }
    }

    // Rule 4: 暗模块比例偏离 50%
    let dark = grid.iter().filter(|&&b| b).count();
    let pct = (dark * 100) / (size * size);
    let prev5 = (pct / 5) * 5;
    let next5 = prev5 + 5;
    let k = prev5.abs_diff(50).min(next5.abs_diff(50)) / 5;
    score += k as u32 * 10;

    score
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_finder_at(qr: &QrMatrix, ox: usize, oy: usize) {
        for dy in 0..7 {
            for dx in 0..7 {
                let expected = dx == 0
                    || dx == 6
                    || dy == 0
                    || dy == 6
                    || ((2..=4).contains(&dx) && (2..=4).contains(&dy));
                assert_eq!(
                    qr.get(ox + dx, oy + dy),
                    expected,
                    "finder mismatch at ({}, {}) for origin ({ox},{oy})",
                    ox + dx,
                    oy + dy
                );
            }
        }
    }

    #[test]
    fn encodes_versions_1_through_8_with_valid_finders_and_determinism() {
        let cases = [
            ("http://a", 21usize),                                 // V1 (8 bytes)
            ("http://192.168.1.2:45822/?t=abc1234567", 29usize),   // V3 (40 bytes)
            ("http://192.168.100.200:45822/?t=0123456789abcdef0123456789abcdef", 37usize), // V5 (64 bytes)
            (&"x".repeat(120), 45usize),                           // V7 (120 bytes)
        ];
        for (payload, expected_size) in cases {
            let qr1 = QrMatrix::encode(payload.as_bytes()).expect("should encode QR");
            let qr2 = QrMatrix::encode(payload.as_bytes()).expect("should encode deterministically");
            assert_eq!(qr1.size, expected_size);
            assert_eq!(qr1, qr2);
            assert_finder_at(&qr1, 0, 0);
            assert_finder_at(&qr1, qr1.size - 7, 0);
            assert_finder_at(&qr1, 0, qr1.size - 7);
            // Dark module must always be set at (8, size - 8)
            assert!(qr1.get(8, qr1.size - 8));
        }
        assert!(QrMatrix::encode(&vec![b'a'; 153]).is_none(), "oversize input must return None");
    }

    #[test]
    fn bch_format_and_version_match_iso_vectors() {
        // EC-M (00), Mask 0 => 0x5412
        assert_eq!(bch_format(0), 0x5412);
        // Version 7 => 0x07C94 per ISO/IEC 18004 Annex D
        assert_eq!(bch_version(7), 0x07C94);
        // Version 8 => 0x085BC per ISO/IEC 18004 Annex D
        assert_eq!(bch_version(8), 0x085BC);
    }
}
