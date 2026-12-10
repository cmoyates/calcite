use calcite_data::{BedBehavior, BedRule, EnvValue, TriState, biome_attributes, env_ids};
use calcite_worldgen::biome_manager::remembered_zoomed_quart;

use super::super::Level;
use super::super::blocks::Pos;
pub use super::super::interaction::block_center;
use super::Weather;

pub trait AttributeBiomes {
    fn attribute_noise_biome(&self, quart: [i32; 3]) -> Option<u32>;
    fn biome_seed(&self) -> i64;
}

fn floored(pos: [f64; 3]) -> [i32; 3] {
    pos.map(calcite_java::mth::floor)
}

pub fn biome_layer(attribute: usize, base: EnvValue, pos: [f64; 3], biomes: &dyn AttributeBiomes) -> EnvValue {
    let block = floored(pos);
    // Since 26.4 every attribute reads the block's biome, which chunks store per block from the same zoom.
    let quart = remembered_zoomed_quart(block, biomes.biome_seed());
    let Some(biome) = biomes.attribute_noise_biome(quart) else {
        return base;
    };
    match biome_attributes(biome).iter().find(|entry| entry.attribute == attribute) {
        Some(entry) => calcite_world::apply_modifier(entry.operation, &base, &entry.argument),
        None => base,
    }
}

impl AttributeBiomes for Level {
    fn attribute_noise_biome(&self, quart: [i32; 3]) -> Option<u32> {
        let chunk = (quart[0] >> 2, quart[2] >> 2);
        self.stored_noise_biome(chunk, quart).or_else(|| {
            let worldgen = self.generator.worldgen()?;
            Some(worldgen.noise_biome(self.link.as_ref().map_or(0, |link| link.level()), quart))
        })
    }

    fn biome_seed(&self) -> i64 {
        self.biome_seed
    }
}

impl Level {
    fn attribute_weather(&self) -> Weather {
        Weather { rain: self.weather.rain_level(), thunder: self.weather.thunder_level() }
    }

    pub fn dimension_attribute(&self, attribute: usize) -> EnvValue {
        self.environment.dimension_value(attribute, &self.attribute_weather())
    }

    pub fn attribute(&self, attribute: usize, pos: [f64; 3]) -> EnvValue {
        self.environment.value(attribute, pos, &self.attribute_weather(), self)
    }

    pub fn block_attribute(&self, attribute: usize, pos: Pos) -> EnvValue {
        self.attribute(attribute, block_center(pos))
    }

    pub fn attribute_flag(&self, attribute: usize, pos: [f64; 3]) -> bool {
        self.attribute(attribute, pos).boolean()
    }

    pub fn block_flag(&self, attribute: usize, pos: Pos) -> bool {
        self.block_attribute(attribute, pos).boolean()
    }

    pub fn block_tri_state(&self, attribute: usize, pos: Pos) -> TriState {
        self.block_attribute(attribute, pos).tri_state()
    }

    pub fn bed_behavior(&self, rule: BedRule, pos: Pos) -> BedBehavior {
        let attribute = match rule {
            BedRule::Bed => env_ids::BED_RULE,
            BedRule::Straw => env_ids::STRAW_BED_RULE,
        };
        self.block_attribute(attribute, pos).bed_rule()
    }

    pub fn dimension_flag(&self, attribute: usize) -> bool {
        self.dimension_attribute(attribute).boolean()
    }

    pub fn invalidate_attributes(&self, clocks: &calcite_world::Clocks) {
        self.environment.invalidate(clocks);
    }
}
