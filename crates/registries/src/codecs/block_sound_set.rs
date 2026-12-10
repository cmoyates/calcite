use super::common::SOUND_EVENT;
use crate::schema::{Preset, Schema, codec_float_range, defaulted, optional};

const VOLUME: Schema = codec_float_range(1.0e-5, 10.0);
const PITCH: Schema = codec_float_range(1.0e-5, 2.0);

/// 26.4 BlockSoundSet.DIRECT_CODEC.
pub static BLOCK_SOUND_SET: Schema = Schema::Record(&[
    defaulted("volume", &VOLUME, Preset::Float(1.0)),
    defaulted("pitch", &PITCH, Preset::Float(1.0)),
    optional("break_sound", &SOUND_EVENT),
    optional("step_sound", &SOUND_EVENT),
    optional("place_sound", &SOUND_EVENT),
    optional("hit_sound", &SOUND_EVENT),
    optional("fall_sound", &SOUND_EVENT),
]);
