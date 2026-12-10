import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.EnumSet;
import java.util.HashSet;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.atomic.AtomicLong;
import java.util.function.Supplier;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Holder;
import net.minecraft.core.SectionPos;
import net.minecraft.core.registries.Registries;
import net.minecraft.resources.Identifier;
import net.minecraft.resources.ResourceKey;
import net.minecraft.server.level.ServerChunkCache;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.WorldGenRegion;
import net.minecraft.util.StaticCache2D;
import net.minecraft.world.level.BlockGetter;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.LevelHeightAccessor;
import net.minecraft.world.level.LightLayer;
import net.minecraft.world.level.StructureManager;
import net.minecraft.world.level.WorldGenLevel;
import net.minecraft.world.level.biome.Biome;
import net.minecraft.world.level.biome.BiomeManager;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.ChunkAccess;
import net.minecraft.world.level.chunk.ChunkGenerator;
import net.minecraft.world.level.chunk.DataLayer;
import net.minecraft.world.level.chunk.LightChunk;
import net.minecraft.world.level.chunk.LightChunkGetter;
import net.minecraft.world.level.chunk.ProtoChunk;
import net.minecraft.world.level.chunk.UpgradeData;
import net.minecraft.world.level.chunk.status.ChunkPyramid;
import net.minecraft.world.level.chunk.status.ChunkStatus;
import net.minecraft.world.level.dimension.BuiltinDimensionTypes;
import net.minecraft.world.level.dimension.DimensionType;
import net.minecraft.world.level.levelgen.Aquifer;
import net.minecraft.world.level.levelgen.Beardifier;
import net.minecraft.world.level.levelgen.Heightmap;
import net.minecraft.world.level.levelgen.NoiseBasedChunkGenerator;
import net.minecraft.world.level.levelgen.NoiseChunk;
import net.minecraft.world.level.levelgen.NoiseSettings;
import net.minecraft.world.level.levelgen.RandomState;
import net.minecraft.util.context.ContextMap;
import net.minecraft.world.level.biome.CachedChunkBiomeResolver;
import net.minecraft.world.level.biome.Climate;
import net.minecraft.world.level.biome.NoiseBiomeChunk;
import net.minecraft.world.level.biome.NoiseBiomeResolver;
import net.minecraft.world.level.chunk.CarvingMask;
import net.minecraft.world.level.chunk.PalettedContainerFactory;
import net.minecraft.world.level.levelgen.ChunkTerrainBuilder;
import net.minecraft.world.level.levelgen.VerticalAnchor;
import net.minecraft.world.level.levelgen.blending.Blender;
import net.minecraft.world.level.levelgen.densityfunction.DensityVolume;
import net.minecraft.world.level.levelgen.structure.BoundingBox;
import net.minecraft.world.level.lighting.LayerLightEventListener;
import net.minecraft.world.level.lighting.LevelLightEngine;
import net.minecraft.world.level.material.Fluid;
import net.minecraft.world.level.storage.LevelData;
import net.minecraft.world.ticks.WorldGenTickAccess;
import sun.misc.Unsafe;

final class PlacementRegion {
    static Unsafe unsafe;
    static Method doCreateNoiseBiomes;
    static Method createNoiseChunk;
    static Method generateCarvingMask;
    static Method writableArea;

    static class ShellChunkCache extends ServerChunkCache {
        ChunkGenerator generator;
        RandomState state;

        ShellChunkCache() {
            super(null, null, null, null, null, null, 0, 0, false, null);
        }

        @Override
        public ChunkGenerator getGenerator() {
            return this.generator;
        }

        @Override
        public RandomState randomState() {
            return this.state;
        }
    }

    static class ShellLevel extends ServerLevel {
        ShellChunkCache chunks;
        DimensionType type;
        int entityIds;
        long seed;
        net.minecraft.server.MinecraftServer server;
        StructureManager structures;

        ShellLevel() {
            super(null, null, null, null, null, null, null, false);
        }

        @Override
        public DimensionType dimensionType() {
            return this.type;
        }

        @Override
        public ServerChunkCache getChunkSource() {
            return this.chunks;
        }

        @Override
        public void updatePOIOnBlockStateChange(final BlockPos pos, final BlockState oldState, final BlockState newState) {
        }

        @Override
        public LevelLightEngine getLightEngine() {
            return UNLIT;
        }

        @Override
        public long getSeed() {
            return this.seed;
        }

        @Override
        public long getGameTime() {
            return 0L;
        }

        @Override
        public int getSeaLevel() {
            return this.chunks.generator.getSeaLevel();
        }

        @Override
        public net.minecraft.core.RegistryAccess registryAccess() {
            return StructureParity.registries;
        }

        @Override
        public StructureManager structureManager() {
            return this.structures;
        }

