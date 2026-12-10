import it.unimi.dsi.fastutil.shorts.ShortList;
import java.io.BufferedOutputStream;
import java.io.PrintStream;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.EnumSet;
import java.util.HashMap;
import java.util.Iterator;
import java.util.List;
import java.util.Map;
import java.util.HashSet;
import java.util.Set;
import java.util.function.Supplier;
import com.mojang.datafixers.util.Pair;
import net.minecraft.SharedConstants;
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
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.WorldGenRegion;
import net.minecraft.server.packs.PackType;
import net.minecraft.server.packs.repository.ServerPacksSource;
import net.minecraft.server.packs.resources.MultiPackResourceManager;
import net.minecraft.tags.TagLoader;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.LevelHeightAccessor;
import net.minecraft.world.level.biome.Biome;
import net.minecraft.world.level.biome.BiomeManager;
import net.minecraft.world.level.biome.BiomeSource;
import net.minecraft.world.level.biome.Biomes;
import net.minecraft.world.level.biome.Climate;
import net.minecraft.world.level.biome.MultiNoiseBiomeSource;
import net.minecraft.world.level.biome.MultiNoiseBiomeSourceParameterList;
import net.minecraft.world.level.biome.MultiNoiseBiomeSourceParameterLists;
import net.minecraft.world.level.biome.TheEndBiomeSource;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.chunk.ChunkAccess;
import net.minecraft.world.level.chunk.ChunkGenerator;
import net.minecraft.world.level.chunk.LevelChunkSection;
import net.minecraft.world.level.chunk.PalettedContainerFactory;
import net.minecraft.world.level.chunk.ProtoChunk;
import net.minecraft.world.level.chunk.Strategy;
import net.minecraft.world.level.chunk.UpgradeData;
import net.minecraft.world.level.chunk.status.ChunkStatus;
import net.minecraft.world.level.levelgen.Aquifer;
import net.minecraft.world.level.levelgen.Beardifier;
import net.minecraft.world.level.levelgen.Heightmap;
import net.minecraft.world.level.levelgen.NoiseBasedChunkGenerator;
import net.minecraft.world.level.levelgen.NoiseChunk;
import net.minecraft.world.level.levelgen.NoiseGeneratorSettings;
import net.minecraft.world.level.levelgen.NoiseSettings;
import net.minecraft.world.level.levelgen.RandomState;
import net.minecraft.world.level.levelgen.blending.Blender;
import net.minecraft.world.level.levelgen.densityfunction.DensityVolume;
import net.minecraft.util.context.ContextMap;
import net.minecraft.world.level.biome.CachedChunkBiomeResolver;
import net.minecraft.world.level.biome.NoiseBiomeResolver;
import net.minecraft.world.level.chunk.CarvingMask;
import net.minecraft.world.level.levelgen.ChunkTerrainBuilder;
import net.minecraft.world.level.levelgen.VerticalAnchor;
import net.minecraft.world.level.biome.NoiseBiomeChunk;
import net.minecraft.world.level.levelgen.synth.NormalNoise;

public class ChunkParity {
    static final long[] SEEDS = {0L, 1L, -1L, 42L, 123456789L, -8935476845738935L};
    static final String[] SETTINGS = {"overworld", "nether", "end", "caves", "floating_islands", "amplified", "large_biomes"};
    static final int[][] CHUNKS = {{0, 0}, {-1, -1}, {-3, -7}, {5, 12}, {100, -40}, {-1234567, 1500000}};
    static final int[][] FEATURE_CHUNKS = {
        {-136, 147}, {5, -219}, {37, -109}, {26, -111}, {-90, -143}, {23, -19}, {-1, -11},
        {41, 52}, {-211, 205}, {-39, -62}, {-114, 145}, {-32, -20}, {-24, -24}, {-12, 9}, {0, 18}
    };
    static final int[][] COLUMNS = {{0, 0}, {7, 9}, {15, 15}, {3, 12}};
    static PrintStream out;
    static Method doCreateNoiseBiomes;
    static Method createNoiseChunk;
    static Method generateCarvingMask;
    static PalettedContainerFactory containers;

