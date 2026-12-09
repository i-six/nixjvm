mod assets;
mod emit;
mod lower;
mod span;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::{env, fs, process, thread, time};

const HELP: &str = "\
nixjvm — write Minecraft Fabric mods in Nix expression syntax

USAGE:
  nixjvm init <name>                  scaffold a new mod project
  nixjvm compile <mod.nix> --out <dir> [--print-java]
  nixjvm run [project-dir]            watch mod.nix, rebuild, relaunch client
  nixjvm check <mod.nix>
  nixjvm --help | --version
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
        Some("init") => init(args.get(1).ok_or("usage: nixjvm init <name>")?),
        Some("run") => watch(args.get(1).map(|s| s.as_str()).unwrap_or(".")),
        Some(other) => Err(format!("unknown command '{other}' — try `nixjvm --help`")),
    }
}

fn compile(args: &[String]) -> Result<(), String> {
    let mut input: Option<String> = None;
    let mut out: Option<String> = None;
    let mut print_java = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--out" => out = Some(it.next().ok_or("--out needs a directory argument")?.clone()),
            "--print-java" => print_java = true,
            s if s.starts_with('-') => return Err(format!("unknown flag '{s}'")),
            _ => {
                if input.is_some() {
                    return Err("only one input file is allowed".into());
                }
                input = Some(a.clone());
            }
        }
    }
    let input = input.ok_or("usage: nixjvm compile <mod.nix> --out <project-dir>")?;
    let out = out.ok_or("missing --out <project-dir>")?;
    let spec = lower::lower(&read(&input)?)?;
    let java = emit::java(&spec);
    let files = assets::files(&spec, &java);
    write_all(&out, &files, true)?;
    let base = Path::new(&input).parent().unwrap_or(Path::new("."));
    let copied = assets::copy_textures(base, Path::new(&out), &spec.id)?;
    if print_java {
        println!("\n{java}");
    }
    println!(
        "done: {} files, {} texture(s). next: cd {out} && ./gradlew build",
        files.len(),
        copied
    );
    Ok(())
}

fn write_all(out: &str, files: &BTreeMap<String, String>, verbose: bool) -> Result<(), String> {
    for (rel, content) in files {
        let p = Path::new(out).join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
        }
        fs::write(&p, content).map_err(|e| format!("write {}: {e}", p.display()))?;
        if verbose {
            println!("wrote {}", p.display());
        }
    }
    Ok(())
}

fn init(name: &str) -> Result<(), String> {
    let target = PathBuf::from(name);
    if target.exists() {
        return Err(format!("directory {name} already exists"));
    }
    let template = find_template_dir()?;
    copy_dir_all(&template, &target)?;
    let mod_nix = target.join("mod.nix");
    let contents = fs::read_to_string(&mod_nix).map_err(|e| e.to_string())?;
    let contents = contents.replace("@id@", name).replace("@name@", &title_case(name));
    fs::write(&mod_nix, contents).map_err(|e| e.to_string())?;
    println!("created {name}/");
    match find_gradle() {
        Some(gradle) => {
            println!("[nixjvm] bootstrapping Gradle wrapper (one-time)...");
            let status = process::Command::new(gradle)
                .current_dir(&target)
                .args(["wrapper", "--gradle-version", "8.10"])
                .status()
                .map_err(|e| format!("gradle wrapper failed: {e}"))?;
            if !status.success() {
                return Err("gradle wrapper bootstrap failed — run it manually inside the project".into());
            }
        }
        None => {
            println!("[nixjvm] no `gradle` found on PATH or in ~/opt — inside {name}/ run once:");
            println!("         gradle wrapper --gradle-version 8.10");
        }
    }
    println!("next: cd {name} && nixjvm run");
    Ok(())
}

