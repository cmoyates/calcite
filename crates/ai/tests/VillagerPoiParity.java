import com.mojang.datafixers.util.Pair;
import java.io.PrintStream;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.Set;
import java.util.function.BiPredicate;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.GlobalPos;
import net.minecraft.core.Holder;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.resources.ResourceKey;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.dedicated.DedicatedServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.tags.BlockTags;
import net.minecraft.util.RandomSource;
import net.minecraft.util.debug.LevelDebugSynchronizers;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.EntityDimensions;
import net.minecraft.world.entity.EntityTypes;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.ai.Brain;
import net.minecraft.world.entity.ai.behavior.AcquirePoi;
import net.minecraft.world.entity.ai.behavior.AssignProfessionFromJobSite;
import net.minecraft.world.entity.ai.behavior.Behavior;
import net.minecraft.world.entity.ai.behavior.BehaviorControl;
import net.minecraft.world.entity.ai.behavior.GoToPotentialJobSite;
import net.minecraft.world.entity.ai.behavior.PoiCompetitorScan;
import net.minecraft.world.entity.ai.behavior.PositionTracker;
import net.minecraft.world.entity.ai.behavior.ResetProfession;
import net.minecraft.world.entity.ai.behavior.ValidateNearbyPoi;
import net.minecraft.world.entity.ai.behavior.VillagerGoalPackages;
import net.minecraft.world.entity.ai.behavior.YieldJobSite;
import net.minecraft.world.entity.ai.memory.MemoryModuleType;
import net.minecraft.world.entity.ai.memory.WalkTarget;
import net.minecraft.world.entity.ai.navigation.PathNavigation;
import net.minecraft.world.entity.ai.village.poi.PoiRecord;
import net.minecraft.world.entity.ai.village.poi.PoiType;
import net.minecraft.world.entity.ai.village.poi.PoiTypeIds;
import net.minecraft.world.entity.animal.pig.Pig;
import net.minecraft.world.entity.npc.villager.Villager;
import net.minecraft.world.entity.npc.villager.VillagerData;
import net.minecraft.world.entity.npc.villager.VillagerProfession;
import net.minecraft.world.entity.schedule.Activity;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.BedBlock;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.pathfinder.Node;
import net.minecraft.world.level.pathfinder.Path;
import net.minecraft.world.phys.Vec3;

public class VillagerPoiParity {
    static final int NEIGHBOURS = 3;
    static List<Activity> ACTIVITIES;
    static final List<Integer> USED_KINDS = List.of(0, 1, 3, 4);

    static int around(RandomSource script, int spread) {
        return script.nextInt(spread * 2 + 1) - spread;
    }

    public static void main(String[] args) throws ReflectiveOperationException {
        PrintStream out = System.out;
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        VillageShell.bindTags();
        Townie.bootstrap();
        ACTIVITIES = List.of(Activity.IDLE, Activity.WORK, Activity.PLAY, Activity.REST, Activity.MEET);
        VillageShell.bind(Blocks.BED.red().builtInRegistryHolder(), Set.of(BlockTags.BEDS, BlockTags.VILLAGERS_CAN_SLEEP_ON_BED));
        for (int kind : USED_KINDS) {
            Holder<PoiType> holder = VillageShell.kind(kind);
            int expected = 31 * (31 + holder.hashCode()) + BlockPos.ZERO.hashCode();
            if (Pair.of(holder, BlockPos.ZERO).hashCode() != expected) {
                out.println("failure pair hash");
            }
            out.println("kind " + kind + " " + holder.hashCode() + " " + holder.value().maxTickets() + " " + holder.value().validRange());
        }
        int ticks = Integer.parseInt(args[0]);
        for (int index = 1; index < args.length; index++) {
            run(out, Long.parseLong(args[index]), ticks);
        }
    }

    static MobShell.Shell level(long seed) {
        MobShell.Shell level = MobShell.level(true);
        MobShell.set(level, Level.class, "random", RandomSource.create(seed + 2));
        MobShell.set(level, Level.class, "dimension", Level.OVERWORLD);
        MobShell.set(level, Level.class, "registryAccess", RegistryAccess.fromRegistryOfRegistries(BuiltInRegistries.REGISTRY));
        level.pois = VillageShell.Pois.create();
        DedicatedServer server = MobShell.allocate(DedicatedServer.class);
        Map<ResourceKey<Level>, ServerLevel> levels = new HashMap<>();
        levels.put(Level.OVERWORLD, level);
        MobShell.set(server, MinecraftServer.class, "levels", levels);
        MobShell.set(level, ServerLevel.class, "server", server);
        LevelDebugSynchronizers debug = MobShell.allocate(LevelDebugSynchronizers.class);
        MobShell.set(debug, LevelDebugSynchronizers.class, "sleeping", true);
        MobShell.set(level, ServerLevel.class, "debugSynchronizers", debug);
        return level;
    }

