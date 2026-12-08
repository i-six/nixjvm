{
  mod = {
    id = "nixdemo";
    name = "Nix Demo";
    version = "0.1.0";
    class = "NixDemo";
    license = "MIT";
    description = "Blocks, items and events, declared in Nix.";
  };

  blocks.nixite_block = {
    hardness = 3.0;
    resistance = 6.0;
    luminance = 7;
    sound = "amethyst";
    texture = "minecraft:block/amethyst_block";
    creativeTab = "building_blocks";
  };

  items.nixite_shard = {
    maxCount = 64;
    texture = "minecraft:item/amethyst_shard";
    creativeTab = "ingredients";
  };

  recipes = {
    nixite_block = {
      type = "shapeless";
      ingredients = [ "nixite_shard" "nixite_shard" "nixite_shard" "nixite_shard" ];
      result = { id = "nixite_block"; count = 1; };
    };
    nixite_shard = {
      type = "shapeless";
      ingredients = [ "nixite_block" ];
      result = { id = "nixite_shard"; count = 4; };
    };
  };

  events = {
    onUseBlock = { world, player, pos }:
      if getBlock world pos == "nixdemo:nixite_block" then [
        (sendMessage player "The nixite hums. Held: ${heldItem player}")
        (playSound pos "block.amethyst_block.chime")
        (setBlock pos "minecraft:glowstone")
        "success"
      ] else "pass";

    onUseItem = { world, player }:
      if heldItem player == "nixdemo:nixite_shard" then [
        (sendMessage player (if isSneaking player
          then "The shard whispers: eval lazily, live strictly."
          else "The shard hums softly."))
        (log "nixite shard resonated")
        "success"
      ] else "pass";
  };
}
