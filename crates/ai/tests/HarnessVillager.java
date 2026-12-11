import java.util.HashMap;
import java.util.Map;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.EntityDimensions;
import net.minecraft.world.entity.EntityTypes;
import net.minecraft.world.entity.npc.villager.Villager;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.phys.Vec3;
import net.minecraft.world.scores.PlayerTeam;

final class HarnessVillager extends Villager {
    boolean alive;
    boolean wantsGolem;
    Map<Integer, Integer> reputation;

    HarnessVillager() {
        super(null, null);
    }

    static HarnessVillager create(MobShell.Shell level, int id, double x, double z) {
        HarnessVillager villager = MobShell.allocate(HarnessVillager.class);
        MobShell.set(villager, Entity.class, "level", level);
        MobShell.set(villager, Entity.class, "id", id);
        MobShell.set(villager, Entity.class, "type", EntityTypes.VILLAGER);
        MobShell.set(villager, Entity.class, "dimensions", EntityDimensions.scalable(0.6F, 1.95F));
        MobShell.set(villager, Entity.class, "eyeHeight", 1.62F);
        MobShell.set(villager, Entity.class, "deltaMovement", Vec3.ZERO);
        villager.alive = true;
        villager.reputation = new HashMap<>();
        villager.moveTo(x, 0.0, z);
        level.entities.add(villager);
        return villager;
    }

    void moveTo(double x, double y, double z) {
        MobShell.place(this, x, y, z, 0.6F, 1.95F);
    }

    @Override
    public boolean wantsToSpawnGolem(long timestamp) {
        return this.wantsGolem;
    }

    @Override
    public int getPlayerReputation(Player player) {
        return this.reputation.getOrDefault(player.getId(), 0);
    }

    @Override
    public boolean isAlive() {
        return this.alive;
    }

    @Override
    public boolean isSpectator() {
        return false;
    }

    @Override
    public double getVisibilityPercent(ServerLevel level, Entity targeting) {
        return 1.0;
    }

    @Override
    public PlayerTeam getTeam() {
        return null;
    }

    @Override
    public boolean isSilent() {
        return this.entityData != null && super.isSilent();
    }
}
