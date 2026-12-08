mod assets;
mod emit;
mod lower;

use std::{env, fs, path::Path, process};

const HELP: &str = "\
nixjvm — write Minecraft Fabric mods in Nix expression syntax

USAGE:
  nixjvm compile <mod.nix> --out <project-dir> [--print-java]
  nixjvm check <mod.nix>
  nixjvm --help | --version

<project-dir> is a Fabric Gradle project root. nixjvm writes
src/main/java/... and src/main/resources/... into it deterministically.
";

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if let Err(err) = run(&args) {
        eprintln!("nixjvm: error: {err}");
        process::exit(1);
    }
}

fn run(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        None | Some("--help") | Some("-h") => {
            print!("{HELP}");
            Ok(())
        }
        Some("--version") | Some("-V") => {
            println!("nixjvm {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some("check") => {
            let path = args.get(1).ok_or("usage: nixjvm check <mod.nix>")?;
            let m = lower::lower(&read(path)?)?;
            println!(
                "ok: {} v{} — {} block(s), {} item(s), {} recipe(s), {} event handler(s)",
                m.id,
                m.version,
                m.blocks.len(),
                m.items.len(),
                m.recipes.len(),
                m.on_use_block.is_some() as usize + m.on_use_item.is_some() as usize
            );
            Ok(())
        }
        Some("compile") => compile(&args[1..]),
        Some(other) => Err(format!("unknown command '{other}' — try `nixjvm --help`")),
    }
}

fn compile(args: &[String]) -> Result<(), String> {
    let mut input: Option<&String> = None;
    let mut out: Option<&String> = None;
    let mut print_java = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--out" => out = Some(it.next().ok_or("--out needs a directory argument")?),
            "--print-java" => print_java = true,
            s if s.starts_with('-') => return Err(format!("unknown flag '{s}'")),
            _ => {
                if input.is_some() {
                    return Err("only one input file is allowed".into());
                }
                input = Some(a);
            }
        }
    }
    let input = input.ok_or("usage: nixjvm compile <mod.nix> --out <project-dir>")?;
    let out = out.ok_or("missing --out <project-dir>")?;
    let spec = lower::lower(&read(input)?)?;
    let java = emit::java(&spec);
    let files = assets::files(&spec, &java);
    for (rel, content) in &files {
        let p = Path::new(out).join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
        }
        fs::write(&p, content).map_err(|e| format!("write {}: {e}", p.display()))?;
        println!("wrote {}", p.display());
    }
    if print_java {
        println!("\n{java}");
    }
    println!(
        "done: {} files. next: cd {out} && ./gradlew build",
        files.len()
    );
    Ok(())
}

fn read(path: &str) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))
}
