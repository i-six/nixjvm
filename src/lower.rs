//! Nix AST -> nixjvm IR. All name, type, arity and effect-position checks live here.

use rnix::ast::{self, HasEntry, InterpolPart};
use rowan::ast::AstNode;
use std::collections::{BTreeMap, BTreeSet};

// ---------- IR ----------

pub struct Mod {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub license: String,
    pub package: String,
    pub class: String,
    pub blocks: BTreeMap<String, Block>,
    pub items: BTreeMap<String, Item>,
    pub recipes: BTreeMap<String, Recipe>,
    pub on_use_block: Option<Handler>,
    pub on_use_item: Option<Handler>,
}

pub struct Block {
    pub display: String,
    pub hardness: f32,
    pub resistance: f32,
    pub luminance: i32,
    pub sound: Option<&'static str>,
    pub requires_tool: bool,
    pub item: bool,
    pub tab: Option<&'static str>,
    pub texture: String,
}

pub struct Item {
    pub display: String,
    pub max_count: i32,
    pub fireproof: bool,
    pub tab: Option<&'static str>,
    pub texture: String,
}

pub struct Recipe {
    pub ingredients: Vec<String>,
    pub result_id: String,
    pub result_count: i32,
}

#[derive(Clone, Copy)]
pub enum EventKind {
    UseBlock,
    UseItem,
}

pub struct Handler {
    pub kind: EventKind,
    pub params: BTreeSet<String>,
    pub body: Body,
}

pub struct Body {
    pub stmts: Vec<Stmt>,
    pub tail: Tail,
}

pub enum Tail {
    Ret(Ret),
    If(Expr, Box<Body>, Box<Body>),
}

#[derive(Clone, Copy)]
pub enum Ret {
    Success,
    Pass,
    Fail,
    Consume,
}

pub enum Stmt {
    Let(String, Expr),
    Effect(Effect),
}

pub enum Effect {
    Log(Expr),
    SendMessage(Expr, Expr),
    SetBlock(Expr, Expr),
    BreakBlock(Expr),
    GiveItem(Expr, Expr, Expr),
    PlaySound(Expr, Expr),
}

pub enum Expr {
    Int(i32),
    Float(f32),
    Bool(bool),
    Str(Vec<SPart>),
    Var(String),
    Bin(&'static str, Box<Expr>, Box<Expr>),
    Eq(Box<Expr>, Box<Expr>, bool),
    Unary(&'static str, Box<Expr>),
    If(Box<Expr>, Box<Expr>, Box<Expr>),
    IsClient(Box<Expr>),
    IsSneaking(Box<Expr>),
    HeldItem(Box<Expr>),
    GetBlock(Box<Expr>, Box<Expr>),
}

pub enum SPart {
    Lit(String),
    Interp(Expr),
}

// ---------- builtin tables ----------

const EFFECTS: &[(&str, usize)] = &[
    ("log", 1),
    ("sendMessage", 2),
    ("setBlock", 2),
    ("breakBlock", 1),
    ("giveItem", 3),
    ("playSound", 2),
];

const QUERIES: &[(&str, usize)] = &[
    ("isClient", 1),
    ("isSneaking", 1),
    ("heldItem", 1),
    ("getBlock", 2),
];

const SOUNDS: &[(&str, &str)] = &[
    ("stone", "STONE"),
    ("wood", "WOOD"),
    ("gravel", "GRAVEL"),
    ("grass", "GRASS"),
    ("sand", "SAND"),
    ("glass", "GLASS"),
    ("metal", "METAL"),
    ("amethyst", "AMETHYST_BLOCK"),
    ("copper", "COPPER"),
    ("deepslate", "DEEPSLATE"),
    ("netherite", "NETHERITE_BLOCK"),
];

const TABS: &[(&str, &str)] = &[
    ("building_blocks", "BUILDING_BLOCKS"),
    ("natural", "NATURAL"),
    ("functional", "FUNCTIONAL"),
    ("redstone", "REDSTONE"),
    ("tools", "TOOLS_AND_UTILITIES"),
    ("combat", "COMBAT"),
    ("food", "FOOD_AND_DRINKS"),
    ("ingredients", "INGREDIENTS"),
];

fn lookup(table: &[(&str, &'static str)], key: &str, ctx: &str) -> Result<&'static str, String> {
    table
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| *v)
        .ok_or_else(|| {
            format!(
                "{ctx}: unknown value `{key}` (allowed: {})",
                table.iter().map(|(k, _)| *k).collect::<Vec<_>>().join(", ")
            )
        })
}

// ---------- attribute-set collection (supports dotted paths, merges like Nix) ----------

#[derive(Clone)]
enum Entry {
    Val(ast::Expr),
    Set(BTreeMap<String, Entry>),
}
type Entries = BTreeMap<String, Entry>;

fn collect(has: &impl HasEntry, ctx: &str) -> Result<Entries, String> {
    let mut out = Entries::new();
    if has.inherits().next().is_some() {
        return Err(format!("{ctx}: `inherit` is not supported in v0.1"));
    }
    for av in has.attrpath_values() {
        let ap = av
            .attrpath()
            .ok_or_else(|| format!("{ctx}: missing attribute name"))?;
        let mut path = Vec::new();
        for attr in ap.attrs() {
            path.push(attr_name(&attr, ctx)?);
        }
        let val = av
            .value()
            .ok_or_else(|| format!("{ctx}: `{} =` needs a value", path.join(".")))?;
        insert(&mut out, &path, Entry::Val(val), ctx)?;
    }
    Ok(out)
}

fn insert(map: &mut Entries, path: &[String], entry: Entry, ctx: &str) -> Result<(), String> {
    let key = &path[0];
    if path.len() == 1 {
        if map.contains_key(key) {
            return Err(format!("{ctx}: duplicate attribute `{key}`"));
        }
        map.insert(key.clone(), entry);
        return Ok(());
    }
    let slot = map
        .entry(key.clone())
        .or_insert_with(|| Entry::Set(Entries::new()));
    if let Entry::Val(e) = slot {
        let promoted = expr_set(e, ctx)?;
        *slot = Entry::Set(promoted);
    }
    match slot {
        Entry::Set(m) => insert(m, &path[1..], entry, ctx),
        _ => unreachable!(),
    }
}

fn attr_name(attr: &ast::Attr, ctx: &str) -> Result<String, String> {
    match attr {
        ast::Attr::Ident(id) => Ok(id.syntax().text().to_string()),
        ast::Attr::Str(s) => {
            let mut out = String::new();
            for part in s.normalized_parts() {
                match part {
                    InterpolPart::Literal(t) => out.push_str(&t),
                    _ => return Err(format!("{ctx}: dynamic attribute names are not supported")),
                }
            }
            Ok(out)
        }
        ast::Attr::Dynamic(_) => Err(format!("{ctx}: dynamic attribute names are not supported")),
    }
}

fn expr_set(e: &ast::Expr, ctx: &str) -> Result<Entries, String> {
    match e {
        ast::Expr::AttrSet(s) => {
            if s.rec_token().is_some() {
                return Err(format!("{ctx}: `rec` attribute sets are not supported in v0.1"));
            }
            collect(s, ctx)
        }
        _ => Err(format!("{ctx}: expected an attribute set {{ ... }}")),
    }
}

fn as_set(e: &Entry, ctx: &str) -> Result<Entries, String> {
    match e {
        Entry::Set(m) => Ok(m.clone()),
        Entry::Val(v) => expr_set(v, ctx),
    }
}

fn as_val<'a>(e: &'a Entry, ctx: &str) -> Result<&'a ast::Expr, String> {
    match e {
        Entry::Val(v) => Ok(v),
        Entry::Set(_) => Err(format!("{ctx}: expected a value, found an attribute set")),
    }
}

fn req<'a>(m: &'a Entries, key: &str, ctx: &str) -> Result<&'a Entry, String> {
    m.get(key)
        .ok_or_else(|| format!("{ctx}: missing required attribute `{key}`"))
}

