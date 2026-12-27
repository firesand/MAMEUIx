//! CV1000 command processor. Coordinates refer to a single ARGB1555 store
//! shared by the display and the blitter. Keep untouched half-lines sparse.
//! Hardware reference: MAME src/mame/cave/cv1k_v.cpp (David Haywood et al).
use rmame_core::CoreError;
const WIDTH: usize = 8192;
const HEIGHT: usize = 4096;
const PAGE: usize = 4096;

#[derive(Clone)]
pub(crate) struct Video {
    pages: Vec<Option<Box<[u16; PAGE]>>>,
    list: u32,
    scroll: [u32; 2],
    origin: [u32; 2],
    busy_until: u64,
    config_bits: u32,
    port_j: u8,
}

#[derive(Clone, Copy)]
struct Clip {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

struct List<'a> {
    bytes: &'a [u8],
    base: usize,
    pos: usize,
}
impl List<'_> {
    fn word(&mut self) -> u16 {
        let offset = self.base + self.pos;
        self.pos += 2;
        let mask = self.bytes.len() - 1;
        u16::from_be_bytes([self.bytes[offset & mask], self.bytes[(offset + 1) & mask]])
    }
}

impl Video {
    pub(crate) fn new() -> Self {
        Self {
            pages: vec![None; WIDTH * HEIGHT / PAGE],
            list: 0,
            scroll: [0; 2],
            origin: [0; 2],
            busy_until: 0,
            config_bits: 0,
            port_j: 0,
        }
    }
    pub(crate) fn fpga(&mut self, data: u8) {
        if data & 8 == 0 {
            self.config_bits = 0;
        } else if data & !self.port_j & 16 != 0 {
            self.config_bits = self.config_bits.saturating_add(1);
        }
        self.port_j = data;
    }
    pub(crate) fn read(&mut self, offset: u32, now: u64) -> u32 {
        match offset {
            0x10 if now >= self.busy_until => 0x10,
            0x24 | 0x28 => u32::MAX,
            _ => 0,
        }
    }
    pub(crate) fn write(&mut self, offset: u32, value: u32, mask: u32, now: u64, ram: &[u8]) {
        let reg = match offset {
            0x04 if value & mask & 1 != 0 && ram.len().is_power_of_two() => {
                let mut ns = self.execute(ram);
                ns += ns / 63_600 * 2160;
                self.busy_until = now.saturating_add((ns * 1024).div_ceil(10_000));
                return;
            }
            0x08 => &mut self.list,
            0x14 => &mut self.scroll[0],
            0x18 => &mut self.scroll[1],
            0x40 => &mut self.origin[0],
            0x44 => &mut self.origin[1],
            _ => return,
        };
        *reg = (*reg & !mask) | (value & mask);
    }
    fn pixel(&self, x: usize, y: usize) -> u16 {
        let index = (y & (HEIGHT - 1)) * WIDTH + (x & (WIDTH - 1));
        self.pages[index / PAGE]
            .as_ref()
            .map_or(0, |p| p[index % PAGE])
    }
    fn put(&mut self, x: usize, y: usize, value: u16) {
        let index = (y & (HEIGHT - 1)) * WIDTH + (x & (WIDTH - 1));
        let page = &mut self.pages[index / PAGE];
        if value != 0 || page.is_some() {
            page.get_or_insert_with(|| Box::new([0; PAGE]))[index % PAGE] = value;
        }
    }
    fn execute(&mut self, ram: &[u8]) -> u64 {
        let mut list = List {
            bytes: ram,
            base: (self.list & 0x1fff_ffff) as usize,
            pos: 0,
        };
        let ox = (self.origin[0] & 8191) as i32;
        let oy = (self.origin[1] & 4095) as i32;
        let screen = Clip {
            left: (ox - 32).max(0),
            top: (oy - 32).max(0),
            right: (ox + 352).min(WIDTH as i32),
            bottom: (oy + 272).min(HEIGHT as i32),
        };
        let mut clip = screen;
        let mut ns = 0;
        let mut idle_bytes = 0;
        // Malformed lists cannot wrap forever or request unlimited fills.
        let mut pixels = 2 * WIDTH * HEIGHT;
        while list.pos + 4 <= ram.len() && pixels != 0 {
            let start = list.pos;
            let op = list.word();
            match op >> 12 {
                12 => {
                    clip = if list.word() == 0 {
                        Clip {
                            left: 0,
                            top: 0,
                            right: WIDTH as i32,
                            bottom: HEIGHT as i32,
                        }
                    } else {
                        screen
                    };
                    idle_bytes += 4;
                }
                1 | 2 if start + 20 <= ram.len() => {
                    let alpha = list.word();
                    let sx = usize::from(list.word() & 8191);
                    let sy = usize::from(list.word() & 4095);
                    let dx = i32::from(list.word() as i16);
                    let dy = i32::from(list.word() as i16);
                    let width = usize::from(list.word() & 8191) + 1;
                    let height = usize::from(list.word() & 4095) + 1;
                    if op >> 12 == 2 {
                        let bytes = 16 + width * height * 2;
                        if start + bytes > ram.len() {
                            break;
                        }
                        ns += (bytes / 4 * 20 + ((start % 64 + bytes) / 64) * 1130) as u64;
                        for y in 0..height {
                            for x in 0..width {
                                self.put(
                                    (dx as usize).wrapping_add(x),
                                    (dy as usize).wrapping_add(y),
                                    list.word(),
                                );
                            }
                        }
                        continue;
                    }
                    let r = list.word();
                    let gb = list.word();
                    let tint = [(gb & 255) >> 2, gb >> 10, (r & 255) >> 2];
                    let left = clip.left.max(dx);
                    let top = clip.top.max(dy);
                    let right = clip.right.min(dx + width as i32);
                    let bottom = clip.bottom.min(dy + height as i32);
                    if right <= left || bottom <= top {
                        idle_bytes += 20;
                        continue;
                    }
                    let w = (right - left) as usize;
                    let h = (bottom - top) as usize;
                    if w * h > pixels {
                        break;
                    }
                    pixels -= w * h;
                    let columns = ((left as usize & 3) + w).next_multiple_of(4);
                    let src_rows = rows(sx, w) * rows(sy, h);
                    let dst_rows = rows(left as usize, w) * rows(top as usize, h);
                    ns += ((w * h / 4 + columns * h / 2 + src_rows * 6 + dst_rows * 31 + 12) * 13)
                        as u64;
                    let blend = op & 512 != 0 && !(op & 0x77 == 4 && alpha & 0xf8f8 == 0xf8f8);
                    for y in top..bottom {
                        let j = (y - dy) as usize;
                        let src_y = sy + if op & 1024 != 0 { height - 1 - j } else { j };
                        for x in left..right {
                            let i = (x - dx) as usize;
                            let src_x = sx + if op & 2048 != 0 { width - 1 - i } else { i };
                            let mut color = self.pixel(src_x, src_y);
                            if op & 256 != 0 && color & 0x8000 == 0 {
                                continue;
                            }
                            let (x, y) = (x as usize, y as usize);
                            if blend || tint != [32; 3] {
                                color = combine(color, self.pixel(x, y), tint, blend, op, alpha);
                            }
                            self.put(x, y, color);
                        }
                    }
                }
                _ => break,
            }
        }
        ns + idle_bytes / 64 * 700
    }
    pub(crate) fn render(&mut self, rotation: u32, rgba: &mut [u8]) {
        if rgba.len() < 320 * 240 * 4 {
            return;
        }
        for y in 0..240 {
            for x in 0..320 {
                let c = self.pixel(self.scroll[0] as usize + x, self.scroll[1] as usize + y);
                let i = match rotation {
                    270 => (319 - x) * 240 + y,
                    90 => x * 240 + 239 - y,
                    180 => (239 - y) * 320 + 319 - x,
                    _ => y * 320 + x,
                } * 4;
                rgba[i..i + 4].copy_from_slice(&[
                    ((c >> 7) & 248) as u8,
                    ((c >> 2) & 248) as u8,
                    (c << 3) as u8,
                    255,
                ]);
            }
        }
    }
    pub(crate) fn save(&self, out: &mut Vec<u8>) {
        for n in [
            self.list,
            self.scroll[0],
            self.scroll[1],
            self.origin[0],
            self.origin[1],
            self.config_bits,
        ] {
            out.extend(n.to_le_bytes());
        }
        out.extend(self.busy_until.to_le_bytes());
        out.push(self.port_j);
        for (i, page) in self.pages.iter().enumerate() {
            if let Some(p) = page {
                out.extend((i as u16).to_le_bytes());
                for &c in p.iter() {
                    out.extend(c.to_le_bytes());
                }
            }
        }
        out.extend(u16::MAX.to_le_bytes());
    }
    pub(crate) fn load(&mut self, data: &mut &[u8]) -> Result<(), CoreError> {
        fn take<const N: usize>(data: &mut &[u8]) -> Result<[u8; N], CoreError> {
            let (head, tail) = data
                .split_first_chunk()
                .ok_or_else(|| CoreError::InvalidState("truncated CV1000 video".into()))?;
            *data = tail;
            Ok(*head)
        }
        let mut next = Self::new();
        for reg in std::iter::once(&mut next.list)
            .chain(&mut next.scroll)
            .chain(&mut next.origin)
            .chain([&mut next.config_bits])
        {
            *reg = u32::from_le_bytes(take(data)?);
        }
        next.busy_until = u64::from_le_bytes(take(data)?);
        next.port_j = take::<1>(data)?[0];
        let mut first = 0;
        loop {
            let i = u16::from_le_bytes(take(data)?) as usize;
            if i == 65535 {
                break;
            }
            if i < first || i >= next.pages.len() {
                return Err(CoreError::InvalidState("invalid CV1000 video page".into()));
            }
            let mut p = Box::new([0; PAGE]);
            for c in p.iter_mut() {
                *c = u16::from_le_bytes(take(data)?);
            }
            next.pages[i] = Some(p);
            first = i + 1;
        }
        *self = next;
        Ok(())
    }
}