        @Override
        public net.minecraft.server.MinecraftServer getServer() {
            return this.server;
        }

        @Override
        public net.minecraft.world.Difficulty getDifficulty() {
            return net.minecraft.world.Difficulty.NORMAL;
        }

        @Override
        public long getOverworldClockTime() {
            return 0L;
        }

        @Override
        public float getMoonBrightness(final BlockPos pos) {
            return 1.0F;
        }

        @Override
        public int getNextEntityId() {
            return ++this.entityIds;
        }

        @Override
        public net.minecraft.world.flag.FeatureFlagSet enabledFeatures() {
            return net.minecraft.world.flag.FeatureFlags.DEFAULT_FLAGS;
        }
    }

    static final LayerLightEventListener UNLIT_SKY = new LayerLightEventListener() {
        public DataLayer getDataLayerData(final SectionPos pos) {
            return null;
        }

        public int getLightValue(final BlockPos pos) {
            return 15;
        }

        public void checkBlock(final BlockPos pos) {
        }

        public boolean hasLightWork() {
            return false;
        }

        public int runLightUpdates() {
            return 0;
        }

        public void updateSectionStatus(final SectionPos pos, final boolean sectionEmpty) {
        }

        public void setLightEnabled(final ChunkPos pos, final boolean enable) {
        }

        public void propagateLightSources(final ChunkPos pos) {
        }
    };

    static final LevelLightEngine UNLIT = new LevelLightEngine(new LightChunkGetter() {
        public LightChunk getChunkForLighting(final int x, final int z) {
            return null;
        }

        public BlockGetter getLevel() {
            return null;
        }
    }, false, false) {
        @Override
        public LayerLightEventListener getLayerListener(final LightLayer layer) {
            return layer == LightLayer.SKY ? UNLIT_SKY : LayerLightEventListener.DummyLightLayerEventListener.INSTANCE;
        }

        @Override
        public int getRawBrightness(final BlockPos pos, final int skyDampen) {
            return Math.max(0, 15 - skyDampen);
        }
    };

    static void setup() throws Exception {
        Field theUnsafe = Unsafe.class.getDeclaredField("theUnsafe");
        theUnsafe.setAccessible(true);
        unsafe = (Unsafe) theUnsafe.get(null);
        doCreateNoiseBiomes = ChunkGenerator.class.getDeclaredMethod(
            "doCreateNoiseBiomes", Blender.class, RandomState.class, ProtoChunk.class, PalettedContainerFactory.class
        );
        createNoiseChunk = NoiseBasedChunkGenerator.class.getDeclaredMethod("createNoiseChunk", RandomState.class, DensityVolume.class, ContextMap.class);
        generateCarvingMask = NoiseBasedChunkGenerator.class.getDeclaredMethod(
            "generateCarvingMask", ChunkAccess.class, Blender.class, RandomState.class, WorldGenRegion.class, NoiseBiomeResolver.class,
            LevelHeightAccessor.class, VerticalAnchor.Context.class
        );
        writableArea = ChunkGenerator.class.getDeclaredMethod("getWritableArea", ChunkAccess.class);
        for (Method method : new Method[] {doCreateNoiseBiomes, createNoiseChunk, generateCarvingMask, writableArea}) {
            method.setAccessible(true);
        }
    }

    static void set(Object target, String name, Object value) throws Exception {
        Field field = target.getClass().getDeclaredField(name);
        field.setAccessible(true);
        field.set(target, value);
    }

    static DimensionType dimensionType(ResourceKey<Level> level) {
        ResourceKey<DimensionType> key = level == Level.NETHER ? BuiltinDimensionTypes.NETHER : level == Level.END ? BuiltinDimensionTypes.END : BuiltinDimensionTypes.OVERWORLD;
        return StructureParity.registries.lookupOrThrow(Registries.DIMENSION_TYPE).getOrThrow(key).value();
    }

    /** 26.4 upscaleBiomes: the center's block biomes from the 3x3 chunks' noise biomes. */
    static void upscale(long seed, ProtoChunk[] chunks) {
        ProtoChunk center = chunks[4];
        ChunkPos pos = center.getPos();
        NoiseBiomeResolver noiseBiomes = (quartX, quartY, quartZ) -> {
            int dx = (quartX >> 2) - pos.x() + 1;
            int dz = (quartZ >> 2) - pos.z() + 1;
            if (dx < 0 || dx > 2 || dz < 0 || dz > 2) {
                throw new IllegalStateException("the biome at quart " + quartX + "," + quartZ + " is outside the region");
            }
            NoiseBiomeChunk chunk = chunks[dz * 3 + dx].getNoiseBiomeChunk();
            return chunk.getNoiseBiome(quartX, quartY, quartZ);
        };
        center.fillBiomes(new CachedChunkBiomeResolver(center, noiseBiomes, BiomeManager.obfuscateSeed(seed)));
        center.setPersistedStatus(ChunkStatus.BIOMES);
    }