fn check_keys(m: &Entries, allowed: &[&str], ctx: &str) -> Result<(), String> {
    for k in m.keys() {
        if !allowed.contains(&k.as_str()) {
            return Err(format!(
                "{ctx}: unknown attribute `{k}` (allowed: {})",
                allowed.join(", ")
            ));
        }
    }
    Ok(())
}

// ---------- scalar getters ----------

fn str_of(e: &Entry, ctx: &str) -> Result<String, String> {
    match as_val(e, ctx)? {
        ast::Expr::Str(s) => {
            let mut out = String::new();
            for part in s.normalized_parts() {
                match part {
                    InterpolPart::Literal(t) => out.push_str(&t),
                    _ => return Err(format!("{ctx}: must be a literal string (no interpolation)")),
                }
            }
            Ok(out)
        }
        _ => Err(format!("{ctx}: expected a string")),
    }
}

fn int_of(e: &Entry, ctx: &str) -> Result<i32, String> {
    match as_val(e, ctx)? {
        ast::Expr::Literal(l) => match l.kind() {
            ast::LiteralKind::Integer(i) => {
                let v = i.value().map_err(|e| format!("{ctx}: invalid integer: {e}"))?;
                i32::try_from(v)
                    .map_err(|_| format!("{ctx}: {v} does not fit a JVM int (v0.1 ints are 32-bit)"))
            }
            _ => Err(format!("{ctx}: expected an integer")),
        },
        _ => Err(format!("{ctx}: expected an integer")),
    }
}

fn float_of(e: &Entry, ctx: &str) -> Result<f32, String> {
    match as_val(e, ctx)? {
        ast::Expr::Literal(l) => match l.kind() {
            ast::LiteralKind::Float(f) => {
                let v = f.value().map_err(|e| format!("{ctx}: invalid float: {e}"))?;
                let narrow = v as f32;
                if !v.is_finite() || !narrow.is_finite() {
                    return Err(format!("{ctx}: {v} does not fit a JVM float"));
                }
                Ok(narrow)
            }
            ast::LiteralKind::Integer(i) => {
                let v = i.value().map_err(|e| format!("{ctx}: invalid integer: {e}"))?;
                Ok(v as f32)
            }
            _ => Err(format!("{ctx}: expected a number")),
        },
        _ => Err(format!("{ctx}: expected a number")),
    }
}