    record Generator(NoiseBasedChunkGenerator generator, NoiseGeneratorSettings settings, int minY, int height) {}

    static int[] dimension(String settings) {
        return switch (settings) {
            case "nether", "end" -> new int[] {0, 256};
            default -> new int[] {-64, 384};
        };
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

    static void climate(String name, Holder<MultiNoiseBiomeSourceParameterList> preset) {
        List<Pair<Climate.ParameterPoint, Holder<Biome>>> values = preset.value().parameters().values();
        for (int i = 0; i < values.size(); i++) {
            Climate.ParameterPoint point = values.get(i).getFirst();
            StringBuilder line = new StringBuilder("climate " + name + " " + i + " " + biomeName(values.get(i).getSecond()));
            for (Climate.Parameter parameter : List.of(point.temperature(), point.humidity(), point.continentalness(), point.erosion(), point.depth(), point.weirdness())) {
                line.append(' ').append(parameter.min()).append(',').append(parameter.max());
            }
            line.append(' ').append(point.offset());
            out.println(line);
        }
    }

    static String biomeName(Holder<Biome> biome) {
        return biome.unwrapKey().orElseThrow().identifier().toString();
    }

    /** The 3x3 chunks at noise_biomes, and the center upscaled to block biomes (26.4 upscaleBiomes). */
    static ProtoChunk[] region(long seed, RandomState state, Generator generator, int chunkX, int chunkZ) throws Exception {
        ProtoChunk[] chunks = new ProtoChunk[9];
        for (int i = 0; i < 9; i++) {
            ChunkPos pos = new ChunkPos(chunkX + i % 3 - 1, chunkZ + i / 3 - 1);
            chunks[i] = new ProtoChunk(pos, UpgradeData.EMPTY, LevelHeightAccessor.create(generator.minY(), generator.height()), containers, null);
            doCreateNoiseBiomes.invoke(generator.generator(), Blender.empty(), state, chunks[i], containers);
            chunks[i].setPersistedStatus(ChunkStatus.NOISE_BIOMES);
        }
        ProtoChunk center = chunks[4];
        NoiseBiomeResolver noiseBiomes = (quartX, quartY, quartZ) -> {
            int dx = (quartX >> 2) - chunkX + 1;
            int dz = (quartZ >> 2) - chunkZ + 1;
            if (dx < 0 || dx > 2 || dz < 0 || dz > 2) {
                throw new IllegalStateException("the biome at quart " + quartX + "," + quartZ + " is outside the region");
            }
            NoiseBiomeChunk chunk = chunks[dz * 3 + dx].getNoiseBiomeChunk();
            return chunk.getNoiseBiome(quartX, quartY, quartZ);
        };
        center.fillBiomes(new CachedChunkBiomeResolver(center, noiseBiomes, BiomeManager.obfuscateSeed(seed)));
        center.setPersistedStatus(ChunkStatus.BIOMES);
        return chunks;
    }

    static NoiseChunk noiseChunk(RandomState state, Generator generator, ChunkAccess chunk) throws Exception {
        NoiseSettings noise = generator.settings().noiseSettings().clampToHeightAccessor(chunk.getHeightAccessorForGeneration());
        if (noise.height() <= 0) {
            return null;
        }
        ChunkPos pos = chunk.getPos();
        DensityVolume volume = new DensityVolume(16, noise.height(), 16, pos.getMinBlockX(), noise.minY(), pos.getMinBlockZ());
        return (NoiseChunk) createNoiseChunk.invoke(generator.generator(), state, volume, ContextMap.EMPTY);
    }

    /** 26.4 buildTerrain, with or without the carving mask. */
    static void terrain(RandomState state, Generator generator, ProtoChunk chunk, boolean carve) throws Exception {
        NoiseChunk noiseChunk = noiseChunk(state, generator, chunk);
        if (noiseChunk == null) {
            return;
        }
        try (noiseChunk) {
            CarvingMask mask = null;
            if (carve) {
                Climate.Sampler sampler = generator.settings().noiseRouter().createClimateSampler(noiseChunk.cachingSamplers());
                NoiseBiomeResolver resolver = generator.generator().getBiomeSource().createResolver(sampler);
                mask = (CarvingMask) generateCarvingMask.invoke(
                    generator.generator(), chunk, Blender.empty(), state, carverRegion(generator, chunk), resolver,
                    chunk.getHeightAccessorForGeneration(), state.verticalAnchors()
                );
            }
            Set<Holder<Biome>> possible = chunk.collectBiomesInPalette(new HashSet<>());
            ChunkTerrainBuilder builder = new ChunkTerrainBuilder(
                state, noiseChunk.cachingSamplers(), noiseChunk.volumeWithBlocks(), generator.settings().materialRule().value(), chunk, possible
            );
            builder.fillChunk(chunk, noiseChunk, mask);
        }
    }

    static void primeTerrainHeightmaps(ProtoChunk chunk) {
        Heightmap.primeHeightmaps(chunk, EnumSet.of(Heightmap.Types.MOTION_BLOCKING, Heightmap.Types.MOTION_BLOCKING_NO_LEAVES, Heightmap.Types.OCEAN_FLOOR, Heightmap.Types.WORLD_SURFACE));
        Heightmap.copyHeightmap(chunk, Heightmap.Types.WORLD_SURFACE, Heightmap.Types.WORLD_SURFACE_WG);
        Heightmap.copyHeightmap(chunk, Heightmap.Types.OCEAN_FLOOR, Heightmap.Types.OCEAN_FLOOR_WG);
    }

    static final Map<Long, ProtoChunk> carverChunks = new HashMap<>();

    static void setField(Object target, String name, Object value) throws Exception {
        Field field = target.getClass().getDeclaredField(name);
        field.setAccessible(true);
        field.set(target, value);
    }

    static WorldGenRegion carverRegion(Generator generator, ProtoChunk center) throws Exception {
        Field theUnsafe = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        theUnsafe.setAccessible(true);
        sun.misc.Unsafe unsafe = (sun.misc.Unsafe) theUnsafe.get(null);
        ChunkPos centerPos = center.getPos();
        LevelHeightAccessor height = LevelHeightAccessor.create(generator.minY(), generator.height());
        net.minecraft.util.StaticCache2D<ChunkAccess> cache = net.minecraft.util.StaticCache2D.create(centerPos.x(), centerPos.z(), 8, (x, z) ->
            carverChunks.computeIfAbsent(((long) x << 32) | (z & 0xFFFFFFFFL), key -> new ProtoChunk(new ChunkPos(x, z), UpgradeData.EMPTY, height, containers, null)));
        WorldGenRegion region = (WorldGenRegion) unsafe.allocateInstance(WorldGenRegion.class);
        setField(region, "cache", cache);
        setField(region, "center", center);
        setField(region, "generatingStep", net.minecraft.world.level.chunk.status.ChunkPyramid.GENERATION_PYRAMID.getStepTo(ChunkStatus.TERRAIN));
        return region;
    }

    static long fnv(long hash, long value) {
        return (hash ^ (value & 0xFFFFFFFFL)) * 0x100000001b3L;
    }

    static void print(String prefix, ProtoChunk chunk) {
        StringBuilder noise = new StringBuilder();
        String lastNoise = null;
        int noiseCount = 0;
        int minQuartY = chunk.getMinY() >> 2;
        for (int y = 0; y < chunk.getHeight() >> 2; y++) {
            for (int z = 0; z < 4; z++) {
                for (int x = 0; x < 4; x++) {
                    String name = biomeName(chunk.getNoiseBiomeChunk().getNoiseBiome((chunk.getPos().x() << 2) + x, minQuartY + y, (chunk.getPos().z() << 2) + z));
                    if (name.equals(lastNoise)) {
                        noiseCount++;
                        continue;
                    }
                    if (lastNoise != null) {
                        noise.append(noise.isEmpty() ? "" : " ").append(lastNoise).append('*').append(noiseCount);
                    }
                    lastNoise = name;
                    noiseCount = 1;
                }
            }
        }
        noise.append(noise.isEmpty() ? "" : " ").append(lastNoise).append('*').append(noiseCount);
        out.println(prefix + " noise_biomes=" + noise);
        ShortList[] post = chunk.getPostProcessing();
        for (int index = 0; index < chunk.getSectionsCount(); index++) {
            LevelChunkSection section = chunk.getSection(index);
            int sectionY = chunk.getSectionYFromSectionIndex(index);
            long hash = 0xcbf29ce484222325L;
            for (int y = 0; y < 16; y++) {
                for (int z = 0; z < 16; z++) {
                    for (int x = 0; x < 16; x++) {
                        hash = fnv(hash, Block.BLOCK_STATE_REGISTRY.getId(section.getBlockState(x, y, z)));
                    }
                }
            }
            out.println(prefix + " section " + sectionY + " blocks=" + hash);
            StringBuilder biomes = new StringBuilder();
            String previous = null;
            int run = 0;
            for (int y = 0; y < 16; y++) {
                for (int z = 0; z < 16; z++) {
                    for (int x = 0; x < 16; x++) {
                        String name = biomeName(section.getBiome(x, y, z));
                        if (name.equals(previous)) {
                            run++;
                        } else {
                            if (previous != null) {
                                biomes.append(previous).append('*').append(run).append(' ');
                            }
                            previous = name;
                            run = 1;
                        }
                    }
                }
            }
            biomes.append(previous).append('*').append(run);
            out.println(prefix + " section " + sectionY + " biomes=" + biomes);
            ShortList marks = post[index];
            long postHash = 0xcbf29ce484222325L;
            int count = 0;
            if (marks != null) {
                for (int i = 0; i < marks.size(); i++) {
                    postHash = fnv(postHash, marks.getShort(i));
                }
                count = marks.size();
            }
            out.println(prefix + " section " + sectionY + " post=" + count + ":" + postHash);
        }
        for (Heightmap.Types type : new Heightmap.Types[] {Heightmap.Types.WORLD_SURFACE_WG, Heightmap.Types.OCEAN_FLOOR_WG}) {
            Heightmap heightmap = chunk.getOrCreateHeightmapUnprimed(type);
            StringBuilder line = new StringBuilder(prefix + " heightmap " + type.getSerializationKey() + "=");
            for (int z = 0; z < 16; z++) {
                for (int x = 0; x < 16; x++) {
                    line.append(heightmap.getFirstAvailable(x, z)).append(x == 15 && z == 15 ? "" : ",");
                }
            }
            out.println(line);
        }
        for (int[] column : COLUMNS) {
            StringBuilder line = new StringBuilder(prefix + " column " + column[0] + "," + column[1] + "=");
            int previous = -1;
            int run = 0;
            for (int index = 0; index < chunk.getSectionsCount(); index++) {
                LevelChunkSection section = chunk.getSection(index);
                for (int y = 0; y < 16; y++) {
                    int id = Block.BLOCK_STATE_REGISTRY.getId(section.getBlockState(column[0], y, column[1]));
                    if (id == previous) {
                        run++;
                    } else {
                        if (previous >= 0) {
                            line.append(previous).append('*').append(run).append(' ');
                        }
                        previous = id;
                        run = 1;
                    }
                }
            }
            line.append(previous).append('*').append(run);
            out.println(line);
        }
    }

    static final Heightmap.Types[] FINAL_HEIGHTMAPS = {
        Heightmap.Types.WORLD_SURFACE, Heightmap.Types.OCEAN_FLOOR, Heightmap.Types.MOTION_BLOCKING, Heightmap.Types.MOTION_BLOCKING_NO_LEAVES
    };

    static void printFinal(String prefix, ProtoChunk chunk) {
        Heightmap.primeHeightmaps(chunk, EnumSet.of(Heightmap.Types.MOTION_BLOCKING, Heightmap.Types.MOTION_BLOCKING_NO_LEAVES, Heightmap.Types.OCEAN_FLOOR, Heightmap.Types.WORLD_SURFACE));
        for (Heightmap.Types type : FINAL_HEIGHTMAPS) {
            Heightmap heightmap = chunk.getOrCreateHeightmapUnprimed(type);
            StringBuilder line = new StringBuilder(prefix + " heightmap " + type.getSerializationKey() + "=");
            for (int z = 0; z < 16; z++) {
                for (int x = 0; x < 16; x++) {
                    line.append(heightmap.getFirstAvailable(x, z)).append(x == 15 && z == 15 ? "" : ",");
                }
            }
            out.println(line);
        }
    }

    static Generator generator(HolderLookup.Provider lookup, String name) {
        HolderGetter<NoiseGeneratorSettings> settingsLookup = lookup.lookupOrThrow(Registries.NOISE_SETTINGS);
        Holder<NoiseGeneratorSettings> settings = settingsLookup.getOrThrow(ResourceKey.create(Registries.NOISE_SETTINGS, Identifier.withDefaultNamespace(name)));
        HolderGetter<MultiNoiseBiomeSourceParameterList> presets = lookup.lookupOrThrow(Registries.MULTI_NOISE_BIOME_SOURCE_PARAMETER_LIST);
        BiomeSource source = switch (name) {
            case "nether" -> MultiNoiseBiomeSource.createFromPreset(presets.getOrThrow(MultiNoiseBiomeSourceParameterLists.NETHER));
            case "end" -> TheEndBiomeSource.create(lookup.lookupOrThrow(Registries.BIOME));
            default -> MultiNoiseBiomeSource.createFromPreset(presets.getOrThrow(MultiNoiseBiomeSourceParameterLists.OVERWORLD));
        };
        int[] dimension = dimension(name);
        return new Generator(new NoiseBasedChunkGenerator(source, settings), settings.value(), dimension[0], dimension[1]);
    }

    static HolderLookup.Provider setup() throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        out = new PrintStream(new BufferedOutputStream(System.out, 1 << 16), false);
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
        HolderLookup.Provider lookup = VanillaRegistries.createWorldLookup();
        HolderLookup.RegistryLookup<Biome> biomes = lookup.lookupOrThrow(Registries.BIOME);
        IdMap<Holder<Biome>> ids = biomeIds(biomes);
        containers = new PalettedContainerFactory(
            Strategy.createForBlockStates(Block.BLOCK_STATE_REGISTRY), Blocks.AIR.defaultBlockState(), null,
            biomes.getOrThrow(Biomes.PLAINS), Strategy.createForNoiseBiomes(ids), null, Strategy.createForBiomes(ids), null
        );
        return lookup;
    }