    static void primeTerrainHeightmaps(ProtoChunk center) {
        Heightmap.primeHeightmaps(center, EnumSet.of(Heightmap.Types.MOTION_BLOCKING, Heightmap.Types.MOTION_BLOCKING_NO_LEAVES, Heightmap.Types.OCEAN_FLOOR, Heightmap.Types.WORLD_SURFACE));
        Heightmap.copyHeightmap(center, Heightmap.Types.WORLD_SURFACE, Heightmap.Types.WORLD_SURFACE_WG);
        Heightmap.copyHeightmap(center, Heightmap.Types.OCEAN_FLOOR, Heightmap.Types.OCEAN_FLOOR_WG);
        center.setPersistedStatus(ChunkStatus.TERRAIN);
    }

    @SuppressWarnings("unchecked")
    static void buildTerrain(long seed, RandomState state, StructureParity.Dimension dimension, ProtoChunk[] around, WorldGenLevel level) throws Exception {
        ProtoChunk center = around[4];
        dimension.generator().createReferences(level, new StructureManager(null, null, null), center);
        upscale(seed, around);
        if (dimension.generator() instanceof net.minecraft.world.level.levelgen.FlatLevelSource flat) {
            flat.buildTerrain(center, Blender.empty(), state, null, null, Set.of()).join();
            primeTerrainHeightmaps(center);
            return;
        }
        NoiseBasedChunkGenerator generator = dimension.noise();
        Beardifier beardifier = Beardifier.forStructuresInChunk(new StructureManager(level, null, null), center.getPos());
        NoiseSettings noise = dimension.settings().noiseSettings().clampToHeightAccessor(center.getHeightAccessorForGeneration());
        if (noise.height() > 0) {
            ChunkPos pos = center.getPos();
            DensityVolume volume = new DensityVolume(16, noise.height(), 16, pos.getMinBlockX(), noise.minY(), pos.getMinBlockZ());
            ContextMap fields = ContextMap.builder().set(Beardifier.CONTEXT_KEY, beardifier).build();
            try (NoiseChunk noiseChunk = (NoiseChunk) createNoiseChunk.invoke(generator, state, volume, fields)) {
                Climate.Sampler sampler = dimension.settings().noiseRouter().createClimateSampler(noiseChunk.cachingSamplers());
                NoiseBiomeResolver resolver = generator.getBiomeSource().createResolver(sampler);
                CarvingMask mask = (CarvingMask) generateCarvingMask.invoke(
                    generator, center, Blender.empty(), state, null, resolver, center.getHeightAccessorForGeneration(), state.verticalAnchors()
                );
                Set<Holder<Biome>> possible = center.collectBiomesInPalette(new HashSet<>());
                ChunkTerrainBuilder builder = new ChunkTerrainBuilder(
                    state, noiseChunk.cachingSamplers(), noiseChunk.volumeWithBlocks(), dimension.settings().materialRule().value(), center, possible
                );
                builder.fillChunk(center, noiseChunk, mask);
            }
        }
        primeTerrainHeightmaps(center);
    }

    static ProtoChunk[] terrain(long seed, RandomState state, StructureParity.Dimension dimension, ChunkPos target, Map<Long, ProtoChunk> view) throws Exception {
        var structures = StructureParity.registries.lookupOrThrow(Registries.STRUCTURE);
        ProtoChunk[] biomes = new ProtoChunk[25];
        for (int i = 0; i < 25; i++) {
            ChunkPos pos = new ChunkPos(target.x() + i % 5 - 2, target.z() + i / 5 - 2);
            biomes[i] = BeardParity.target(pos, dimension.minY(), dimension.height(), StructureParity.containers, structures);
            ProtoChunk source = view.get(pos.pack());
            if (source != null) {
                biomes[i].setAllStarts(source.getAllStarts());
            }
            view.put(pos.pack(), biomes[i]);
            doCreateNoiseBiomes.invoke(dimension.generator(), Blender.empty(), state, biomes[i], StructureParity.containers);
            biomes[i].setPersistedStatus(ChunkStatus.NOISE_BIOMES);
        }
        WorldGenLevel level = StructureParity.level(view, StructureParity.emptyChunk(dimension, 0, 0));
        ProtoChunk[] region = new ProtoChunk[9];
        for (int j = 0; j < 9; j++) {
            ProtoChunk[] around = new ProtoChunk[9];
            for (int k = 0; k < 9; k++) {
                around[k] = biomes[(j / 3 + k / 3) * 5 + j % 3 + k % 3];
            }
            buildTerrain(seed, state, dimension, around, level);
            region[j] = around[4];
        }
        return region;
    }