fn bool_of(e: &Entry, ctx: &str) -> Result<bool, String> {
    match as_val(e, ctx)? {
        ast::Expr::Ident(id) => match id.syntax().text().to_string().as_str() {
            "true" => Ok(true),
            "false" => Ok(false),
            _ => Err(format!("{ctx}: expected `true` or `false`")),
        },
        _ => Err(format!("{ctx}: expected `true` or `false`")),
    }
}

fn get_str(m: &Entries, key: &str, ctx: &str) -> Result<String, String> {
    str_of(req(m, key, ctx)?, &format!("{ctx}.{key}"))
}

fn opt_str(m: &Entries, key: &str, ctx: &str) -> Result<Option<String>, String> {
    match m.get(key) {
        Some(e) => Ok(Some(str_of(e, &format!("{ctx}.{key}"))?)),
        None => Ok(None),
    }
}

fn opt_int(m: &Entries, key: &str, default: i32, ctx: &str) -> Result<i32, String> {
    match m.get(key) {
        Some(e) => int_of(e, &format!("{ctx}.{key}")),
        None => Ok(default),
    }
}

fn opt_float(m: &Entries, key: &str, default: f32, ctx: &str) -> Result<f32, String> {
    match m.get(key) {
        Some(e) => float_of(e, &format!("{ctx}.{key}")),
        None => Ok(default),
    }
}

fn opt_bool(m: &Entries, key: &str, default: bool, ctx: &str) -> Result<bool, String> {
    match m.get(key) {
        Some(e) => bool_of(e, &format!("{ctx}.{key}")),
        None => Ok(default),
    }
}

// ---------- validators & naming ----------

fn valid_modid(s: &str) -> bool {
    let b = s.as_bytes();
    (2..=64).contains(&b.len())
        && b[0].is_ascii_lowercase()
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_' || *c == b'-')
}

fn valid_path(s: &str) -> bool {
    !s.is_empty()
        && s.as_bytes()[0].is_ascii_lowercase()
        && s.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
}

fn valid_java_ident(s: &str) -> bool {
    let mut cs = s.chars();
    match cs.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    cs.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn valid_id(s: &str) -> bool {
    let (ns, path) = match s.split_once(':') {
        Some((ns, p)) => (Some(ns), p),
        None => (None, s),
    };
    let ns_ok = ns.map(valid_modid).unwrap_or(true);
    let path_ok = !path.is_empty()
        && path.bytes().all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_' || c == b'/' || c == b'.' || c == b'-'
        });
    ns_ok && path_ok
}

fn qualify(id: &str, default_ns: &str, ctx: &str) -> Result<String, String> {
    let full = if id.contains(':') {
        id.to_string()
    } else {
        format!("{default_ns}:{id}")
    };
    if !valid_id(&full) {
        return Err(format!("{ctx}: `{id}` is not a valid identifier (ns:path)"));
    }
    Ok(full)
}

fn capitalize(w: &str) -> String {
    let mut cs = w.chars();
    match cs.next() {
        Some(f) => f.to_uppercase().collect::<String>() + cs.as_str(),
        None => String::new(),
    }
}

fn title_case(s: &str) -> String {
    s.split('_')
        .filter(|w| !w.is_empty())
        .map(capitalize)
        .collect::<Vec<_>>()
        .join(" ")
}

fn pascal(s: &str) -> String {
    s.split(['-', '_'])
        .filter(|w| !w.is_empty())
        .map(capitalize)
        .collect::<Vec<_>>()
        .join("")
}

// ---------- top level ----------

