# nixjvm

Write Minecraft Fabric mods using Nix expression syntax. One `.nix` file becomes a playable `.jar` — no Java, no hand-written JSON.

## Requirements

- Rust (rustc, cargo)
- Java 21 (JDK, Gradle 8.10 won't run on newer versions)

## Install and Quickstart

Clone the repository, build the compiler, and run the example mod:

```bash
git clone https://github.com/i-six/nixjvm
cd nixjvm
cargo build --release
cp target/release/nixjvm ~/.local/bin/
```

The `example/` folder is a full working mod and your starter template. Copy it to start your own project:

```bash
cp -r example mymod && cd mymod
micro mod.nix
nixjvm compile mod.nix --out .
./gradlew build
./gradlew runClient
```

## The language

- `{ ... }` attribute sets declare `mod`, `blocks`, `items`, `recipes`, `events`.
- Event handlers are lambdas: `{ world, player, pos }: [ ... ]`
- A list is a do-block: effects run in order, last item is the return value (`"success"`, `"pass"`, `"fail"`, `"consume"`).
- Effects (statements): `log`, `sendMessage`, `setBlock`, `breakBlock`, `giveItem`, `playSound` — all run server-side only.
- Queries (pure values): `isClient`, `isSneaking`, `heldItem`, `getBlock`.
- `if/then/else`, `let ... in`, string interpolation `${...}` work as in Nix.

Targets Minecraft 1.21.1 + Fabric. See `example/mod.nix` for the full picture.

## License

MIT
