//! 26.4 `minecraft:upscale`: UpscaleFunction.Mode, Upscaler.Coefficients, UpscaleFunction.Axis.planUpsample and
//! PolymorphicUpscaler, with their float arithmetic in vanilla's order.

use crate::interval::Interval;
use crate::volume::Volume;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UpscaleMode {
    NearestNeighbor,
    InterpolateLinear,
    InterpolateCubic,
    BSplineCubic,
}

impl UpscaleMode {
    /// None for a name vanilla does not know; interpolate_cosine panics until Mth's sine table is ported.
    pub fn from_name(name: &str) -> Option<UpscaleMode> {
        match name {
            "nearest_neighbor" => Some(UpscaleMode::NearestNeighbor),
            "interpolate_linear" => Some(UpscaleMode::InterpolateLinear),
            "interpolate_cosine" => panic!("Calcite has not ported the interpolate_cosine upscale mode yet"),
            "interpolate_cubic" => Some(UpscaleMode::InterpolateCubic),
            "b_spline_cubic" => Some(UpscaleMode::BSplineCubic),
            _ => None,
        }
    }

    pub(crate) fn samples_before(self) -> i32 {
        match self {
            UpscaleMode::NearestNeighbor | UpscaleMode::InterpolateLinear => 0,
            UpscaleMode::InterpolateCubic | UpscaleMode::BSplineCubic => 1,
        }
    }

    fn samples_after(self) -> i32 {
        match self {
            UpscaleMode::NearestNeighbor => 0,
            UpscaleMode::InterpolateLinear => 1,
            UpscaleMode::InterpolateCubic | UpscaleMode::BSplineCubic => 2,
        }
    }

    pub(crate) fn exact_value_on_vertex(self) -> bool {
        self != UpscaleMode::BSplineCubic
    }