fn watch(project: &str) -> Result<(), String> {
    let root = PathBuf::from(project);
    let mod_nix = root.join("mod.nix");
    if !mod_nix.exists() {
        return Err(format!("no mod.nix in {project}"));
    }
    if !root.join("gradlew").exists() {
        return Err(format!("{project}/gradlew missing — bootstrap the wrapper first (see `nixjvm init`)"));
    }
    println!("[nixjvm] watching {} — save to rebuild & relaunch, Ctrl+C to stop", mod_nix.display());
    let mut last: Option<time::SystemTime> = None;
    let mut child: Option<process::Child> = None;
    loop {
        let cur = fs::metadata(&mod_nix).and_then(|m| m.modified()).ok();
        if cur != last {
            last = cur;
            let path_str = mod_nix.to_str().ok_or("bad mod.nix path")?;
            match lower::lower(&read(path_str)?) {
                Ok(spec) => {
                    let java = emit::java(&spec);
                    let files = assets::files(&spec, &java);
                    if let Err(e) = write_all(project, &files, false) {
                        eprintln!("[nixjvm] {e}");
                    }
                    if let Err(e) = assets::copy_textures(&root, &root, &spec.id) {
                        eprintln!("[nixjvm] {e}");
                    }
                    if let Some(mut old) = child.take() {
                        println!("[nixjvm] mod.nix changed — restarting client...");
                        let _ = old.kill();
                        let _ = old.wait();
                    } else {
                        println!("[nixjvm] launching client (first start takes a while)...");
                    }
                    match process::Command::new("./gradlew")
                        .current_dir(&root)
                        .arg("runClient")
                        .spawn()
                    {
                        Ok(c) => child = Some(c),
                        Err(e) => eprintln!("[nixjvm] could not start ./gradlew runClient: {e}"),
                    }
                }
                Err(e) => eprintln!("[nixjvm] compile error: {e} (client keeps last good build)"),
            }
        }
        let exited = match child.as_mut() {
            Some(c) => matches!(c.try_wait(), Ok(Some(_))),
            None => false,
        };
        if exited {
            child = None;
            println!("[nixjvm] client exited — save mod.nix to relaunch");
        }
        thread::sleep(time::Duration::from_millis(500));
    }
}

fn find_template_dir() -> Result<PathBuf, String> {
    let exe = env::current_exe().map_err(|e| format!("cannot find self: {e}"))?;
    let mut candidates: Vec<PathBuf> = Vec::new();
    let mut p = exe.as_path();
    while let Some(parent) = p.parent() {
        candidates.push(parent.join("template"));
        p = parent;
    }
    if let Ok(home) = env::var("HOME") {
        candidates.push(Path::new(&home).join(".local/share/nixjvm/template"));
    }
    candidates.push(PathBuf::from("/usr/share/nixjvm/template"));
    if let Ok(cwd) = env::current_dir() {
        let mut q = cwd.as_path();
        loop {
            candidates.push(q.join("template"));
            match q.parent() {
                Some(parent) => q = parent,
                None => break,
            }
        }
    }
    for c in &candidates {
        if c.is_dir() {
            return Ok(c.clone());
        }
    }
    Err("template/ not found — run: mkdir -p ~/.local/share/nixjvm && cp -r template ~/.local/share/nixjvm/".into())
}

fn find_gradle() -> Option<PathBuf> {
    if let Ok(path) = env::var("PATH") {
        for dir in path.split(':') {
            let p = Path::new(dir).join("gradle");
            if p.exists() {
                return Some(p);
            }
        }
    }
    if let Ok(home) = env::var("HOME") {
        let opt = Path::new(&home).join("opt");
        if let Ok(rd) = fs::read_dir(opt) {
            let mut cands: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path().join("bin").join("gradle"))
                .filter(|p| p.exists())
                .collect();
            cands.sort();
            if let Some(p) = cands.pop() {
                return Some(p);
            }
        }
    }
    None
}

fn copy_dir_all(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("mkdir {}: {e}", dst.display()))?;
    for entry in fs::read_dir(src).map_err(|e| format!("read {}: {e}", src.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            copy_dir_all(&from, &to)?;
        } else {
            fs::copy(&from, &to).map_err(|e| format!("copy {}: {e}", from.display()))?;
        }
    }
    Ok(())
}

fn title_case(s: &str) -> String {
    s.split(['-', '_'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut cs = w.chars();
            match cs.next() {
                Some(f) => f.to_uppercase().collect::<String>() + cs.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn read(path: &str) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))
}
