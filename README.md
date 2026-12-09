# nixjvm

Write Minecraft Fabric mods using Nix expression syntax. One `.nix` file becomes a playable `.jar` — no Java, no hand-written JSON.

```
mod.nix -> nixjvm -> Java + JSON -> Gradle/Loom -> mod.jar
```

100% FOSS toolchain (MIT). Minecraft itself is proprietary and user-owned.

## Requirements

- Java 21 (JDK — Gradle 8.10 will not run on newer versions)
- Rust, only if building from source
- Gradle 8.10, only for the one-time wrapper bootstrap (`nixjvm init` runs it for you when `gradle` is on PATH or in `~/opt`)

## Install

Prebuilt binaries for Linux, macOS and Windows: see Releases.

From source:

```bash
cargo build --release
cp target/release/nixjvm ~/.local/bin/
```

Nix users: `nix run github:i-six/nixjvm`, or `nix develop` for a shell with Rust, Java 21 and Gradle.

## Quickstart

```bash
nixjvm init mymod
cd mymod
nixjvm run
```

`nixjvm run` launches the game, then watches `mod.nix`: every save rebuilds the mod and relaunches the client. Close the game window to pause, save again to relaunch, Ctrl+C to stop watching.

Open `mod.nix`, uncomment the example block, save, and check your hotbar.

## The language

- `{ ... }` attribute sets declare `mod`, `blocks`, `items`, `recipes`, `events`.
- Event handlers are lambdas: `{ world, player, pos }: [ ... ]`
- A list is a do-block: effects run in order, the last item is the return value (`"success"`, `"pass"`, `"fail"`, `"consume"`).
- Effects (statements): `log`, `sendMessage`, `setBlock`, `breakBlock`, `giveItem`, `playSound` — all run server-side only.
- Queries (pure values): `isClient`, `isSneaking`, `heldItem`, `getBlock`.
- `if/then/else`, `let ... in` and `${...}` interpolation work as in Nix.

Targets Minecraft 1.21.1 + Fabric.

## Textures

Drop PNGs in `textures/` beside `mod.nix`, mirroring the resource layout: `textures/block/ruby.png` becomes `assets/<id>/textures/block/ruby.png`. Reference it as `texture = "<id>:block/ruby"`.

## CLI

```
nixjvm init <name>              scaffold a new mod project (Gradle wrapper included)
nixjvm run [dir]                watch mod.nix, rebuild, relaunch the client
nixjvm compile <f> --out <dir>  one-shot compile
nixjvm check <f>                validate without writing files
```

Errors point at the exact line and column in your `.nix` file and show the offending snippet. If a save fails to compile while `run` is going, the error is printed and the client keeps the last good build.

## Example

`example/` in this repo is a complete mod: glowing block, item, two-way recipes and right-click events. `nixjvm init` generates a minimal commented starter instead.

## License

MIT
