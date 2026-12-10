use crate::context::SamplerContext;
use crate::sampler::{NodeId, Program};
use crate::upscale::{AxisPlan, UpscaleMode, Upscaler, plan_upsample};
use crate::volume::Volume;

impl Program {
    /// UpscaleFunction.Sampler.sampleValue (and NearestNeighborSampler's).
    pub(crate) fn sample_upscaled(&self, ctx: &mut SamplerContext, input: NodeId, upscaler: &Upscaler, x: i32, y: i32, z: i32) -> f32 {
        let axes = upscaler.axes;
        let block = [x, y, z];
        let in_cell: [i32; 3] = std::array::from_fn(|axis| block[axis].rem_euclid(axes[axis].cell));
        if axes.iter().all(|axis| axis.mode == UpscaleMode::NearestNeighbor) {
            return self.sample(ctx, input, x - in_cell[0], y - in_cell[1], z - in_cell[2]);
        }
        if (0..3).all(|axis| in_cell[axis] == 0 && axes[axis].mode.exact_value_on_vertex()) {
            return self.sample(ctx, input, x, y, z);
        }
        let start: [i32; 3] = std::array::from_fn(|axis| {
            block[axis].wrapping_sub(in_cell[axis]).wrapping_sub(axes[axis].mode.samples_before() * axes[axis].cell)
        });
        let volume = Volume::stepped(axes.map(|axis| axis.mode.sample_count()), start, axes.map(|axis| axis.cell));
        let mut values = ctx.take(volume.len());
        self.sample_volume(ctx, input, &mut values, &volume);
        // Vanilla's buffer is x-major: y + (z + x * size_z) * size_y.
        let mut samples = vec![0.0; upscaler.sample_len()];
        let mut index = 0;
        for sample_x in 0..volume.size_x {
            for sample_z in 0..volume.size_z {
                for sample_y in 0..volume.size_y {
                    samples[index] = values[volume.index(sample_x, sample_y, sample_z)];
                    index += 1;
                }
            }
        }
        ctx.give(values);
        upscaler.upscale_value(in_cell, &samples)
    }

    /// UpscaleFunction.Sampler.sampleVolume (and NearestNeighborSampler's).
    pub(crate) fn upscaled_volume(&self, ctx: &mut SamplerContext, input: NodeId, upscaler: &Upscaler, out: &mut [f32], volume: &Volume) {
        let axes = upscaler.axes;
        if axes.iter().all(|axis| axis.mode == UpscaleMode::NearestNeighbor) {
            self.nearest_volume(ctx, input, axes.map(|axis| axis.cell), out, volume);
            return;
        }
        let plans = [
            plan_upsample(axes[0], volume.min_x, volume.size_x, volume.step_x),
            plan_upsample(axes[1], volume.min_y, volume.size_y, volume.step_y),
            plan_upsample(axes[2], volume.min_z, volume.size_z, volume.step_z),
        ];
        if let [Some(x), Some(y), Some(z)] = plans {
            self.sample_and_upscale(ctx, input, upscaler, &[x, y, z], out, volume);
            return;
        }
        let blocks = Volume::blocks(
            [
                (volume.size_x - 1) * volume.step_x + 1,
                (volume.size_y - 1) * volume.step_y + 1,
                (volume.size_z - 1) * volume.step_z + 1,
            ],
            [volume.min_x, volume.min_y, volume.min_z],
        );
        let plan = |axis: usize, min: i32, size: i32| plan_upsample(axes[axis], min, size, 1).expect("a step of one always has a plan");
        let block_plans = [plan(0, blocks.min_x, blocks.size_x), plan(1, blocks.min_y, blocks.size_y), plan(2, blocks.min_z, blocks.size_z)];
        let mut block_values = ctx.take(blocks.len());
        self.sample_and_upscale(ctx, input, upscaler, &block_plans, &mut block_values, &blocks);
        for x in 0..volume.size_x {
            for z in 0..volume.size_z {
                for y in 0..volume.size_y {
                    out[volume.index(x, y, z)] =
                        block_values[blocks.index(x * volume.step_x, y * volume.step_y, z * volume.step_z)];
                }
            }
        }
        ctx.give(block_values);
    }