pub fn lower(src: &str) -> Result<Mod, String> {
    let root = ast::Root::parse(src)
        .ok()
        .map_err(|e| format!("syntax error: {e}"))?;
    let expr = root
        .expr()
        .ok_or("empty file: expected a mod attribute set `{ mod = ...; }`")?;
    let entries = expr_set(&expr, "mod.nix")?;
    check_keys(&entries, &["mod", "blocks", "items", "recipes", "events"], "top level")?;

    let meta = as_set(req(&entries, "mod", "top level")?, "mod")?;
    check_keys(
        &meta,
        &["id", "name", "version", "description", "license", "package", "class"],
        "mod",
    )?;
    let id = get_str(&meta, "id", "mod")?;
    if !valid_modid(&id) {
        return Err(format!(
            "mod.id: `{id}` is not a valid Fabric mod id (lowercase letters, digits, - and _, 2..64 chars, starting with a letter)"
        ));
    }
    let version = get_str(&meta, "version", "mod")?;
    let name = opt_str(&meta, "name", "mod")?.unwrap_or_else(|| id.clone());
    let description = opt_str(&meta, "description", "mod")?
        .unwrap_or_else(|| "A Minecraft mod written in Nix, compiled by nixjvm.".into());
    let license = opt_str(&meta, "license", "mod")?.unwrap_or_else(|| "MIT".into());
    let package =
        opt_str(&meta, "package", "mod")?.unwrap_or_else(|| format!("nixjvm.{}", id.replace('-', "_")));
    for seg in package.split('.') {
        if !valid_java_ident(seg) {
            return Err(format!("mod.package: `{seg}` is not a valid Java package segment"));
        }
    }
    let class = opt_str(&meta, "class", "mod")?.unwrap_or_else(|| format!("{}Mod", pascal(&id)));
    if !valid_java_ident(&class) {
        return Err(format!("mod.class: `{class}` is not a valid Java class name"));
    }

    let mut m = Mod {
        id: id.clone(),
        name,
        version,
        description,
        license,
        package,
        class,
        blocks: BTreeMap::new(),
        items: BTreeMap::new(),
        recipes: BTreeMap::new(),
        on_use_block: None,
        on_use_item: None,
    };

    if let Some(b) = entries.get("blocks") {
        for (name, e) in as_set(b, "blocks")? {
            let ctx = format!("blocks.{name}");
            if !valid_path(&name) {
                return Err(format!("{ctx}: block names must be [a-z][a-z0-9_]*"));
            }
            let s = as_set(&e, &ctx)?;
            check_keys(
                &s,
                &["name", "hardness", "resistance", "luminance", "sound", "requiresTool", "item", "creativeTab", "texture"],
                &ctx,
            )?;
            let hardness = opt_float(&s, "hardness", 1.5, &ctx)?;
            let resistance = opt_float(&s, "resistance", 6.0, &ctx)?;
            if hardness < 0.0 || resistance < 0.0 {
                return Err(format!("{ctx}: hardness/resistance must be >= 0"));
            }
            let luminance = opt_int(&s, "luminance", 0, &ctx)?;
            if !(0..=15).contains(&luminance) {
                return Err(format!("{ctx}: luminance must be 0..15"));
            }
            let sound = match opt_str(&s, "sound", &ctx)? {
                Some(k) => Some(lookup(SOUNDS, &k, &format!("{ctx}.sound"))?),
                None => None,
            };
            let tab = match opt_str(&s, "creativeTab", &ctx)? {
                Some(k) => Some(lookup(TABS, &k, &format!("{ctx}.creativeTab"))?),
                None => None,
            };
            let texture =
                opt_str(&s, "texture", &ctx)?.unwrap_or_else(|| "minecraft:block/stone".into());
            if !valid_id(&texture) {
                return Err(format!("{ctx}.texture: `{texture}` is not a valid texture id"));
            }
            m.blocks.insert(
                name.clone(),
                Block {
                    display: opt_str(&s, "name", &ctx)?.unwrap_or_else(|| title_case(&name)),
                    hardness,
                    resistance,
                    luminance,
                    sound,
                    requires_tool: opt_bool(&s, "requiresTool", false, &ctx)?,
                    item: opt_bool(&s, "item", true, &ctx)?,
                    tab,
                    texture,
                },
            );
        }
    }

    if let Some(i) = entries.get("items") {
        for (name, e) in as_set(i, "items")? {
            let ctx = format!("items.{name}");
            if !valid_path(&name) {
                return Err(format!("{ctx}: item names must be [a-z][a-z0-9_]*"));
            }
            let s = as_set(&e, &ctx)?;
            check_keys(&s, &["name", "maxCount", "fireproof", "creativeTab", "texture"], &ctx)?;
            let max_count = opt_int(&s, "maxCount", 64, &ctx)?;
            if !(1..=99).contains(&max_count) {
                return Err(format!("{ctx}: maxCount must be 1..99"));
            }
            let tab = match opt_str(&s, "creativeTab", &ctx)? {
                Some(k) => Some(lookup(TABS, &k, &format!("{ctx}.creativeTab"))?),
                None => None,
            };
            let texture = opt_str(&s, "texture", &ctx)?
                .unwrap_or_else(|| "minecraft:item/amethyst_shard".into());
            if !valid_id(&texture) {
                return Err(format!("{ctx}.texture: `{texture}` is not a valid texture id"));
            }
            m.items.insert(
                name.clone(),
                Item {
                    display: opt_str(&s, "name", &ctx)?.unwrap_or_else(|| title_case(&name)),
                    max_count,
                    fireproof: opt_bool(&s, "fireproof", false, &ctx)?,
                    tab,
                    texture,
                },
            );
        }
    }

    // registry-id and generated-Java-field collision checks
    let mut fields = BTreeSet::new();
    for (name, b) in &m.blocks {
        fields.insert(name.to_uppercase());
        if b.item {
            if m.items.contains_key(name) {
                return Err(format!(
                    "block `{name}` has item = true but an item with the same name exists (registry id clash)"
                ));
            }
            if !fields.insert(format!("{}_ITEM", name.to_uppercase())) {
                return Err(format!("block `{name}` generates a Java field that collides; rename it"));
            }
        }
    }
    for name in m.items.keys() {
        if !fields.insert(name.to_uppercase()) {
            return Err(format!("`{name}` collides with a generated Java field name; rename it"));
        }
    }

    if let Some(r) = entries.get("recipes") {
        for (name, e) in as_set(r, "recipes")? {
            let ctx = format!("recipes.{name}");
            if !valid_path(&name) {
                return Err(format!("{ctx}: recipe names must be [a-z][a-z0-9_]*"));
            }
            let s = as_set(&e, &ctx)?;
            check_keys(&s, &["type", "ingredients", "result"], &ctx)?;
            let ty = get_str(&s, "type", &ctx)?;
            if ty != "shapeless" {
                return Err(format!("{ctx}: only type = \"shapeless\" is supported in v0.1"));
            }
            let list = match as_val(req(&s, "ingredients", &ctx)?, &ctx)? {
                ast::Expr::List(l) => l.clone(),
                _ => return Err(format!("{ctx}.ingredients: expected a list of item ids")),
            };
            let mut ingredients = Vec::new();
            for item in list.items() {
                let raw = str_of(&Entry::Val(item), &format!("{ctx}.ingredients"))?;
                ingredients.push(qualify(&raw, &m.id, &format!("{ctx}.ingredients"))?);
            }
            if ingredients.is_empty() || ingredients.len() > 9 {
                return Err(format!("{ctx}: shapeless recipes need 1..9 ingredients"));
            }
            let result = as_set(req(&s, "result", &ctx)?, &format!("{ctx}.result"))?;
            check_keys(&result, &["id", "count"], &format!("{ctx}.result"))?;
            let result_id = qualify(
                &get_str(&result, "id", &format!("{ctx}.result"))?,
                &m.id,
                &format!("{ctx}.result.id"),
            )?;
            let result_count = opt_int(&result, "count", 1, &format!("{ctx}.result"))?;
            if !(1..=99).contains(&result_count) {
                return Err(format!("{ctx}.result.count must be 1..99"));
            }
            m.recipes.insert(
                name,
                Recipe { ingredients, result_id, result_count },
            );
        }
    }

    if let Some(ev) = entries.get("events") {
        let s = as_set(ev, "events")?;
        check_keys(&s, &["onUseBlock", "onUseItem"], "events")?;
        if let Some(e) = s.get("onUseBlock") {
            m.on_use_block = Some(handler(e, EventKind::UseBlock, "events.onUseBlock")?);
        }
        if let Some(e) = s.get("onUseItem") {
            m.on_use_item = Some(handler(e, EventKind::UseItem, "events.onUseItem")?);
        }
    }

    Ok(m)
}