    @SuppressWarnings("unchecked")
    static List<BehaviorControl<? super Townie>> behaviors() throws ReflectiveOperationException {
        Method validateBed = VillagerGoalPackages.class.getDeclaredMethod("validateBedPoi", ServerLevel.class, BlockPos.class);
        validateBed.setAccessible(true);
        BiPredicate<ServerLevel, BlockPos> freeBed = (level, pos) -> {
            try {
                return (boolean) validateBed.invoke(null, level, pos);
            } catch (ReflectiveOperationException error) {
                throw new IllegalStateException(error);
            }
        };
        Holder<VillagerProfession> none = Townie.profession(0);
        Holder<VillagerProfession> farmer = Townie.profession(1);
        return List.of(
            ValidateNearbyPoi.create(farmer.value().heldJobSite(), MemoryModuleType.JOB_SITE),
            ValidateNearbyPoi.create(none.value().acquirableJobSite(), MemoryModuleType.POTENTIAL_JOB_SITE),
            PoiCompetitorScan.create(),
            AcquirePoi.create(none.value().acquirableJobSite(), MemoryModuleType.JOB_SITE, MemoryModuleType.POTENTIAL_JOB_SITE, true, Optional.empty(), (l, p) -> true),
            new GoToPotentialJobSite(0.5F),
            YieldJobSite.create(0.5F),
            AcquirePoi.create(p -> p.is(PoiTypeIds.HOME), MemoryModuleType.HOME, false, Optional.of((byte) 14), freeBed),
            AcquirePoi.create(p -> p.is(PoiTypeIds.MEETING), MemoryModuleType.MEETING_POINT, true, Optional.of((byte) 14)),
            AssignProfessionFromJobSite.create(),
            ResetProfession.create()
        );
    }

    static GlobalPos plantable(RandomSource script, VillageShell.Pois pois, BlockPos near) {
        boolean nether = script.nextInt(6) == 0;
        BlockPos pos;
        if (!pois.records.isEmpty() && script.nextInt(4) != 0) {
            pos = pois.records.get(script.nextInt(pois.records.size())).getPos();
        } else {
            pos = near.offset(around(script, 3), 0, around(script, 3));
        }
        return GlobalPos.of(nether ? Level.NETHER : Level.OVERWORLD, pos);
    }

    static void addPoi(RandomSource script, MobShell.Shell level) {
        int kind = USED_KINDS.get(script.nextInt(USED_KINDS.size()));
        BlockPos pos = new BlockPos(around(script, 30), script.nextInt(3) - 1, around(script, 30));
        level.pois.add(pos, kind, script.nextInt(4) == 0);
        if (kind == 0 && script.nextInt(5) != 0) {
            level.placed.put(pos.asLong(), Blocks.BED.red().defaultBlockState().setValue(BedBlock.OCCUPIED, script.nextInt(3) == 0));
        }
    }

    static void plantNeighbour(RandomSource script, VillageShell.Pois pois, Townie body, Townie neighbour) {
        Brain<?> brain = neighbour.getBrain();
        switch (script.nextInt(6)) {
            case 0 -> brain.setMemory(MemoryModuleType.JOB_SITE, plantable(script, pois, body.blockPosition()));
            case 1 -> brain.eraseMemory(MemoryModuleType.JOB_SITE);
            case 2 -> brain.setMemory(MemoryModuleType.POTENTIAL_JOB_SITE, plantable(script, pois, body.blockPosition()));
            case 3 -> brain.eraseMemory(MemoryModuleType.POTENTIAL_JOB_SITE);
            case 4 -> {
                neighbour.profession = script.nextInt(Townie.professions.size());
                neighbour.xp = script.nextInt(3) * 5;
            }
            default -> neighbour.alive = script.nextInt(5) != 0;
        }
    }