    fn sample_and_upscale(
        &self,
        ctx: &mut SamplerContext,
        input: NodeId,
        upscaler: &Upscaler,
        plans: &[AxisPlan; 3],
        out: &mut [f32],
        volume: &Volume,
    ) {
        if plans.iter().all(|plan| plan.exactly_aligned) {
            self.sample_volume(ctx, input, out, volume);
            return;
        }
        let cell_volume = Volume::stepped(
            plans.map(|plan| plan.cell_sample_count),
            plans.map(|plan| plan.cell_sample_min_block),
            plans.map(|plan| plan.cell_sample_step),
        );
        let mut cells = ctx.take(cell_volume.len());
        self.sample_volume(ctx, input, &mut cells, &cell_volume);
        let axes: [_; 3] = std::array::from_fn(|axis| crate::upscale::UpscaleAxis { mode: plans[axis].mode, cell: plans[axis].cell_size });
        if axes == upscaler.axes {
            upscaler.upscale(plans, out, volume, &cells, &cell_volume);
        } else {
            Upscaler::new(axes).upscale(plans, out, volume, &cells, &cell_volume);
        }
        ctx.give(cells);
    }

    /// UpscaleFunction.NearestNeighborSampler.sampleVolume.
    fn nearest_volume(&self, ctx: &mut SamplerContext, input: NodeId, cell: [i32; 3], out: &mut [f32], volume: &Volume) {
        let fits = |size: i32, step: i32, min: i32, cell: i32| (size == 1 || step % cell == 0) && min.rem_euclid(cell) == 0;
        if fits(volume.size_x, volume.step_x, volume.min_x, cell[0])
            && fits(volume.size_y, volume.step_y, volume.min_y, cell[1])
            && fits(volume.size_z, volume.step_z, volume.min_z, cell[2])
        {
            self.sample_volume(ctx, input, out, volume);
            return;
        }
        let min = [volume.min_x, volume.min_y, volume.min_z];
        let last = [volume.block_x(volume.size_x - 1), volume.block_y(volume.size_y - 1), volume.block_z(volume.size_z - 1)];
        let min_cell: [i32; 3] = std::array::from_fn(|axis| min[axis].div_euclid(cell[axis]));
        let cell_volume = Volume::stepped(
            std::array::from_fn(|axis| last[axis].div_euclid(cell[axis]) - min_cell[axis] + 1),
            std::array::from_fn(|axis| min_cell[axis] * cell[axis]),
            cell,
        );
        let mut cells = ctx.take(cell_volume.len());
        self.sample_volume(ctx, input, &mut cells, &cell_volume);
        let first_in_cell: [i32; 3] = std::array::from_fn(|axis| min[axis].rem_euclid(cell[axis]));
        let (mut cell_x, mut x_in_cell) = (0, first_in_cell[0]);
        for x in 0..volume.size_x {
            let (mut cell_z, mut z_in_cell) = (0, first_in_cell[2]);
            for z in 0..volume.size_z {
                let (mut cell_y, mut y_in_cell) = (0, first_in_cell[1]);
                let mut value = cells[cell_volume.index(cell_x, cell_y, cell_z)];
                for y in 0..volume.size_y {
                    if y_in_cell >= cell[1] {
                        let step = y_in_cell / cell[1];
                        cell_y += step;
                        y_in_cell -= step * cell[1];
                        value = cells[cell_volume.index(cell_x, cell_y, cell_z)];
                    }
                    out[volume.index(x, y, z)] = value;
                    y_in_cell += volume.step_y;
                }
                z_in_cell += volume.step_z;
                if z_in_cell >= cell[2] {
                    let step = z_in_cell / cell[2];
                    cell_z += step;
                    z_in_cell -= step * cell[2];
                }
            }
            x_in_cell += volume.step_x;
            if x_in_cell >= cell[0] {
                let step = x_in_cell / cell[0];
                cell_x += step;
                x_in_cell -= step * cell[0];
            }
        }
        ctx.give(cells);
    }
}
