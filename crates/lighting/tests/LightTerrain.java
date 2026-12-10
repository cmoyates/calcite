import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.Iterator;
import java.util.List;
import java.util.Map;
import java.util.Set;
import net.minecraft.core.Holder;
import net.minecraft.core.HolderGetter;
import net.minecraft.core.HolderLookup;
import net.minecraft.core.IdMap;
import net.minecraft.core.Registry;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.data.registries.VanillaRegistries;
import net.minecraft.resources.Identifier;
import net.minecraft.resources.ResourceKey;
import net.minecraft.server.level.WorldGenRegion;
import net.minecraft.server.packs.PackType;
import net.minecraft.server.packs.repository.ServerPacksSource;
import net.minecraft.server.packs.resources.MultiPackResourceManager;
import net.minecraft.tags.TagLoader;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.LevelHeightAccessor;
import net.minecraft.world.level.biome.Biome;
import net.minecraft.world.level.biome.BiomeManager;
import net.minecraft.world.level.biome.Biomes;
import net.minecraft.world.level.biome.MultiNoiseBiomeSource;
import net.minecraft.world.level.biome.MultiNoiseBiomeSourceParameterList;
import net.minecraft.world.level.biome.MultiNoiseBiomeSourceParameterLists;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.chunk.ChunkAccess;
import net.minecraft.world.level.chunk.ChunkGenerator;
import net.minecraft.world.level.chunk.PalettedContainerFactory;
import net.minecraft.world.level.chunk.ProtoChunk;
import net.minecraft.world.level.chunk.Strategy;
import net.minecraft.world.level.chunk.UpgradeData;
import net.minecraft.world.level.chunk.status.ChunkStatus;
import net.minecraft.world.level.levelgen.NoiseBasedChunkGenerator;
import net.minecraft.world.level.levelgen.NoiseChunk;
import net.minecraft.world.level.levelgen.NoiseGeneratorSettings;
import net.minecraft.world.level.levelgen.NoiseSettings;
import net.minecraft.world.level.levelgen.RandomState;
import net.minecraft.world.level.levelgen.ChunkTerrainBuilder;
import net.minecraft.world.level.levelgen.VerticalAnchor;
import net.minecraft.util.context.ContextMap;
import net.minecraft.world.level.biome.CachedChunkBiomeResolver;
import net.minecraft.world.level.biome.Climate;
import net.minecraft.world.level.biome.NoiseBiomeResolver;
import net.minecraft.world.level.chunk.CarvingMask;
import net.minecraft.world.level.levelgen.blending.Blender;
import net.minecraft.world.level.levelgen.densityfunction.DensityVolume;

final class LightTerrain {
    static PalettedContainerFactory containers;
    static HolderLookup.Provider lookup;
    static Method doCreateNoiseBiomes;
    static Method createNoiseChunk;
    static Method generateCarvingMask;
    static NoiseBasedChunkGenerator overworld;
    static NoiseGeneratorSettings overworldSettings;
    static final Map<Long, RandomState> states = new HashMap<>();

    static void setUp() throws ReflectiveOperationException {
        doCreateNoiseBiomes = ChunkGenerator.class.getDeclaredMethod(
            "doCreateNoiseBiomes", Blender.class, RandomState.class, ProtoChunk.class, PalettedContainerFactory.class
        );
        doCreateNoiseBiomes.setAccessible(true);
        createNoiseChunk = NoiseBasedChunkGenerator.class.getDeclaredMethod("createNoiseChunk", RandomState.class, DensityVolume.class, ContextMap.class);
        createNoiseChunk.setAccessible(true);
        generateCarvingMask = NoiseBasedChunkGenerator.class.getDeclaredMethod(
            "generateCarvingMask", ChunkAccess.class, Blender.class, RandomState.class, WorldGenRegion.class, NoiseBiomeResolver.class,
            LevelHeightAccessor.class, VerticalAnchor.Context.class
        );
        generateCarvingMask.setAccessible(true);
        MultiPackResourceManager resources = new MultiPackResourceManager(PackType.SERVER_DATA, List.of(ServerPacksSource.createVanillaPackSource().fullResources()));
        TagLoader.loadTagsForExistingRegistries(resources, new RegistryAccess.ImmutableRegistryAccess(List.<Registry<?>>of(BuiltInRegistries.BLOCK))).forEach(Registry.PendingTags::apply);
        lookup = VanillaRegistries.createWorldLookup();
        HolderLookup.RegistryLookup<Biome> biomes = lookup.lookupOrThrow(Registries.BIOME);
        containers = new PalettedContainerFactory(
            Strategy.createForBlockStates(Block.BLOCK_STATE_REGISTRY), Blocks.AIR.defaultBlockState(), null,
            biomes.getOrThrow(Biomes.PLAINS), Strategy.createForNoiseBiomes(biomeIds(biomes)), null, Strategy.createForBiomes(biomeIds(biomes)), null
        );
        HolderGetter<NoiseGeneratorSettings> settings = lookup.lookupOrThrow(Registries.NOISE_SETTINGS);
        Holder<NoiseGeneratorSettings> overworldHolder = settings.getOrThrow(ResourceKey.create(Registries.NOISE_SETTINGS, Identifier.withDefaultNamespace("overworld")));
        overworldSettings = overworldHolder.value();
        HolderGetter<MultiNoiseBiomeSourceParameterList> presets = lookup.lookupOrThrow(Registries.MULTI_NOISE_BIOME_SOURCE_PARAMETER_LIST);
        overworld = new NoiseBasedChunkGenerator(MultiNoiseBiomeSource.createFromPreset(presets.getOrThrow(MultiNoiseBiomeSourceParameterLists.OVERWORLD)), overworldHolder);
    }