    static WorldGenRegion region(long seed, StructureParity.Dimension dimension, RandomState state, ProtoChunk[] chunks, Map<Long, ProtoChunk> view) throws Exception {
        ShellChunkCache chunkCache = (ShellChunkCache) unsafe.allocateInstance(ShellChunkCache.class);
        chunkCache.generator = dimension.generator();
        chunkCache.state = state;
        ShellLevel level = (ShellLevel) unsafe.allocateInstance(ShellLevel.class);
        level.chunks = chunkCache;
        level.type = dimensionType(dimension.level());
        level.server = shellServer();
        level.seed = seed;
        ChunkPos centerPos = chunks[4].getPos();
        LevelHeightAccessor height = LevelHeightAccessor.create(dimension.minY(), dimension.height());
        StaticCache2D<ChunkAccess> cache = StaticCache2D.create(centerPos.x(), centerPos.z(), 8, (x, z) -> {
            int dx = x - centerPos.x() + 1;
            int dz = z - centerPos.z() + 1;
            if (dx >= 0 && dx < 3 && dz >= 0 && dz < 3) {
                return chunks[dz * 3 + dx];
            }
            ProtoChunk chunk = new ProtoChunk(new ChunkPos(x, z), UpgradeData.EMPTY, height, StructureParity.containers, null);
            ProtoChunk source = view.get(ChunkPos.pack(x, z));
            if (source != null) {
                chunk.setAllStarts(source.getAllStarts());
            }
            chunk.setPersistedStatus(ChunkStatus.STRUCTURE_STARTS);
            return chunk;
        });
        WorldGenRegion region = (WorldGenRegion) unsafe.allocateInstance(WorldGenRegion.class);
        set(region, "cache", cache);
        set(region, "center", chunks[4]);
        set(region, "level", level);
        set(region, "seed", seed);
        set(region, "levelData", java.lang.reflect.Proxy.newProxyInstance(
            LevelData.class.getClassLoader(), new Class<?>[] {LevelData.class}, (proxy, method, arguments) -> {
                Class<?> type = method.getReturnType();
                if (type == long.class) {
                    return 0L;
                }
                if (type == int.class) {
                    return 0;
                }
                return type == boolean.class ? false : null;
            }));
        set(region, "random", state.getOrCreateRandomFactory(Identifier.withDefaultNamespace("worldgen_region_random")).at(centerPos.getWorldPosition()));
        set(region, "dimensionType", level.type);
        set(region, "blockTicks", new WorldGenTickAccess<Block>(pos -> region.getChunk(pos).getBlockTicks()));
        set(region, "fluidTicks", new WorldGenTickAccess<Fluid>(pos -> region.getChunk(pos).getFluidTicks()));
        set(region, "generatingStep", ChunkPyramid.GENERATION_PYRAMID.getStepTo(ChunkStatus.FEATURES));
        set(region, "subTickCount", new AtomicLong());
        set(region, "centerChunkX", centerPos.x());
        set(region, "centerChunkZ", centerPos.z());
        set(region, "writeRadius", 1);
        var attributes = net.minecraft.world.attribute.EnvironmentAttributeSystem.builder().addStaticLayers(region).build();
        set(region, "environmentAttributes", attributes);
        Field levelAttributes = ServerLevel.class.getDeclaredField("environmentAttributes");
        levelAttributes.setAccessible(true);
        levelAttributes.set(level, attributes);
        Field uncachedBiomes = ServerLevel.class.getDeclaredField("uncachedBiomeResolver");
        uncachedBiomes.setAccessible(true);
        uncachedBiomes.set(level, new BiomeManager(dimension.generator().getBiomeSource().createUncachedResolver(state), BiomeManager.obfuscateSeed(seed)));
        level.structures = new StructureManager(region, null, null);
        return region;
    }

    static net.minecraft.server.MinecraftServer shellServer;

    static net.minecraft.server.MinecraftServer shellServer() throws Exception {
        if (shellServer == null) {
            shellServer = (net.minecraft.server.MinecraftServer) unsafe.allocateInstance(net.minecraft.server.dedicated.DedicatedServer.class);
            Field subscribers = net.minecraft.server.MinecraftServer.class.getDeclaredField("debugSubscribers");
            subscribers.setAccessible(true);
            subscribers.set(shellServer, new net.minecraft.util.debug.ServerDebugSubscribers(shellServer));
            Field templates = net.minecraft.server.MinecraftServer.class.getDeclaredField("structureTemplateManager");
            templates.setAccessible(true);
            templates.set(shellServer, StructureParity.templates);
        }
        return shellServer;
    }

    static BoundingBox writableArea(ChunkAccess chunk) throws Exception {
        return (BoundingBox) writableArea.invoke(null, chunk);
    }
}
