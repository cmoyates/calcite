import com.google.gson.GsonBuilder;
import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import com.mojang.brigadier.CommandDispatcher;
import com.mojang.brigadier.builder.ArgumentBuilder;
import com.mojang.brigadier.tree.ArgumentCommandNode;
import com.mojang.brigadier.tree.CommandNode;
import com.mojang.brigadier.tree.LiteralCommandNode;
import com.mojang.brigadier.tree.RootCommandNode;
import io.netty.buffer.Unpooled;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.TreeSet;
import java.util.LinkedHashMap;
import java.util.Map;
import net.minecraft.SharedConstants;
import net.minecraft.commands.ArgumentUtils;
import net.minecraft.commands.CommandBox;
import net.minecraft.commands.CommandBuildContext;
import net.minecraft.commands.CommandSourceStack;
import net.minecraft.commands.Commands;
import net.minecraft.commands.SuggestionBox;
import net.minecraft.commands.arguments.SerializableArgument;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.resources.Identifier;
import net.minecraft.network.FriendlyByteBuf;
import net.minecraft.network.protocol.game.ClientboundCommandsPacket;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.permissions.LevelBasedPermissionSet;
import net.minecraft.server.permissions.PermissionLevel;
import net.minecraft.server.permissions.PermissionSetSupplier;
import net.minecraft.world.flag.FeatureFlagSet;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.level.gamerules.GameRule;

// Since 26.4 the server keeps two trees: the full CommandSourceStack tree (ParseBox) and a SuggestionBox copy whose
// requirements are all permission checks, sent to clients. The extractor reads the SuggestionBox tree, filtering it by
// a permission-only context per level like SuggestionBox.toPacket does for a player.
public class CommandTrees {
    @SuppressWarnings("unchecked")
    static <S> void sortGameRules(RootCommandNode<S> root) throws ReflectiveOperationException {
        CommandNode<S> gameRule = root.getChild("gamerule");
        if (gameRule == null) {
            return;
        }
        Field field = CommandNode.class.getDeclaredField("children");
        field.setAccessible(true);
        Map<String, CommandNode<S>> children = (Map<String, CommandNode<S>>) field.get(gameRule);
        Map<String, CommandNode<S>> sorted = new LinkedHashMap<>();
        for (GameRule<?> rule : BuiltInRegistries.GAME_RULE) {
            for (String name : new String[] {rule.id(), rule.getIdentifier().toString()}) {
                CommandNode<S> child = children.get(name);
                if (child != null) {
                    sorted.put(name, child);
                }
            }
        }
        if (sorted.size() != children.size()) {
            throw new IllegalStateException("gamerule has children that are not game rules");
        }
        children.clear();
        children.putAll(sorted);
    }