fn rows(start: usize, size: usize) -> usize {
    let unaligned = start % 32;
    size.div_ceil(32)
        + usize::from(unaligned != 0) * (size / 32)
        + usize::from(unaligned + size % 32 > 32)
}
fn factor(mode: u16, alpha: u16, s: u16, d: u16) -> u16 {
    match mode & 7 {
        0 => alpha,
        1 => s,
        2 => d,
        4 => 31 - alpha,
        5 => 31 - s,
        6 => 31 - d,
        _ => 31,
    }
}
fn combine(src: u16, dst: u16, tint: [u16; 3], blend: bool, op: u16, alpha: u16) -> u16 {
    let mut out = src & 0x8000;
    for (i, k) in tint.iter().enumerate() {
        let mut s = (src >> (5 * i)) & 31;
        if tint != [32; 3] {
            s = (s * k / 31).min(31);
        }
        if blend {
            let d = (dst >> (5 * i)) & 31;
            let a = factor(op >> 4, alpha >> 11, s, d);
            let b = factor(op, (alpha >> 3) & 31, s, d);
            s = (s * a / 31 + d * b / 31).min(31);
        }
        out |= s << (5 * i);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn upload_and_draw_to_rotated_scanout() {
        let mut v = Video::new();
        let commands: [u16; 21] = [
            0x2000, 0, 0, 0, 650, 4, 1, 0, 0xfc00, 0x001f, 0x1900, 0, 650, 4, 0, 0, 1, 0, 128,
            0x8080, 0xf000,
        ];
        let mut ram = [0; 64];
        for (dst, n) in ram.as_chunks_mut::<2>().0.iter_mut().zip(commands) {
            dst.copy_from_slice(&n.to_be_bytes());
        }
        v.write(4, 1, 1, 200, &ram);
        assert_eq!(v.read(16, 200), 0);
        assert_eq!(v.read(16, 2000), 16);
        assert_eq!(v.pixel(0, 0), 0);
        let mut saved = Vec::new();
        v.save(&mut saved);
        let mut restored = Video::new();
        assert!(restored.load(&mut &saved[..saved.len() - 1]).is_err());
        restored.load(&mut saved.as_slice()).unwrap();
        let mut rgba = vec![0; 320 * 240 * 4];
        restored.render(270, &mut rgba);
        let p = 318 * 240 * 4;
        assert_eq!(&rgba[p..p + 4], &[248, 0, 0, 255]);
    }
    #[test]
    fn blend_and_tint() {
        assert_eq!(combine(0xfc00, 31, [32; 3], true, 4, 0x8000), 0xc01f);
        assert_eq!(combine(0xffff, 0, [0, 0, 31], false, 0, 0), 0xfc00);
    }
}