    public static void main(String[] args) throws Exception {
        HolderLookup.Provider lookup = setup();
        HolderGetter<MultiNoiseBiomeSourceParameterList> presets = lookup.lookupOrThrow(Registries.MULTI_NOISE_BIOME_SOURCE_PARAMETER_LIST);
        climate("minecraft:nether", presets.getOrThrow(MultiNoiseBiomeSourceParameterLists.NETHER));
        climate("minecraft:overworld", presets.getOrThrow(MultiNoiseBiomeSourceParameterLists.OVERWORLD));
        HolderGetter<NormalNoise> noises = lookup.lookupOrThrow(Registries.NOISE);
        for (long seed : SEEDS) {
            for (String name : SETTINGS) {
                Generator generator = generator(lookup, name);
                RandomState state = RandomState.createForTesting(noises, seed, generator.settings());
                carverChunks.clear();
                List<int[]> chunks = new ArrayList<>(List.of(CHUNKS));
                chunks.add(new int[] {(int) Math.floorMod(seed * 31L, 41L) - 20, (int) Math.floorMod(seed * 17L, 37L) - 18});
                if (seed == 0L && name.equals("overworld")) {
                    chunks.addAll(List.of(FEATURE_CHUNKS));
                }
                for (int[] pos : chunks) {
                    String prefix = seed + " " + name + " " + pos[0] + "," + pos[1];
                    ProtoChunk uncarved = region(seed, state, generator, pos[0], pos[1])[4];
                    terrain(state, generator, uncarved, false);
                    print(prefix + " fill", uncarved);
                    ProtoChunk carved = region(seed, state, generator, pos[0], pos[1])[4];
                    terrain(state, generator, carved, true);
                    primeTerrainHeightmaps(carved);
                    print(prefix + " terrain", carved);
                    printFinal(prefix + " terrain", carved);
                }
            }
        }
        out.flush();
    }
}