    static void plantBody(RandomSource script, VillageShell.Pois pois, Townie body) {
        Brain<?> brain = body.getBrain();
        switch (script.nextInt(5)) {
            case 0 -> brain.setMemory(MemoryModuleType.JOB_SITE, plantable(script, pois, body.blockPosition()));
            case 1 -> brain.eraseMemory(MemoryModuleType.JOB_SITE);
            case 2 -> brain.setMemory(MemoryModuleType.POTENTIAL_JOB_SITE, plantable(script, pois, body.blockPosition()));
            case 3 -> brain.eraseMemory(MemoryModuleType.POTENTIAL_JOB_SITE);
            default -> brain.eraseMemory(script.nextBoolean() ? MemoryModuleType.HOME : MemoryModuleType.MEETING_POINT);
        }
    }

    static void change(RandomSource script, MobShell.Shell level, Townie body, List<Townie> neighbours, Pig pig) {
        VillageShell.Pois pois = level.pois;
        switch (script.nextInt(20)) {
            case 0 -> {
                BlockPos at = body.blockPosition();
                int x = Math.max(-20, Math.min(20, at.getX() + around(script, 6)));
                int z = Math.max(-20, Math.min(20, at.getZ() + around(script, 6)));
                MobShell.place(body, x + 0.5, script.nextInt(2), z + 0.5, 0.6F, 1.95F);
            }
            case 1, 2 -> addPoi(script, level);
            case 3 -> {
                if (!pois.records.isEmpty()) {
                    pois.records.remove(script.nextInt(pois.records.size()));
                }
            }
            case 4 -> {
                if (!pois.records.isEmpty()) {
                    BlockPos pos = pois.records.get(script.nextInt(pois.records.size())).getPos();
                    if (level.placed.containsKey(pos.asLong())) {
                        level.placed.put(pos.asLong(), Blocks.BED.red().defaultBlockState().setValue(BedBlock.OCCUPIED, script.nextBoolean()));
                    }
                }
            }
            case 5 -> body.baby = script.nextInt(4) == 0;
            case 6 -> body.sleeping = script.nextInt(3) == 0;
            case 7 -> {
                body.profession = script.nextInt(Townie.professions.size());
                body.xp = script.nextInt(3) == 0 ? 5 : 0;
                body.tier = script.nextInt(3) == 0 ? 2 : 1;
            }
            case 8 -> {
                Townie neighbour = neighbours.get(script.nextInt(NEIGHBOURS));
                BlockPos at = body.blockPosition();
                MobShell.place(neighbour, at.getX() + around(script, 4) + 0.5, at.getY(), at.getZ() + around(script, 4) + 0.5, 0.6F, 1.95F);
                neighbour.sleeping = script.nextInt(3) == 0;
            }
            case 9, 10 -> plantNeighbour(script, pois, body, neighbours.get(script.nextInt(NEIGHBOURS)));
            case 11, 12 -> plantBody(script, pois, body);
            case 13 -> {
                Activity activity = ACTIVITIES.get(script.nextInt(ACTIVITIES.size()));
                body.getBrain().setDefaultActivity(activity);
                body.getBrain().useDefaultActivity();
            }
            case 14 -> {
                List<LivingEntity> nearby = new ArrayList<>();
                for (Townie neighbour : neighbours) {
                    if (script.nextInt(4) != 0) {
                        nearby.add(neighbour);
                    }
                }
                if (script.nextBoolean()) {
                    nearby.add(script.nextInt(nearby.size() + 1), pig);
                }
                if (script.nextInt(5) == 0) {
                    nearby.add(0, body);
                }
                body.getBrain().setMemory(MemoryModuleType.NEAREST_LIVING_ENTITIES, nearby);
            }
            case 15 -> {
                Optional<GlobalPos> potential = body.getBrain().getMemory(MemoryModuleType.POTENTIAL_JOB_SITE);
                if (potential.isPresent()) {
                    BlockPos pos = potential.get().pos();
                    MobShell.place(body, pos.getX() + 0.5 + around(script, 2) * 0.5, pos.getY(), pos.getZ() + 0.5, 0.6F, 1.95F);
                }
            }
            case 16 -> {
                Townie neighbour = neighbours.get(script.nextInt(NEIGHBOURS));
                if (!pois.records.isEmpty()) {
                    BlockPos pos = pois.records.get(script.nextInt(pois.records.size())).getPos();
                    MobShell.place(neighbour, pos.getX() + 0.5, pos.getY() + 0.3, pos.getZ() + 0.5, 0.6F, 1.95F);
                    neighbour.sleeping = script.nextBoolean();
                }
            }
            default -> {
            }
        }
    }