    pub(crate) fn sample_count(self) -> i32 {
        self.samples_before() + 1 + self.samples_after()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct UpscaleAxis {
    pub mode: UpscaleMode,
    pub cell: i32,
}

/// Upscaler.Coefficients.compute.
fn coefficients(mode: UpscaleMode, alpha: f32) -> Vec<f32> {
    let square = alpha * alpha;
    let cube = alpha * alpha * alpha;
    match mode {
        UpscaleMode::NearestNeighbor => vec![1.0],
        UpscaleMode::InterpolateLinear => vec![1.0 - alpha, alpha],
        UpscaleMode::InterpolateCubic => vec![
            -0.5 * cube + square - 0.5 * alpha,
            1.5 * cube - 2.5 * square + 1.0,
            -1.5 * cube + 2.0 * square + 0.5 * alpha,
            0.5 * cube - 0.5 * square,
        ],
        UpscaleMode::BSplineCubic => {
            let rest = 1.0 - alpha;
            vec![
                rest * rest * rest / 6.0,
                (3.0 * cube - 6.0 * square + 4.0) / 6.0,
                (-3.0 * cube + 3.0 * square + 3.0 * alpha + 1.0) / 6.0,
                cube / 6.0,
            ]
        }
    }
}

/// Upscaler.Coefficients.computeTable: one coefficient set per position in a cell.
fn coefficient_table(cell: i32, mode: UpscaleMode) -> Vec<Vec<f32>> {
    (0..cell).map(|index| coefficients(mode, index as f32 / cell as f32)).collect()
}

/// Coefficients.multiply: nearest returns the sample untouched; the others sum left to right.
fn multiply(coefficients: &[f32], samples: &[f32], start: usize, stride: usize) -> f32 {
    if coefficients.len() == 1 {
        return samples[start];
    }
    let mut sum = coefficients[0] * samples[start];
    for (index, coefficient) in coefficients.iter().enumerate().skip(1) {
        sum += coefficient * samples[start + index * stride];
    }
    sum
}

/// Upscaler.Coefficients.modifyRange.
pub(crate) fn modify_range(input: Interval, axis: UpscaleAxis) -> Interval {
    Interval::encapsulating(coefficient_table(axis.cell, axis.mode).iter().map(|set| {
        set.iter().fold(Interval::exact(0.0), |sum, &coefficient| sum + Interval::exact(coefficient) * input)
    }))
}

/// Upscaler.AxisPlan.
#[derive(Clone, Copy, Debug)]
pub(crate) struct AxisPlan {
    pub mode: UpscaleMode,
    pub exactly_aligned: bool,
    pub cell_sample_count: i32,
    pub cell_sample_min_block: i32,
    pub cell_sample_step: i32,
    pub cell_output_count: i32,
    pub min_cell_output: i32,
    pub cell_size: i32,
}

impl AxisPlan {
    fn exactly_aligned(output_min: i32, output_size: i32, output_step: i32) -> AxisPlan {
        AxisPlan {
            mode: UpscaleMode::NearestNeighbor,
            exactly_aligned: true,
            cell_sample_count: output_size,
            cell_sample_min_block: output_min,
            cell_sample_step: output_step,
            cell_output_count: output_size,
            min_cell_output: 0,
            cell_size: 1,
        }
    }
}

fn is_multiple_of(dividend: i32, divisor: i32) -> bool {
    dividend.wrapping_rem(divisor) == 0
}

/// UpscaleFunction.Axis.planUpsample.
pub(crate) fn plan_upsample(axis: UpscaleAxis, output_min: i32, output_size: i32, output_step: i32) -> Option<AxisPlan> {
    let output_step = if output_size == 1 { axis.cell } else { output_step };
    let output_max = output_min.wrapping_add((output_size - 1).wrapping_mul(output_step));
    let min_vertex_aligned = is_multiple_of(output_min, axis.cell);
    let max_vertex_aligned = is_multiple_of(output_max, axis.cell);
    let cell_divides_output = is_multiple_of(output_step, axis.cell);
    if cell_divides_output && min_vertex_aligned && axis.mode.exact_value_on_vertex() {
        return Some(AxisPlan::exactly_aligned(output_min, output_size, output_step));
    }
    if !is_multiple_of(axis.cell, output_step) {
        return None;
    }
    let min_cell = output_min.div_euclid(axis.cell);
    let max_cell = output_max.div_euclid(axis.cell);
    let min_sample_cell = min_cell - axis.mode.samples_before();
    let trailing = axis.mode.samples_after() - i32::from(axis.mode.exact_value_on_vertex() && max_vertex_aligned);
    let max_sample_cell = max_cell + trailing.max(0);
    let min_cell_block_relative = min_cell.wrapping_mul(axis.cell).wrapping_sub(output_min);
    let (min_cell_output, cell_size_output) = if output_step != 1 && output_size != 1 {
        if !is_multiple_of(min_cell_block_relative, output_step) {
            return None;
        }
        (min_cell_block_relative / output_step, axis.cell / output_step)
    } else {
        (min_cell_block_relative, axis.cell)
    };
    Some(AxisPlan {
        mode: axis.mode,
        exactly_aligned: false,
        cell_sample_count: max_sample_cell - min_sample_cell + 1,
        cell_sample_min_block: min_sample_cell.wrapping_mul(axis.cell),
        cell_sample_step: axis.cell,
        cell_output_count: max_cell - min_cell + 1,
        min_cell_output,
        cell_size: cell_size_output,
    })
}

/// PolymorphicUpscaler for one set of modes and cell sizes.
#[derive(Debug, PartialEq)]
pub(crate) struct Upscaler {
    pub axes: [UpscaleAxis; 3],
    counts: [usize; 3],
    stride_x: usize,
    stride_z: usize,
    inverse_y: f32,
    inverse_z: f32,
    tables: [Vec<Vec<f32>>; 3],
}

impl Upscaler {
    pub(crate) fn new(axes: [UpscaleAxis; 3]) -> Upscaler {
        let counts = axes.map(|axis| axis.mode.sample_count() as usize);
        Upscaler {
            axes,
            counts,
            stride_x: counts[2] * counts[1],
            stride_z: counts[1],
            inverse_y: 1.0 / axes[1].cell as f32,
            inverse_z: 1.0 / axes[2].cell as f32,
            tables: axes.map(|axis| coefficient_table(axis.cell, axis.mode)),
        }
    }

    pub(crate) fn sample_len(&self) -> usize {
        self.counts.iter().product()
    }

    /// PolymorphicUpscaler.upscaleValue; samples are in vanilla's order (x, then z, then y fastest).
    pub(crate) fn upscale_value(&self, in_cell: [i32; 3], samples: &[f32]) -> f32 {
        let coefficients_x = &self.tables[0][in_cell[0] as usize];
        let samples_x: Vec<f32> =
            (0..self.stride_x).map(|index| multiply(coefficients_x, samples, index, self.stride_x)).collect();
        let coefficients_z = &self.tables[2][in_cell[2] as usize];
        let samples_z: Vec<f32> =
            (0..self.stride_z).map(|index| multiply(coefficients_z, &samples_x, index, self.stride_z)).collect();
        multiply(&self.tables[1][in_cell[1] as usize], &samples_z, 0, 1)
    }

    /// PolymorphicUpscaler.doUpscale: cells were sampled on `cell_volume`, `out` is laid out by `volume`.
    pub(crate) fn upscale(&self, plans: &[AxisPlan; 3], out: &mut [f32], volume: &Volume, cells: &[f32], cell_volume: &Volume) {
        let [plan_x, plan_y, plan_z] = plans;
        let [count_x, count_y, count_z] = self.counts.map(|count| count as i32);
        let mut samples = vec![0.0; self.sample_len()];
        let mut scratch_x = vec![0.0; self.stride_x];
        let mut scratch_z = vec![0.0; self.stride_z];
        let sample_index =
            |offset_x: i32, offset_y: i32, offset_z: i32| offset_x as usize * self.stride_x + offset_y as usize + offset_z as usize * self.stride_z;
        for cell_z in 0..plan_z.cell_output_count {
            let output_z = plan_z.min_cell_output + cell_z * self.axes[2].cell;
            for cell_x in 0..plan_x.cell_output_count {
                let output_x = plan_x.min_cell_output + cell_x * self.axes[0].cell;
                for offset_x in 0..count_x {
                    let sample_x = (cell_x + offset_x).min(cell_volume.size_x - 1);
                    for offset_z in 0..count_z {
                        let sample_z = (cell_z + offset_z).min(cell_volume.size_z - 1);
                        for offset_y in 0..count_y {
                            let sample_y = offset_y.min(cell_volume.size_y - 1);
                            samples[sample_index(offset_x, offset_y, offset_z)] = cells[cell_volume.index(sample_x, sample_y, sample_z)];
                        }
                    }
                }
                let mut scratch = Scratch { x: &mut scratch_x, z: &mut scratch_z };
                self.fill_cell(out, volume, [output_x, plan_y.min_cell_output, output_z], &samples, &mut scratch);
                for cell_y in 1..plan_y.cell_output_count {
                    let output_y = plan_y.min_cell_output + cell_y * self.axes[1].cell;
                    let new_offset_y = count_y - 1;
                    let new_sample_y = (cell_y + new_offset_y).min(cell_volume.size_y - 1);
                    for offset_x in 0..count_x {
                        let sample_x = (cell_x + offset_x).min(cell_volume.size_x - 1);
                        for offset_z in 0..count_z {
                            let sample_z = (cell_z + offset_z).min(cell_volume.size_z - 1);
                            let column = sample_index(offset_x, 0, offset_z);
                            for offset_y in 1..count_y as usize {
                                samples[column + offset_y - 1] = samples[column + offset_y];
                            }
                            samples[column + new_offset_y as usize] = cells[cell_volume.index(sample_x, new_sample_y, sample_z)];
                        }
                    }
                    let mut scratch = Scratch { x: &mut scratch_x, z: &mut scratch_z };
                    self.fill_cell(out, volume, [output_x, output_y, output_z], &samples, &mut scratch);
                }
            }
        }
    }

    fn fill_cell(&self, out: &mut [f32], volume: &Volume, output: [i32; 3], samples: &[f32], scratch: &mut Scratch) {
        let [cell_x, cell_y, cell_z] = self.axes.map(|axis| axis.cell);
        let first = |cell: i32, output: i32| if cell == 1 { 0 } else { 0.max(-output) };
        let last = |cell: i32, output: i32, size: i32| if cell == 1 { 0 } else { cell.min(size - output) - 1 };
        let rows = Rows {
            y0: first(cell_y, output[1]),
            y1: last(cell_y, output[1], volume.size_y),
            z0: first(cell_z, output[2]),
            z1: last(cell_z, output[2], volume.size_z),
        };
        for x in first(cell_x, output[0])..=last(cell_x, output[0], volume.size_x) {
            let coefficients = &self.tables[0][x as usize];
            for index in 0..self.stride_x {
                scratch.x[index] = multiply(coefficients, samples, index, self.stride_x);
            }
            self.fill_cell_zy(out, volume, [output[0] + x, output[1], output[2]], &rows, scratch);
        }
    }

    fn fill_cell_zy(&self, out: &mut [f32], volume: &Volume, output: [i32; 3], rows: &Rows, scratch: &mut Scratch) {
        let [_, mode_y, mode_z] = self.axes.map(|axis| axis.mode);
        if mode_z == UpscaleMode::InterpolateLinear && mode_y == UpscaleMode::NearestNeighbor {
            let (first, second) = (scratch.x[0], scratch.x[1]);
            let step = (second - first) * self.inverse_z;
            for z in rows.z0..=rows.z1 {
                scratch.z[0] = first + step * z as f32;
                self.fill_cell_y(out, volume, [output[0], output[1], output[2] + z], rows, scratch.z);
            }
        } else {
            for z in rows.z0..=rows.z1 {
                let coefficients = &self.tables[2][z as usize];
                for index in 0..self.stride_z {
                    scratch.z[index] = multiply(coefficients, scratch.x, index, self.stride_z);
                }
                self.fill_cell_y(out, volume, [output[0], output[1], output[2] + z], rows, scratch.z);
            }
        }
    }

    fn fill_cell_y(&self, out: &mut [f32], volume: &Volume, output: [i32; 3], rows: &Rows, samples: &[f32]) {
        if rows.y1 < rows.y0 {
            return;
        }
        let start = volume.index(output[0], output[1] + rows.y0, output[2]);
        let slots = out[start..].iter_mut().zip(rows.y0..=rows.y1);
        match self.axes[1].mode {
            UpscaleMode::NearestNeighbor => slots.for_each(|(slot, _)| *slot = samples[0]),
            UpscaleMode::InterpolateLinear => {
                let (first, second) = (samples[0], samples[1]);
                let step = (second - first) * self.inverse_y;
                slots.for_each(|(slot, y)| *slot = first + step * y as f32);
            }
            _ => slots.for_each(|(slot, y)| *slot = multiply(&self.tables[1][y as usize], samples, 0, 1)),
        }
    }
}

struct Scratch<'a> {
    x: &'a mut [f32],
    z: &'a mut [f32],
}

struct Rows {
    y0: i32,
    y1: i32,
    z0: i32,
    z1: i32,
}