    static PermissionSetSupplier atLevel(PermissionLevel level) {
        LevelBasedPermissionSet permissions = LevelBasedPermissionSet.forLevel(level);
        return () -> permissions;
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    static boolean canUse(CommandNode<?> node, PermissionSetSupplier source) {
        return ((CommandNode) node).canUse(source);
    }

    static <S> JsonObject describe(
        CommandDispatcher<S> dispatcher, CommandNode<S> node, PermissionSetSupplier[] sources, Method argumentToJson
    ) throws ReflectiveOperationException {
        JsonObject result = new JsonObject();
        result.addProperty("name", node.getName());
        if (node instanceof LiteralCommandNode<S>) {
            result.addProperty("type", "literal");
        } else if (node instanceof ArgumentCommandNode<S, ?> argument) {
            // Adds "type": "argument" and "argument": {"type": parser id, ...properties}.
            argumentToJson.invoke(null, result, SerializableArgument.unwrapOrThrow(argument.getType()));
            result.addProperty("suggests", argument.getCustomSuggestions() != null);
        } else {
            result.addProperty("type", "root");
        }
        int level = sources.length;
        for (int i = sources.length - 1; i >= 0; i--) {
            if (canUse(node, sources[i])) {
                level = i;
            }
        }
        result.addProperty("level", level);
        result.addProperty("executable", node.getCommand() != null);
        result.addProperty("fork", node.isFork());
        result.addProperty("modifier", node.getRedirectModifier() != null);
        if (node.getRedirect() != null) {
            JsonArray path = new JsonArray();
            for (String piece : dispatcher.getPath(node.getRedirect())) {
                path.add(piece);
            }
            result.add("redirect", path);
        }
        JsonArray children = new JsonArray();
        for (CommandNode<S> child : node.getChildren()) {
            children.add(describe(dispatcher, child, sources, argumentToJson));
        }
        result.add("children", children);
        return result;
    }

    // SuggestionBox.fillUsableCommands.
    static <S> void fillUsableCommands(CommandNode<S> source, CommandNode<S> target, PermissionSetSupplier filter, Map<CommandNode<S>, CommandNode<S>> converted) {
        for (CommandNode<S> child : source.getChildren()) {
            if (canUse(child, filter)) {
                ArgumentBuilder<S, ?> builder = child.createBuilder();
                if (builder.getRedirect() != null) {
                    builder.redirect(converted.get(builder.getRedirect()));
                }
                CommandNode<S> node = builder.build();
                converted.put(child, node);
                target.addChild(node);
                if (!child.getChildren().isEmpty()) {
                    fillUsableCommands(child, node, filter, converted);
                }
            }
        }
    }

    static List<Identifier> ruleFeatures() {
        TreeSet<Identifier> names = new TreeSet<>();
        for (GameRule<?> rule : BuiltInRegistries.GAME_RULE) {
            names.addAll(FeatureFlags.REGISTRY.toNames(rule.requiredFeatures()));
        }
        names.removeAll(FeatureFlags.REGISTRY.toNames(FeatureFlags.DEFAULT_FLAGS));
        return new ArrayList<>(names);
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        Path out = Path.of(args[0]);
        List<Identifier> features = ruleFeatures();
        Files.writeString(out.resolve("command_features.txt"), String.join("\n", features.stream().map(Identifier::toString).toList()));
        for (int mask = 0; mask < 1 << features.size(); mask++) {
            List<Identifier> enabled = new ArrayList<>();
            for (int bit = 0; bit < features.size(); bit++) {
                if ((mask & 1 << bit) != 0) {
                    enabled.add(features.get(bit));
                }
            }
            FeatureFlagSet flags = FeatureFlags.DEFAULT_FLAGS.join(FeatureFlags.REGISTRY.fromNames(enabled));
            writeTrees(flags, out, mask);
        }
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    static void writeTrees(FeatureFlagSet flags, Path out, int mask) throws Exception {
        CommandDispatcher<CommandSourceStack> full = new CommandDispatcher<>();
        Commands.registerVanillaCommands(full, Commands.CommandSelection.DEDICATED, CommandBuildContext.simple(flags));
        Field dispatcherField = CommandBox.class.getDeclaredField("dispatcher");
        dispatcherField.setAccessible(true);
        CommandDispatcher<Object> dispatcher = (CommandDispatcher<Object>) dispatcherField.get(SuggestionBox.fromFullTree(full));
        Field inspectorField = SuggestionBox.class.getDeclaredField("COMMAND_NODE_INSPECTOR");
        inspectorField.setAccessible(true);
        ClientboundCommandsPacket.NodeInspector inspector = (ClientboundCommandsPacket.NodeInspector) inspectorField.get(null);
        RootCommandNode<Object> dispatcherRoot = dispatcher.getRoot();
        sortGameRules(dispatcherRoot);
        PermissionLevel[] levels = PermissionLevel.values();
        PermissionSetSupplier[] sources = new PermissionSetSupplier[levels.length];
        for (int i = 0; i < levels.length; i++) {
            sources[i] = atLevel(levels[i]);
        }
        if (mask == 0) {
            Method argumentToJson = ArgumentUtils.class.getDeclaredMethod("serializeArgumentToJson", JsonObject.class, SerializableArgument.class);
            argumentToJson.setAccessible(true);
            JsonObject tree = describe(dispatcher, dispatcherRoot, sources, argumentToJson);
            Files.writeString(out.resolve("command_tree.json"), new GsonBuilder().disableHtmlEscaping().create().toJson(tree));
        }
        for (PermissionLevel level : levels) {
            RootCommandNode<Object> root = new RootCommandNode<>();
            Map<CommandNode<Object>, CommandNode<Object>> converted = new HashMap<>();
            converted.put(dispatcherRoot, root);
            fillUsableCommands(dispatcherRoot, root, sources[level.ordinal()], converted);
            sortGameRules(root);
            ClientboundCommandsPacket packet = new ClientboundCommandsPacket(root, inspector);
            FriendlyByteBuf buffer = new FriendlyByteBuf(Unpooled.buffer());
            ClientboundCommandsPacket.STREAM_CODEC.encode(buffer, packet);
            byte[] bytes = new byte[buffer.readableBytes()];
            buffer.readBytes(bytes);
            ClientboundCommandsPacket.STREAM_CODEC.decode(new FriendlyByteBuf(Unpooled.wrappedBuffer(bytes)));
            Files.write(out.resolve("commands_" + mask + "_" + level.ordinal() + ".bin"), bytes);
        }
    }
}
