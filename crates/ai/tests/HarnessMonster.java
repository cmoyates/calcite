import java.util.Optional;
import net.minecraft.core.Holder;
import net.minecraft.network.syncher.SynchedEntityData;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.EntityDimensions;
import net.minecraft.world.entity.EntityEquipment;
import net.minecraft.world.entity.EntityTypes;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.Pose;
import net.minecraft.world.entity.ai.attributes.Attribute;
import net.minecraft.world.entity.monster.zombie.Zombie;
import net.minecraft.world.phys.Vec3;
import net.minecraft.world.scores.PlayerTeam;

final class HarnessMonster extends Zombie {
    static final float MAX_HEALTH = 20.0F;

    HarnessMonster() {
        super(null, null);
    }

    static HarnessMonster create(MobShell.Shell level, int id, double x, double z) {
        HarnessMonster mob = MobShell.allocate(HarnessMonster.class);
        MobShell.set(mob, Entity.class, "level", level);
        MobShell.set(mob, Entity.class, "id", id);
        MobShell.set(mob, Entity.class, "type", EntityTypes.ZOMBIE);
        MobShell.set(mob, Entity.class, "dimensions", EntityDimensions.scalable(0.6F, 1.95F));
        MobShell.set(mob, Entity.class, "eyeHeight", 1.74F);
        MobShell.set(mob, Entity.class, "deltaMovement", Vec3.ZERO);
        MobShell.set(mob, LivingEntity.class, "equipment", new EntityEquipment());
        SynchedEntityData.Builder data = new SynchedEntityData.Builder(mob);
        mob.defineSynchedData(data);
        MobShell.set(mob, Entity.class, "entityData", data.build());
        mob.setHealth(MAX_HEALTH);
        mob.moveTo(x, 0.0, z);
        level.entities.add(mob);
        return mob;
    }

    @Override
    protected void defineSynchedData(SynchedEntityData.Builder entityData) {
        HarnessBlaze.define(entityData, "DATA_SHARED_FLAGS_ID", (byte) 0);
        HarnessBlaze.define(entityData, "DATA_AIR_SUPPLY_ID", 300);
        HarnessBlaze.define(entityData, "DATA_CUSTOM_NAME_VISIBLE", false);
        HarnessBlaze.define(entityData, "DATA_CUSTOM_NAME", Optional.empty());
        HarnessBlaze.define(entityData, "DATA_SILENT", false);
        HarnessBlaze.define(entityData, "DATA_NO_GRAVITY", false);
        HarnessBlaze.define(entityData, "DATA_POSE", Pose.STANDING);
        HarnessBlaze.define(entityData, "DATA_TICKS_FROZEN", 0);
        super.defineSynchedData(entityData);
    }

    void moveTo(double x, double y, double z) {
        MobShell.place(this, x, y, z, 0.6F, 1.95F);
    }

    @Override
    public double getAttributeValue(Holder<Attribute> attribute) {
        return MAX_HEALTH;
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