    static String global(Optional<GlobalPos> memory) {
        if (memory.isEmpty()) {
            return "-";
        }
        GlobalPos at = memory.get();
        BlockPos pos = at.pos();
        return (at.dimension() == Level.OVERWORLD ? "" : "N:") + pos.getX() + "," + pos.getY() + "," + pos.getZ();
    }

    static String tracker(Optional<? extends PositionTracker> tracker) {
        return tracker.map(found -> {
            BlockPos pos = found.currentBlockPosition();
            return pos.getX() + "," + pos.getY() + "," + pos.getZ();
        }).orElse("-");
    }

    static String walk(Optional<WalkTarget> walk) {
        return walk.map(found -> tracker(Optional.of(found.getTarget())) + "@" + Float.floatToIntBits(found.getSpeedModifier()) + "/" + found.getCloseEnoughDist()).orElse("-");
    }

    static String memories(Brain<?> brain, boolean full) {
        String line = global(brain.getMemory(MemoryModuleType.JOB_SITE)) + " " + global(brain.getMemory(MemoryModuleType.POTENTIAL_JOB_SITE))
            + " " + walk(brain.getMemory(MemoryModuleType.WALK_TARGET)) + " " + tracker(brain.getMemory(MemoryModuleType.LOOK_TARGET));
        if (full) {
            line += " " + global(brain.getMemory(MemoryModuleType.HOME)) + " " + global(brain.getMemory(MemoryModuleType.MEETING_POINT));
        }
        return line;
    }

    static String pois(VillageShell.Pois pois) throws ReflectiveOperationException {
        Field free = PoiRecord.class.getDeclaredField("freeTickets");
        free.setAccessible(true);
        List<String> listed = new ArrayList<>();
        for (PoiRecord record : pois.records) {
            BlockPos pos = record.getPos();
            listed.add(pos.getX() + "," + pos.getY() + "," + pos.getZ() + ":" + free.getInt(record));
        }
        return String.join(" ", listed);
    }

    static void run(PrintStream out, long seed, int ticks) throws ReflectiveOperationException {
        RandomSource script = RandomSource.create(seed);
        MobShell.Shell level = level(seed);
        List<String> log = new ArrayList<>();
        List<MemoryModuleType<?>> full = List.of(
            MemoryModuleType.JOB_SITE, MemoryModuleType.POTENTIAL_JOB_SITE, MemoryModuleType.HOME, MemoryModuleType.MEETING_POINT,
            MemoryModuleType.NEAREST_LIVING_ENTITIES, MemoryModuleType.WALK_TARGET, MemoryModuleType.LOOK_TARGET
        );
        List<MemoryModuleType<?>> partial = List.of(MemoryModuleType.JOB_SITE, MemoryModuleType.POTENTIAL_JOB_SITE, MemoryModuleType.WALK_TARGET, MemoryModuleType.LOOK_TARGET);
        Townie body = Townie.create(level, 7, seed + 10, log, full);
        List<Townie> neighbours = new ArrayList<>();
        for (int index = 0; index < NEIGHBOURS; index++) {
            List<String> own = new ArrayList<>();
            neighbours.add(Townie.create(level, 20 + index, seed + 20 + index * 2, own, partial));
        }
        Pig pig = MobShell.allocate(Pig.class);
        MobShell.set(pig, Entity.class, "id", 40);
        List<BehaviorControl<? super Townie>> behaviors = behaviors();
        for (int tick = 0; tick < ticks; tick++) {
            change(script, level, body, neighbours, pig);
            level.time++;
            for (BehaviorControl<? super Townie> behavior : behaviors) {
                if (behavior.getStatus() == Behavior.Status.STOPPED) {
                    behavior.tryStart(level, body, level.time);
                }
            }
            StringBuilder running = new StringBuilder();
            for (BehaviorControl<? super Townie> behavior : behaviors) {
                if (behavior.getStatus() == Behavior.Status.RUNNING) {
                    behavior.tickOrStop(level, body, level.time);
                }
                running.append(behavior.getStatus() == Behavior.Status.RUNNING ? 'R' : '.');
            }
            StringBuilder line = new StringBuilder(seed + " " + tick + " " + running + " " + memories(body.getBrain(), true) + " p" + body.profession);
            for (Townie neighbour : neighbours) {
                line.append(" | ").append(memories(neighbour.getBrain(), false)).append(' ').append(String.join(";", neighbour.log));
                neighbour.log.clear();
            }
            line.append(" | ").append(pois(level.pois)).append(" | ").append(String.join(";", log));
            log.clear();
            out.println(line);
        }
    }
}
