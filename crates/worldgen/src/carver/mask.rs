use crate::mth::floor;

const COLUMNS: usize = 256;
const WORD_BITS: usize = 64;

pub struct CarvingMask {
    min_y: i32,
    max_y: i32,
    height: usize,
    words: Vec<u64>,
}

impl CarvingMask {
    pub fn new(min_y: i32, max_y: i32) -> CarvingMask {
        let height = (max_y - min_y + 1).max(0) as usize;
        CarvingMask {
            min_y,
            max_y,
            height,
            words: vec![0; (COLUMNS * height).div_ceil(WORD_BITS)],
        }
    }

    pub fn min_y(&self) -> i32 {
        self.min_y
    }

    pub fn max_y(&self) -> i32 {
        self.max_y
    }

    pub fn carve(&mut self, x: i32, y: i32, z: i32) {
        let index = self.index(x, y, z);
        self.words[index / WORD_BITS] |= 1 << (index % WORD_BITS);
    }

    fn index(&self, x: i32, y: i32, z: i32) -> usize {
        (y - self.min_y) as usize + (z + (x << 4)) as usize * self.height
    }

    /// CarvingMask.applyFilter: clears every carved block the filter rejects.
    pub fn apply_filter(&mut self, filter: impl Fn(i32, i32, i32) -> bool) {
        if self.is_empty() {
            return;
        }
        for x in 0..16 {
            for z in 0..16 {
                for y in self.min_y..=self.max_y {
                    let index = self.index(x, y, z);
                    if self.words[index / WORD_BITS] >> (index % WORD_BITS) & 1 != 0 && !filter(x, y, z) {
                        self.words[index / WORD_BITS] &= !(1 << (index % WORD_BITS));
                    }
                }
            }
        }
    }

    /// CarvingMask.Column.isCarved for column (x, z).
    pub fn is_carved(&self, x: i32, y: i32, z: i32) -> bool {
        if y < self.min_y || y > self.max_y {
            return false;
        }
        let index = self.index(x, y, z);
        self.words[index / WORD_BITS] >> (index % WORD_BITS) & 1 != 0
    }

    pub fn is_empty(&self) -> bool {
        self.words.iter().all(|&word| word == 0)
    }

    fn next(&self, from: usize, set: bool) -> Option<usize> {
        let end = self.words.len() * WORD_BITS;
        let mut index = from;
        while index < end {
            let word = self.words[index / WORD_BITS];
            let bits = if set { word } else { !word } >> (index % WORD_BITS);
            if bits != 0 {
                return Some(index + bits.trailing_zeros() as usize);
            }
            index = (index / WORD_BITS + 1) * WORD_BITS;
        }
        None
    }

    pub fn visit(&self, mut visitor: impl FnMut(i32, i32, i32, i32)) {
        let mut start = self.next(0, true);
        while let Some(first) = start {
            let last = self.next(first, false).unwrap_or(self.words.len() * WORD_BITS) - 1;
            let height = self.height;
            for column in first / height..=last / height {
                let base = column * height;
                let bottom = first.saturating_sub(base) as i32 + self.min_y;
                let top = (last - base).min(height - 1) as i32 + self.min_y;
                visitor((column >> 4 & 15) as i32, (column & 15) as i32, bottom, top);
            }
            start = self.next(last + 1, true);
        }
    }
}

pub fn carve_ellipsoid(
    chunk: [i32; 2],
    [x, y, z]: [f64; 3],
    horizontal_radius: f64,
    vertical_radius: f64,
    mask: &mut CarvingMask,
    mut skip: impl FnMut(f64, f64, f64, i32) -> bool,
) {
    let min_block = [chunk[0] << 4, chunk[1] << 4];
    let center = [f64::from(min_block[0] + 8), f64::from(min_block[1] + 8)];
    let max_delta = 16.0 + horizontal_radius * 2.0;
    if (x - center[0]).abs() > max_delta || (z - center[1]).abs() > max_delta {
        return;
    }
    let min_x = (floor(x - horizontal_radius) - min_block[0] - 1).max(0);
    let max_x = (floor(x + horizontal_radius) - min_block[0]).min(15);
    let min_y = (floor(y - vertical_radius) - 1).max(mask.min_y());
    let max_y = (floor(y + vertical_radius) + 1).min(mask.max_y());
    let min_z = (floor(z - horizontal_radius) - min_block[1] - 1).max(0);
    let max_z = (floor(z + horizontal_radius) - min_block[1]).min(15);
    for x_index in min_x..=max_x {
        let xd = (f64::from(min_block[0] + x_index) + 0.5 - x) / horizontal_radius;
        for z_index in min_z..=max_z {
            let zd = (f64::from(min_block[1] + z_index) + 0.5 - z) / horizontal_radius;
            if xd * xd + zd * zd >= 1.0 {
                continue;
            }
            let mut world_y = max_y;
            while world_y > min_y {
                let yd = (f64::from(world_y) - 0.5 - y) / vertical_radius;
                if !skip(xd, yd, zd, world_y) {
                    mask.carve(x_index, world_y, z_index);
                }
                world_y -= 1;
            }
        }
    }
}

pub fn can_reach(chunk: [i32; 2], x: f64, z: f64, step: i32, total_steps: i32, thickness: f32) -> bool {
    let middle = [f64::from((chunk[0] << 4) + 8), f64::from((chunk[1] << 4) + 8)];
    let xd = x - middle[0];
    let zd = z - middle[1];
    let remaining = f64::from(total_steps - step);
    let reach = f64::from(thickness + 2.0 + 16.0);
    xd * xd + zd * zd - remaining * remaining <= reach * reach
}
