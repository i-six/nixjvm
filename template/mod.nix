# Your mod, in Nix. While `nixjvm run` is going, saving this file
# rebuilds and relaunches the client automatically.
{
  mod = {
    id = "@id@";
    name = "@name@";
    version = "0.1.0";
    license = "MIT";
  };

  # blocks.my_block = {
  #   hardness = 2.0;
  #   luminance = 4;
  #   sound = "stone";
  #   texture = "@id@:block/my_block";   # put textures/block/my_block.png beside mod.nix
  #   creativeTab = "building_blocks";
  # };

  # events.onUseBlock = { world, player, pos }:
  #   if getBlock world pos == "@id@:my_block" then [
  #     (sendMessage player "hello from @name@")
  #     "success"
  #   ] else "pass";
}
