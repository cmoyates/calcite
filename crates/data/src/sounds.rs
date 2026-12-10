use crate::BlockState;
use crate::generated::{SOUND_TYPES, STATE_SOUNDS, WOODEN_SOUND_TYPES};
use crate::tag_flags;

const TYPE_MASK: u16 = (1 << 12) - 1;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoundType {
    /// None when the block's sound set has no step sound (26.4 block_sound_set), which plays nothing.
    pub step_sound: Option<u32>,
    pub volume: f32,
    pub pitch: f32,
}

impl BlockState {
    pub fn sound_type(self) -> SoundType {
        let (step_sound, volume, pitch) = SOUND_TYPES[usize::from(self.sounds() & TYPE_MASK)];
        SoundType {
            step_sound,
            volume,
            pitch,
        }
    }

    pub fn has_wooden_sound(self) -> bool {
        WOODEN_SOUND_TYPES[usize::from(self.sounds() & TYPE_MASK)]
    }

    pub fn is_climbable(self) -> bool {
        self.tag_flag(tag_flags::CLIMBABLE)
    }

    pub fn has_inside_step_sound(self) -> bool {
        self.tag_flag(tag_flags::INSIDE_STEP_SOUND)
    }

    pub fn has_combination_step_sound(self) -> bool {
        self.tag_flag(tag_flags::COMBINATION_STEP_SOUND)
    }

    pub fn has_crystal_sound(self) -> bool {
        self.tag_flag(tag_flags::CRYSTAL_SOUND)
    }

    fn sounds(self) -> u16 {
        STATE_SOUNDS[usize::from(self.id())]
    }
}
