import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import com.mojang.brigadier.arguments.ArgumentType;
import com.mojang.brigadier.arguments.IntegerArgumentType;
import net.minecraft.commands.arguments.BrigadierWrapperArgument;
import net.minecraft.commands.arguments.SerializableArgument;
import java.nio.file.Files;
import java.nio.file.Path;
import net.minecraft.SharedConstants;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.level.gamerules.GameRule;
import net.minecraft.world.level.gamerules.GameRuleType;

public class GameRuleDefinitions {
    static IntegerArgumentType brigadierInteger(ArgumentType<?> type) throws ReflectiveOperationException {
        Object wrapped = SerializableArgument.unwrapOrThrow(type);
        java.lang.reflect.Field original = BrigadierWrapperArgument.class.getDeclaredField("original");
        original.setAccessible(true);
        return (IntegerArgumentType) original.get(wrapped);
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        JsonArray rules = new JsonArray();
        for (int id = 0; id < BuiltInRegistries.GAME_RULE.size(); id++) {
            GameRule<?> rule = BuiltInRegistries.GAME_RULE.byId(id);
            JsonObject entry = new JsonObject();
            entry.addProperty("id", rule.id());
            entry.addProperty("enabled", rule.isEnabled(FeatureFlags.DEFAULT_FLAGS));
            JsonArray features = new JsonArray();
            FeatureFlags.REGISTRY.toNames(rule.requiredFeatures()).forEach(name -> features.add(name.toString()));
            entry.add("features", features);
            if (rule.gameRuleType() == GameRuleType.BOOL) {
                entry.addProperty("type", "bool");
                entry.addProperty("default", (Boolean) rule.defaultValue());
            } else if (rule.gameRuleType() == GameRuleType.INT) {
                // 26.4 wraps brigadier types: the rule's argument is an IntegerArgument around an IntegerArgumentType.
                IntegerArgumentType argument = brigadierInteger(rule.argument());
                entry.addProperty("type", "int");
                entry.addProperty("default", (Integer) rule.defaultValue());
                entry.addProperty("min", argument.getMinimum());
                entry.addProperty("max", argument.getMaximum());
            } else {
                throw new IllegalStateException(rule.id() + " has an unknown type " + rule.gameRuleType());
            }
            rules.add(entry);
        }
        Files.writeString(Path.of(args[0]), rules.toString());
    }
}