// ---------- handlers ----------

fn handler(e: &Entry, kind: EventKind, ctx: &str) -> Result<Handler, String> {
    let lam = match as_val(e, ctx)? {
        ast::Expr::Lambda(l) => l.clone(),
        _ => {
            return Err(format!(
                "{ctx}: expected a lambda like `{{ world, player }}: [ ... ]`"
            ))
        }
    };
    let pat = match lam
        .param()
        .ok_or_else(|| format!("{ctx}: missing lambda parameter"))?
    {
        ast::Param::Pattern(p) => p,
        ast::Param::IdentParam(_) => {
            return Err(format!("{ctx}: use a pattern lambda `{{ world, player }}: ...`"))
        }
    };
    if pat.at_token().is_some() || pat.pat_bind().is_some() {
        return Err(format!("{ctx}: `@` pattern bindings are not supported in v0.1"));
    }
    if pat.ellipsis_token().is_some() {
        return Err(format!("{ctx}: `...` is not supported (params are a fixed set)"));
    }
    let allowed: &[&str] = match kind {
        EventKind::UseBlock => &["player", "world", "hand", "hit", "pos"],
        EventKind::UseItem => &["player", "world", "hand", "stack"],
    };
    let mut params = BTreeSet::new();
    for entry in pat.pat_entries() {
        if entry.question_token().is_some() || entry.default().is_some() {
            return Err(format!("{ctx}: parameter defaults (`?`) are not supported in v0.1"));
        }
        let id = entry
            .ident()
            .ok_or_else(|| format!("{ctx}: missing parameter name"))?;
        let name = id.syntax().text().to_string();
        if !allowed.contains(&name.as_str()) {
            return Err(format!(
                "{ctx}: unknown parameter `{name}` (available: {})",
                allowed.join(", ")
            ));
        }
        if !params.insert(name.clone()) {
            return Err(format!("{ctx}: duplicate parameter `{name}`"));
        }
    }
    let body_expr = lam
        .body()
        .ok_or_else(|| format!("{ctx}: missing lambda body"))?;
    let mut scope = params.clone();
    let body = lower_body(&body_expr, &mut scope, ctx)?;
    Ok(Handler { kind, params, body })
}

fn lower_body(e: &ast::Expr, scope: &mut BTreeSet<String>, ctx: &str) -> Result<Body, String> {
    match e {
        ast::Expr::List(l) => {
            let items: Vec<ast::Expr> = l.items().collect();
            if items.is_empty() {
                return Err(format!(
                    "{ctx}: empty handler body; end with \"success\" / \"pass\" / \"fail\" / \"consume\""
                ));
            }
            let mut stmts = Vec::new();
            for it in &items[..items.len() - 1] {
                stmts.push(lower_stmt(it, scope, ctx)?);
            }
            let mut last = lower_tail(items.last().unwrap(), scope, ctx)?;
            stmts.append(&mut last.stmts);
            Ok(Body { stmts, tail: last.tail })
        }
        _ => lower_tail(e, scope, ctx),
    }
}

