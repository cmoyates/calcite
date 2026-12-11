use calcite_loot::{AdvancementFacts, PlayerFacts, player_queries};
use calcite_world::StatKey;

use super::PlayListener;

impl PlayListener {
    pub fn last_input(&self) -> u8 {
        self.last_input
    }

    fn advancement_facts(&self, name: &str, criteria: &std::collections::BTreeSet<String>) -> Option<AdvancementFacts> {
        let id = self.advancements.id_of(name)?;
        let criteria = criteria.iter().filter_map(|criterion| Some((criterion.as_str().into(), self.advancements.criterion_done(id, criterion)?))).collect();
        Some(AdvancementFacts { done: self.advancements.is_done(id), criteria })
    }

    pub(super) fn player_facts(&self) -> PlayerFacts {
        let queries = player_queries();
        PlayerFacts {
            level: self.experience_level(),
            food: self.food_level(),
            saturation: self.food.saturation(),
            game_mode: self.game_mode,
            stats: queries.stats.iter().map(|&(kind, value)| ((kind, value), self.stats.value(StatKey { kind, value }))).collect(),
            recipes: queries.recipes.iter().filter(|recipe| self.recipe_book.contains(recipe)).map(|recipe| recipe.as_str().into()).collect(),
            advancements: queries.advancements.iter().filter_map(|(name, criteria)| Some((name.as_str().into(), self.advancement_facts(name, criteria)?))).collect(),
            looking_at: self.store_facts.looking_at.clone(),
            input: self.last_input,
        }
    }
}