    static ProtoChunk empty(ChunkPos pos, LevelHeightAccessor heights) {
        return new ProtoChunk(pos, UpgradeData.EMPTY, heights, containers, null);
    }

    /** 26.4: noise biomes for the 3x3, the center upscaled, then ChunkTerrainBuilder with the carving mask. */
    static ProtoChunk generate(long seed, int chunkX, int chunkZ) throws ReflectiveOperationException {
        RandomState state = states.computeIfAbsent(seed, s -> RandomState.createForTesting(lookup.lookupOrThrow(Registries.NOISE), s, overworldSettings));
        ProtoChunk[] chunks = new ProtoChunk[9];
        for (int i = 0; i < 9; i++) {
            chunks[i] = empty(new ChunkPos(chunkX + i % 3 - 1, chunkZ + i / 3 - 1), LevelHeightAccessor.create(-64, 384));
            doCreateNoiseBiomes.invoke(overworld, Blender.empty(), state, chunks[i], containers);
            chunks[i].setPersistedStatus(ChunkStatus.NOISE_BIOMES);
        }
        ProtoChunk center = chunks[4];
        ChunkPos pos = center.getPos();
        NoiseBiomeResolver noiseBiomes = (quartX, quartY, quartZ) -> {
            int dx = (quartX >> 2) - pos.x() + 1;
            int dz = (quartZ >> 2) - pos.z() + 1;
            if (dx < 0 || dx > 2 || dz < 0 || dz > 2) {
                throw new IllegalStateException("the biome at quart " + quartX + "," + quartZ + " is outside the region");
            }
            return chunks[dz * 3 + dx].getNoiseBiomeChunk().getNoiseBiome(quartX, quartY, quartZ);
        };
        center.fillBiomes(new CachedChunkBiomeResolver(center, noiseBiomes, BiomeManager.obfuscateSeed(seed)));
        center.setPersistedStatus(ChunkStatus.BIOMES);
        NoiseSettings noise = overworldSettings.noiseSettings().clampToHeightAccessor(center.getHeightAccessorForGeneration());
        DensityVolume volume = new DensityVolume(16, noise.height(), 16, pos.getMinBlockX(), noise.minY(), pos.getMinBlockZ());
        try (NoiseChunk noiseChunk = (NoiseChunk) createNoiseChunk.invoke(overworld, state, volume, ContextMap.EMPTY)) {
            Climate.Sampler sampler = overworldSettings.noiseRouter().createClimateSampler(noiseChunk.cachingSamplers());
            NoiseBiomeResolver resolver = overworld.getBiomeSource().createResolver(sampler);
            CarvingMask mask = (CarvingMask) generateCarvingMask.invoke(
                overworld, center, Blender.empty(), state, null, resolver, center.getHeightAccessorForGeneration(), state.verticalAnchors()
            );
            Set<Holder<Biome>> possible = center.collectBiomesInPalette(new HashSet<>());
            new ChunkTerrainBuilder(state, noiseChunk.cachingSamplers(), noiseChunk.volumeWithBlocks(), overworldSettings.materialRule().value(), center, possible)
                .fillChunk(center, noiseChunk, mask);
        }
        return center;
    }

    static IdMap<Holder<Biome>> biomeIds(HolderLookup.RegistryLookup<Biome> biomes) {
        List<Holder<Biome>> holders = new ArrayList<>(biomes.listElements().toList());
        Map<ResourceKey<Biome>, Integer> ids = new HashMap<>();
        for (int i = 0; i < holders.size(); i++) {
            ids.put(holders.get(i).unwrapKey().orElseThrow(), i);
        }
        return new IdMap<>() {
            public int getId(Holder<Biome> holder) {
                return ids.getOrDefault(holder.unwrapKey().orElseThrow(), -1);
            }

            public Holder<Biome> byId(int id) {
                return id >= 0 && id < holders.size() ? holders.get(id) : null;
            }

            public int size() {
                return holders.size();
            }

            public Iterator<Holder<Biome>> iterator() {
                return holders.iterator();
            }
        };
    }
}