fn lower_tail(e: &ast::Expr, scope: &mut BTreeSet<String>, ctx: &str) -> Result<Body, String> {
    match e {
        ast::Expr::Str(s) => {
            let text = str_of(&Entry::Val(ast::Expr::Str(s.clone())), ctx)?;
            let ret = match text.as_str() {
                "success" => Ret::Success,
                "pass" => Ret::Pass,
                "fail" => Ret::Fail,
                "consume" => Ret::Consume,
                _ => {
                    return Err(format!(
                        "{ctx}: a handler must end with \"success\", \"pass\", \"fail\" or \"consume\" (got \"{text}\")"
                    ))
                }
            };
            Ok(Body { stmts: vec![], tail: Tail::Ret(ret) })
        }
        ast::Expr::IfElse(ie) => {
            let cond = lower_expr(
                &ie.condition().ok_or_else(|| format!("{ctx}: if without condition"))?,
                scope,
                ctx,
            )?;
            let then_e = ie.body().ok_or_else(|| format!("{ctx}: if without then-branch"))?;
            let else_e = ie.else_body().ok_or_else(|| format!("{ctx}: if without else-branch"))?;
            let mut s1 = scope.clone();
            let mut s2 = scope.clone();
            let t = lower_body(&then_e, &mut s1, ctx)?;
            let f = lower_body(&else_e, &mut s2, ctx)?;
            Ok(Body { stmts: vec![], tail: Tail::If(cond, Box::new(t), Box::new(f)) })
        }
        ast::Expr::LetIn(li) => {
            let (lets, inner) = lower_let(li, scope, ctx)?;
            let mut b = lower_body(&inner, scope, ctx)?;
            let mut stmts = lets;
            stmts.append(&mut b.stmts);
            Ok(Body { stmts, tail: b.tail })
        }
        ast::Expr::Paren(p) => lower_tail(
            &p.expr().ok_or_else(|| format!("{ctx}: empty parentheses"))?,
            scope,
            ctx,
        ),
        _ => Err(format!(
            "{ctx}: handler body must be an effect list ending in a result string, an if/else, or let ... in"
        )),
    }
}

fn lower_let(
    li: &ast::LetIn,
    scope: &mut BTreeSet<String>,
    ctx: &str,
) -> Result<(Vec<Stmt>, ast::Expr), String> {
    if li.inherits().next().is_some() {
        return Err(format!("{ctx}: `inherit` is not supported in v0.1"));
    }
    let mut stmts = Vec::new();
    for av in li.attrpath_values() {
        let ap = av
            .attrpath()
            .ok_or_else(|| format!("{ctx}: missing let binding name"))?;
        let attrs: Vec<ast::Attr> = ap.attrs().collect();
        if attrs.len() != 1 {
            return Err(format!("{ctx}: nested let paths are not supported in v0.1"));
        }
        let name = attr_name(&attrs[0], ctx)?;
        if !valid_java_ident(&name) {
            return Err(format!("{ctx}: let binding `{name}` is not a valid Java local name"));
        }
        if scope.contains(&name) {
            return Err(format!(
                "{ctx}: `let {name}` shadows an existing binding (Java locals cannot shadow; rename it)"
            ));
        }
        let v = av
            .value()
            .ok_or_else(|| format!("{ctx}: let binding `{name}` needs a value"))?;
        let ex = lower_expr(&v, scope, ctx)?;
        scope.insert(name.clone());
        stmts.push(Stmt::Let(name, ex));
    }
    let body = li
        .body()
        .ok_or_else(|| format!("{ctx}: let ... in is missing its body"))?;
    Ok((stmts, body))
}

fn lower_stmt(e: &ast::Expr, scope: &BTreeSet<String>, ctx: &str) -> Result<Stmt, String> {
    match e {
        ast::Expr::Apply(_) => {
            let (head, args) = flatten(e);
            let name = head_name(&head).ok_or_else(|| {
                format!("{ctx}: effect statements must call a builtin like (setBlock pos \"stone\")")
            })?;
            if let Some(&(_, arity)) = EFFECTS.iter().find(|(n, _)| *n == name) {
                if args.len() != arity {
                    return Err(format!(
                        "{ctx}: `{name}` takes {arity} argument(s), got {}",
                        args.len()
                    ));
                }
                let mut a = Vec::new();
                for arg in &args {
                    a.push(lower_expr(arg, scope, ctx)?);
                }
                let mut it = a.into_iter();
                let fx = match name.as_str() {
                    "log" => Effect::Log(it.next().unwrap()),
                    "sendMessage" => Effect::SendMessage(it.next().unwrap(), it.next().unwrap()),
                    "setBlock" => Effect::SetBlock(it.next().unwrap(), it.next().unwrap()),
                    "breakBlock" => Effect::BreakBlock(it.next().unwrap()),
                    "giveItem" => {
                        Effect::GiveItem(it.next().unwrap(), it.next().unwrap(), it.next().unwrap())
                    }
                    "playSound" => Effect::PlaySound(it.next().unwrap(), it.next().unwrap()),
                    _ => unreachable!(),
                };
                Ok(Stmt::Effect(fx))
            } else if QUERIES.iter().any(|(n, _)| *n == name) {
                Err(format!(
                    "{ctx}: `{name}` is a pure query — use it in a condition or interpolation, not as a statement"
                ))
            } else {
                Err(format!(
                    "{ctx}: unknown effect `{name}` (effects: log, sendMessage, setBlock, breakBlock, giveItem, playSound)"
                ))
            }
        }
        ast::Expr::Paren(p) => lower_stmt(
            &p.expr().ok_or_else(|| format!("{ctx}: empty parentheses"))?,
            scope,
            ctx,
        ),
        _ => Err(format!(
            "{ctx}: expected an effect call like (sendMessage player \"hi\"); handler lists run effects in order"
        )),
    }
}

