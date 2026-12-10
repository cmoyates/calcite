import java.io.BufferedWriter;
import java.io.IOException;
import java.lang.reflect.Proxy;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.Set;
import net.minecraft.SharedConstants;
import net.minecraft.core.Holder;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.data.worldgen.BootstrapContext;
import net.minecraft.resources.ResourceKey;
import net.minecraft.server.Bootstrap;
import net.minecraft.sounds.SoundEvent;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.sounds.BlockSoundSet;
import net.minecraft.world.level.block.sounds.BlockSoundSets;
import net.minecraft.world.level.block.state.BlockState;

// Since 26.4 block sounds are the block_sound_set registry: each state names a set, and the vanilla sets come from
// BlockSoundSets.bootstrap. A set may leave out a sound (cactus flower has no step sound), written as -1.
public class BlockSounds {
    // The minecraft:sounds_wooden block sound set tag.
    static final Set<ResourceKey<BlockSoundSet>> WOODEN = Set.of(
        BlockSoundSets.WOOD, BlockSoundSets.NETHER_WOOD, BlockSoundSets.STEM, BlockSoundSets.CHERRY_WOOD, BlockSoundSets.BAMBOO_WOOD
    );

    static int sound(Optional<Holder<SoundEvent>> sound) {
        return sound.map(holder -> BuiltInRegistries.SOUND_EVENT.getId(holder.value())).orElse(-1);
    }

    static String describe(BlockSoundSet set, boolean wooden) {
        return "[" + sound(set.stepSound())
            + "," + Float.floatToRawIntBits(set.volume())
            + "," + Float.floatToRawIntBits(set.pitch())
            + "," + (wooden ? 1 : 0) + "]";
    }

    @SuppressWarnings("unchecked")
    static Map<ResourceKey<BlockSoundSet>, BlockSoundSet> vanillaSets() {
        Map<ResourceKey<BlockSoundSet>, BlockSoundSet> sets = new HashMap<>();
        BootstrapContext<BlockSoundSet> context = (BootstrapContext<BlockSoundSet>) Proxy.newProxyInstance(
            BlockSounds.class.getClassLoader(),
            new Class<?>[] {BootstrapContext.class},
            (proxy, method, arguments) -> {
                if (!method.getName().equals("register")) {
                    throw new UnsupportedOperationException(method.getName());
                }
                sets.put((ResourceKey<BlockSoundSet>) arguments[0], (BlockSoundSet) arguments[1]);
                return null;
            });
        BlockSoundSets.bootstrap(context);
        return sets;
    }

    public static void main(String[] args) throws IOException {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        Map<ResourceKey<BlockSoundSet>, BlockSoundSet> sets = vanillaSets();
        Map<String, Integer> typeIds = new HashMap<>();
        List<String> types = new ArrayList<>();
        StringBuilder states = new StringBuilder();
        for (int id = 0; id < Block.BLOCK_STATE_REGISTRY.size(); id++) {
            BlockState state = Block.BLOCK_STATE_REGISTRY.byId(id);
            Optional<ResourceKey<BlockSoundSet>> key = state.getSounds();
            BlockSoundSet set = key.map(sets::get).orElse(BlockSoundSet.EMPTY);
            if (set == null) {
                throw new IllegalStateException(state + " uses the unknown sound set " + key.get());
            }
            String described = describe(set, key.isPresent() && WOODEN.contains(key.get()));
            Integer typeId = typeIds.get(described);
            if (typeId == null) {
                typeId = types.size();
                typeIds.put(described, typeId);
                types.add(described);
            }
            if (id > 0) {
                states.append(',');
            }
            states.append('[').append(typeId).append(',').append(BuiltInRegistries.BLOCK.getId(state.getBlock())).append(']');
        }
        try (BufferedWriter out = Files.newBufferedWriter(Path.of(args[0]), StandardCharsets.UTF_8)) {
            out.write("{\"types\":[");
            out.write(String.join(",", types));
            out.write("],\"states\":[");
            out.write(states.toString());
            out.write("]}");
        }
    }
}