fn flatten(e: &ast::Expr) -> (ast::Expr, Vec<ast::Expr>) {
    let mut args = Vec::new();
    let mut cur = e.clone();
       while let ast::Expr::Apply(ap) = cur.clone() {
        match (ap.lambda(), ap.argument()) {
            (Some(f), Some(a)) => {
                args.push(a);
                cur = f;
            }
            _ => break,
        }
    }
    args.reverse();
    (cur, args)
}

fn head_name(e: &ast::Expr) -> Option<String> {
    match e {
        ast::Expr::Ident(id) => Some(id.syntax().text().to_string()),
        _ => None,
    }
}

// ---------- pure expressions ----------

fn lower_expr(e: &ast::Expr, scope: &BTreeSet<String>, ctx: &str) -> Result<Expr, String> {
    match e {
        ast::Expr::Literal(l) => match l.kind() {
            ast::LiteralKind::Integer(i) => {
                let v = i.value().map_err(|e| format!("{ctx}: invalid integer: {e}"))?;
                Ok(Expr::Int(i32::try_from(v).map_err(|_| {
                    format!("{ctx}: {v} does not fit a JVM int (v0.1 ints are 32-bit)")
                })?))
            }
            ast::LiteralKind::Float(f) => {
                let v = f.value().map_err(|e| format!("{ctx}: invalid float: {e}"))?;
                let narrow = v as f32;
                if !v.is_finite() || !narrow.is_finite() {
                    return Err(format!("{ctx}: {v} does not fit a JVM float"));
                }
                Ok(Expr::Float(narrow))
            }
            _ => Err(format!("{ctx}: only integer and float literals are supported here")),
        },
        ast::Expr::Str(s) => {
            let mut parts = Vec::new();
            for part in s.normalized_parts() {
                match part {
                    InterpolPart::Literal(t) => parts.push(SPart::Lit(t)),
                    InterpolPart::Interpolation(ip) => {
                        let inner = ip
                            .expr()
                            .ok_or_else(|| format!("{ctx}: empty interpolation"))?;
                        parts.push(SPart::Interp(lower_expr(&inner, scope, ctx)?));
                    }
                }
            }
            Ok(Expr::Str(parts))
        }
        ast::Expr::Ident(id) => {
            let name = id.syntax().text().to_string();
            match name.as_str() {
                "true" => Ok(Expr::Bool(true)),
                "false" => Ok(Expr::Bool(false)),
                "null" => Err(format!("{ctx}: `null` has no JVM mapping in v0.1")),
                _ => {
                    if scope.contains(&name) {
                        Ok(Expr::Var(name))
                    } else if EFFECTS.iter().any(|(n, _)| *n == name) {
                        Err(format!("{ctx}: `{name}` is an effect, not a value"))
                    } else if QUERIES.iter().any(|(n, _)| *n == name) {
                        Err(format!("{ctx}: query `{name}` needs arguments, e.g. ({name} world)"))
                    } else {
                        Err(format!(
                            "{ctx}: unbound variable `{name}` (in scope: {})",
                            scope.iter().cloned().collect::<Vec<_>>().join(", ")
                        ))
                    }
                }
            }
        }
        ast::Expr::Paren(p) => lower_expr(
            &p.expr().ok_or_else(|| format!("{ctx}: empty parentheses"))?,
            scope,
            ctx,
        ),
        ast::Expr::BinOp(b) => {
            let op = b.operator().ok_or_else(|| format!("{ctx}: missing operator"))?;
            let lhs = lower_expr(&b.lhs().ok_or_else(|| format!("{ctx}: missing lhs"))?, scope, ctx)?;
            let rhs = lower_expr(&b.rhs().ok_or_else(|| format!("{ctx}: missing rhs"))?, scope, ctx)?;
            use ast::BinOpKind::*;
            Ok(match op {
                Add => Expr::Bin("+", Box::new(lhs), Box::new(rhs)),
                Sub => Expr::Bin("-", Box::new(lhs), Box::new(rhs)),
                Mul => Expr::Bin("*", Box::new(lhs), Box::new(rhs)),
                Div => Expr::Bin("/", Box::new(lhs), Box::new(rhs)),
                Less => Expr::Bin("<", Box::new(lhs), Box::new(rhs)),
                LessOrEq => Expr::Bin("<=", Box::new(lhs), Box::new(rhs)),
                More => Expr::Bin(">", Box::new(lhs), Box::new(rhs)),
                MoreOrEq => Expr::Bin(">=", Box::new(lhs), Box::new(rhs)),
                And => Expr::Bin("&&", Box::new(lhs), Box::new(rhs)),
                Or => Expr::Bin("||", Box::new(lhs), Box::new(rhs)),
                Equal => Expr::Eq(Box::new(lhs), Box::new(rhs), false),
                NotEqual => Expr::Eq(Box::new(lhs), Box::new(rhs), true),
                Implication => Expr::Bin(
                    "||",
                    Box::new(Expr::Unary("!", Box::new(lhs))),
                    Box::new(rhs),
                ),
                Concat => return Err(format!("{ctx}: `++` is not supported in v0.1")),
                Update => return Err(format!("{ctx}: `//` is not supported in v0.1")),
            })
        }
        ast::Expr::UnaryOp(u) => {
            let op = u.operator().ok_or_else(|| format!("{ctx}: missing operator"))?;
            let inner = lower_expr(
                &u.expr().ok_or_else(|| format!("{ctx}: missing operand"))?,
                scope,
                ctx,
            )?;
            Ok(match op {
                ast::UnaryOpKind::Invert => Expr::Unary("!", Box::new(inner)),
                ast::UnaryOpKind::Negate => Expr::Unary("-", Box::new(inner)),
            })
        }
        ast::Expr::IfElse(ie) => {
            let c = lower_expr(
                &ie.condition().ok_or_else(|| format!("{ctx}: if without condition"))?,
                scope,
                ctx,
            )?;
            let t = lower_expr(
                &ie.body().ok_or_else(|| format!("{ctx}: if without then-branch"))?,
                scope,
                ctx,
            )?;
            let f = lower_expr(
                &ie.else_body().ok_or_else(|| format!("{ctx}: if without else-branch"))?,
                scope,
                ctx,
            )?;
            Ok(Expr::If(Box::new(c), Box::new(t), Box::new(f)))
        }
        ast::Expr::Apply(_) => {
            let (head, args) = flatten(e);
            let name = head_name(&head).ok_or_else(|| {
                format!("{ctx}: only builtin queries can be called in value position")
            })?;
            if let Some(&(_, arity)) = QUERIES.iter().find(|(n, _)| *n == name) {
                if args.len() != arity {
                    return Err(format!(
                        "{ctx}: query `{name}` takes {arity} argument(s), got {}",
                        args.len()
                    ));
                }
                let mut a = Vec::new();
                for arg in &args {
                    a.push(lower_expr(arg, scope, ctx)?);
                }
                let mut it = a.into_iter();
                Ok(match name.as_str() {
                    "isClient" => Expr::IsClient(Box::new(it.next().unwrap())),
                    "isSneaking" => Expr::IsSneaking(Box::new(it.next().unwrap())),
                    "heldItem" => Expr::HeldItem(Box::new(it.next().unwrap())),
                    "getBlock" => Expr::GetBlock(Box::new(it.next().unwrap()), Box::new(it.next().unwrap())),
                    _ => unreachable!(),
                })
            } else if EFFECTS.iter().any(|(n, _)| *n == name) {
                Err(format!(
                    "{ctx}: `{name}` is a side effect — put it in the handler's effect list, not in a value"
                ))
            } else {
                Err(format!(
                    "{ctx}: unknown function `{name}` (queries: isClient, isSneaking, heldItem, getBlock)"
                ))
            }
        }
        ast::Expr::List(_) => Err(format!(
            "{ctx}: lists are effect sequences (handler bodies) or recipe ingredients, not values"
        )),
        ast::Expr::AttrSet(_) => Err(format!(
            "{ctx}: attribute sets describe mod content at the top level, not runtime values"
        )),
        ast::Expr::LetIn(_) => Err(format!(
            "{ctx}: `let ... in` is only allowed wrapping a handler body in v0.1"
        )),
        ast::Expr::Lambda(_) => Err(format!("{ctx}: lambdas are only allowed as event handlers")),
        ast::Expr::Select(_) | ast::Expr::HasAttr(_) => Err(format!(
            "{ctx}: attribute selection (`.` / `?`) is not supported in v0.1"
        )),
        ast::Expr::With(_) => Err(format!("{ctx}: `with` is not supported (it hides effect scope)")),
        ast::Expr::Assert(_) => Err(format!("{ctx}: `assert` is not supported in v0.1")),
        ast::Expr::LegacyLet(_) => Err(format!("{ctx}: legacy `let {{ }}` is not supported")),
        ast::Expr::Path(_) => Err(format!("{ctx}: path literals are not supported")),
        ast::Expr::Root(_) | ast::Expr::Error(_) => Err(format!("{ctx}: unexpected syntax")),
    }
}
