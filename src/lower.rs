use rnix::ast::{self, AstToken, HasEntry, InterpolPart};
use rowan::ast::AstNode;
use std::collections::{BTreeMap, BTreeSet};

use crate::span::{SourceMap, Span};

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

// ---------- Lowerer & Errors ----------

pub struct LowerError {
    pub message: String,
    pub location: String,
    pub snippet: String,
}

struct Lowerer {
    sm: SourceMap,
    errors: Vec<LowerError>,
}

impl Lowerer {
    fn err(&mut self, msg: impl Into<String>, span: Span) -> String {
        let message = msg.into();
        let location = span.map(|r| self.sm.location(r)).unwrap_or_else(|| "?".into());
        let snippet = span.map(|r| self.sm.snippet(r)).unwrap_or_default();
        self.errors.push(LowerError {
            message: message.clone(),
            location: location.clone(),
            snippet: snippet.clone(),
        });
        if snippet.is_empty() {
            format!("{}: {}", location, message)
        } else {
            format!("{}: {} (at `{}`)", location, message, snippet)
        }
    }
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

fn lookup(table: &[(&str, &'static str)], key: &str, l: &mut Lowerer, span: Span) -> Result<&'static str, String> {
    table
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| *v)
        .ok_or_else(|| l.err(format!("unknown value `{}`", key), span))
}

// ---------- attribute-set collection ----------

#[derive(Clone)]
enum Entry {
    Val(ast::Expr),
    Set(BTreeMap<String, Entry>),
}
type Entries = BTreeMap<String, Entry>;

fn collect(l: &mut Lowerer, has: &impl HasEntry, span: Span) -> Result<Entries, String> {
    let mut out = Entries::new();
    if has.inherits().next().is_some() {
        return Err(l.err("`inherit` is not supported in v0.1", span));
    }
    for av in has.attrpath_values() {
        let ap = av.attrpath().ok_or_else(|| l.err("missing attribute name", av.syntax().text_range().into()))?;
        let mut path = Vec::new();
        for attr in ap.attrs() {
            path.push(attr_name(l, &attr)?);
        }
        let val = av.value().ok_or_else(|| l.err(
            format!("`{} =` needs a value", path.join(".")),
            av.syntax().text_range().into(),
        ))?;
        insert(l, &mut out, &path, Entry::Val(val))?;
    }
    Ok(out)
}

fn insert(l: &mut Lowerer, map: &mut Entries, path: &[String], entry: Entry) -> Result<(), String> {
    let key = &path[0];
    if path.len() == 1 {
        if map.contains_key(key) {
            return Err(l.err(format!("duplicate attribute `{}`", key), None));
        }
        map.insert(key.clone(), entry);
        return Ok(());
    }
    let slot = map
        .entry(key.clone())
        .or_insert_with(|| Entry::Set(Entries::new()));
    if let Entry::Val(e) = slot {
        let promoted = expr_set(l, e)?;
        *slot = Entry::Set(promoted);
    }
    match slot {
        Entry::Set(m) => insert(l, m, &path[1..], entry),
        _ => unreachable!(),
    }
}

fn attr_name(l: &mut Lowerer, attr: &ast::Attr) -> Result<String, String> {
    match attr {
        ast::Attr::Ident(id) => Ok(id.syntax().text().to_string()),
        ast::Attr::Str(s) => {
            let mut out = String::new();
            for part in s.normalized_parts() {
                match part {
                    InterpolPart::Literal(t) => out.push_str(&t),
                    _ => return Err(l.err("dynamic attribute names are not supported", s.syntax().text_range().into())),
                }
            }
            Ok(out)
        }
        ast::Attr::Dynamic(d) => Err(l.err("dynamic attribute names are not supported", d.syntax().text_range().into())),
    }
}

fn expr_set(l: &mut Lowerer, e: &ast::Expr) -> Result<Entries, String> {
    match e {
        ast::Expr::AttrSet(s) => {
            if s.rec_token().is_some() {
                return Err(l.err("`rec` attribute sets are not supported in v0.1", s.syntax().text_range().into()));
            }
            collect(l, s, s.syntax().text_range().into())
        }
        _ => Err(l.err("expected an attribute set { ... }", e.syntax().text_range().into())),
    }
}

fn as_set(l: &mut Lowerer, e: &Entry) -> Result<Entries, String> {
    match e {
        Entry::Set(m) => Ok(m.clone()),
        Entry::Val(v) => expr_set(l, v),
    }
}

fn as_val<'a>(l: &mut Lowerer, e: &'a Entry) -> Result<&'a ast::Expr, String> {
    match e {
        Entry::Val(v) => Ok(v),
        Entry::Set(_) => Err(l.err("expected a value, found an attribute set", None)),
    }
}

fn req<'a>(l: &mut Lowerer, m: &'a Entries, key: &str) -> Result<&'a Entry, String> {
    m.get(key)
        .ok_or_else(|| l.err(format!("missing required attribute `{}`", key), None))
}

fn check_keys(l: &mut Lowerer, m: &Entries, allowed: &[&str]) -> Result<(), String> {
    for k in m.keys() {
        if !allowed.contains(&k.as_str()) {
            return Err(l.err(format!("unknown attribute `{}` (allowed: {})", k, allowed.join(", ")), None));
        }
    }
    Ok(())
}

// ---------- scalar getters ----------

fn str_of(l: &mut Lowerer, e: &Entry) -> Result<String, String> {
    match as_val(l, e)? {
        ast::Expr::Str(s) => {
            let mut out = String::new();
            for part in s.normalized_parts() {
                match part {
                    InterpolPart::Literal(t) => out.push_str(&t),
                    _ => return Err(l.err("must be a literal string (no interpolation)", s.syntax().text_range().into())),
                }
            }
            Ok(out)
        }
        _ => Err(l.err("expected a string", None)),
    }
}

fn int_of(l: &mut Lowerer, e: &Entry) -> Result<i32, String> {
    match as_val(l, e)? {
        ast::Expr::Literal(li) => match li.kind() {
            ast::LiteralKind::Integer(i) => {
                let v = i.value().map_err(|err| l.err(format!("invalid integer: {}", err), i.syntax().text_range().into()))?;
                i32::try_from(v).map_err(|_| l.err(format!("{} does not fit a JVM int (v0.1 ints are 32-bit)", v), i.syntax().text_range().into()))
            }
            _ => Err(l.err("expected an integer", li.syntax().text_range().into())),
        },
        _ => Err(l.err("expected an integer", None)),
    }
}

fn float_of(l: &mut Lowerer, e: &Entry) -> Result<f32, String> {
    match as_val(l, e)? {
        ast::Expr::Literal(li) => match li.kind() {
            ast::LiteralKind::Float(f) => {
                let v = f.value().map_err(|err| l.err(format!("invalid float: {}", err), f.syntax().text_range().into()))?;
                let narrow = v as f32;
                if !v.is_finite() || !narrow.is_finite() {
                    return Err(l.err(format!("{} does not fit a JVM float", v), f.syntax().text_range().into()));
                }
                Ok(narrow)
            }
            ast::LiteralKind::Integer(i) => {
                let v = i.value().map_err(|err| l.err(format!("invalid integer: {}", err), i.syntax().text_range().into()))?;
                Ok(v as f32)
            }
            _ => Err(l.err("expected a number", li.syntax().text_range().into())),
        },
        _ => Err(l.err("expected a number", None)),
    }
}

fn bool_of(l: &mut Lowerer, e: &Entry) -> Result<bool, String> {
    match as_val(l, e)? {
        ast::Expr::Ident(id) => match id.syntax().text().to_string().as_str() {
            "true" => Ok(true),
            "false" => Ok(false),
            other => Err(l.err(format!("expected `true` or `false`, found `{}`", other), id.syntax().text_range().into())),
        },
        _ => Err(l.err("expected `true` or `false`", None)),
    }
}

fn get_str(l: &mut Lowerer, m: &Entries, key: &str) -> Result<String, String> {
   let e = req(l, m, key)?;
   str_of(l, e)
}

fn opt_str(l: &mut Lowerer, m: &Entries, key: &str) -> Result<Option<String>, String> {
    match m.get(key) {
        Some(e) => Ok(Some(str_of(l, e)?)),
        None => Ok(None),
    }
}

fn opt_int(l: &mut Lowerer, m: &Entries, key: &str, default: i32) -> Result<i32, String> {
    match m.get(key) {
        Some(e) => int_of(l, e),
        None => Ok(default),
    }
}

fn opt_float(l: &mut Lowerer, m: &Entries, key: &str, default: f32) -> Result<f32, String> {
    match m.get(key) {
        Some(e) => float_of(l, e),
        None => Ok(default),
    }
}

fn opt_bool(l: &mut Lowerer, m: &Entries, key: &str, default: bool) -> Result<bool, String> {
    match m.get(key) {
        Some(e) => bool_of(l, e),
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

fn qualify(l: &mut Lowerer, id: &str, default_ns: &str, span: Span) -> Result<String, String> {
    let full = if id.contains(':') {
        id.to_string()
    } else {
        format!("{}:{}", default_ns, id)
    };
    if !valid_id(&full) {
        return Err(l.err(format!("`{}` is not a valid identifier (ns:path)", id), span));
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
    let sm = SourceMap::new(src);
    let mut l = Lowerer { sm, errors: Vec::new() };
    l.lower_root(src)
}

impl Lowerer {
    fn lower_root(&mut self, src: &str) -> Result<Mod, String> {
        let root = ast::Root::parse(src)
            .ok()
            .map_err(|e| format!("syntax error: {}", e))?;
        let expr = root
            .expr()
            .ok_or_else(|| self.err("empty file: expected a mod attribute set `{ mod = ...; }`", None))?;
        let entries = expr_set(self, &expr)?;
        check_keys(self, &entries, &["mod", "blocks", "items", "recipes", "events"])?;

        let meta_entry = req(self, &entries, "mod")?;
        let meta = as_set(self, meta_entry)?;
        check_keys(self, &meta, &["id", "name", "version", "description", "license", "package", "class"])?;
        let id = get_str(self, &meta, "id")?;
        if !valid_modid(&id) {
            return Err(self.err(format!("`{}` is not a valid Fabric mod id (lowercase letters, digits, - and _, 2..64 chars, starting with a letter)", id), None));
        }
        let version = get_str(self, &meta, "version")?;
        let name = opt_str(self, &meta, "name")?.unwrap_or_else(|| id.clone());
        let description = opt_str(self, &meta, "description")?
            .unwrap_or_else(|| "A Minecraft mod written in Nix, compiled by nixjvm.".into());
        let license = opt_str(self, &meta, "license")?.unwrap_or_else(|| "MIT".into());
        let package =
            opt_str(self, &meta, "package")?.unwrap_or_else(|| format!("nixjvm.{}", id.replace('-', "_")));
        for seg in package.split('.') {
            if !valid_java_ident(seg) {
                return Err(self.err(format!("`{}` is not a valid Java package segment", seg), None));
            }
        }
        let class = opt_str(self, &meta, "class")?.unwrap_or_else(|| format!("{}Mod", pascal(&id)));
        if !valid_java_ident(&class) {
            return Err(self.err(format!("`{}` is not a valid Java class name", class), None));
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
            for (name, e) in as_set(self, b)? {
                if !valid_path(&name) {
                    return Err(self.err("block names must be [a-z][a-z0-9_]*", None));
                }
                let s = as_set(self, &e)?;
                check_keys(
                    self,
                    &s,
                    &["name", "hardness", "resistance", "luminance", "sound", "requiresTool", "item", "creativeTab", "texture"],
                )?;
                let hardness = opt_float(self, &s, "hardness", 1.5)?;
                let resistance = opt_float(self, &s, "resistance", 6.0)?;
                if hardness < 0.0 || resistance < 0.0 {
                    return Err(self.err("hardness/resistance must be >= 0", None));
                }
                let luminance = opt_int(self, &s, "luminance", 0)?;
                if !(0..=15).contains(&luminance) {
                    return Err(self.err("luminance must be 0..15", None));
                }
                let sound = match opt_str(self, &s, "sound")? {
                    Some(k) => Some(lookup(SOUNDS, &k, self, None)?),
                    None => None,
                };
                let tab = match opt_str(self, &s, "creativeTab")? {
                    Some(k) => Some(lookup(TABS, &k, self, None)?),
                    None => None,
                };
                let texture =
                    opt_str(self, &s, "texture")?.unwrap_or_else(|| "minecraft:block/stone".into());
                if !valid_id(&texture) {
                    return Err(self.err(format!("`{}` is not a valid texture id", texture), None));
                }
                m.blocks.insert(
                    name.clone(),
                    Block {
                        display: opt_str(self, &s, "name")?.unwrap_or_else(|| title_case(&name)),
                        hardness,
                        resistance,
                        luminance,
                        sound,
                        requires_tool: opt_bool(self, &s, "requiresTool", false)?,
                        item: opt_bool(self, &s, "item", true)?,
                        tab,
                        texture,
                    },
                );
            }
        }

        if let Some(i) = entries.get("items") {
            for (name, e) in as_set(self, i)? {
                if !valid_path(&name) {
                    return Err(self.err("item names must be [a-z][a-z0-9_]*", None));
                }
                let s = as_set(self, &e)?;
                check_keys(self, &s, &["name", "maxCount", "fireproof", "creativeTab", "texture"])?;
                let max_count = opt_int(self, &s, "maxCount", 64)?;
                if !(1..=99).contains(&max_count) {
                    return Err(self.err("maxCount must be 1..99", None));
                }
                let tab = match opt_str(self, &s, "creativeTab")? {
                    Some(k) => Some(lookup(TABS, &k, self, None)?),
                    None => None,
                };
                let texture = opt_str(self, &s, "texture")?
                    .unwrap_or_else(|| "minecraft:item/amethyst_shard".into());
                if !valid_id(&texture) {
                    return Err(self.err(format!("`{}` is not a valid texture id", texture), None));
                }
                m.items.insert(
                    name.clone(),
                    Item {
                        display: opt_str(self, &s, "name")?.unwrap_or_else(|| title_case(&name)),
                        max_count,
                        fireproof: opt_bool(self, &s, "fireproof", false)?,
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
                    return Err(self.err(format!("block `{}` has item = true but an item with the same name exists (registry id clash)", name), None));
                }
                if !fields.insert(format!("{}_ITEM", name.to_uppercase())) {
                    return Err(self.err(format!("block `{}` generates a Java field that collides; rename it", name), None));
                }
            }
        }
        for name in m.items.keys() {
            if !fields.insert(name.to_uppercase()) {
                return Err(self.err(format!("`{}` collides with a generated Java field name; rename it", name), None));
            }
        }

        if let Some(r) = entries.get("recipes") {
            for (name, e) in as_set(self, r)? {
                if !valid_path(&name) {
                    return Err(self.err("recipe names must be [a-z][a-z0-9_]*", None));
                }
                let s = as_set(self, &e)?;
                check_keys(self, &s, &["type", "ingredients", "result"])?;
                let ty = get_str(self, &s, "type")?;
                if ty != "shapeless" {
                    return Err(self.err("only type = \"shapeless\" is supported in v0.1", None));
                }
               let ingredients_entry = req(self, &s, "ingredients")?;
               let list = match as_val(self, ingredients_entry)? {
                    ast::Expr::List(l) => l.clone(),
                    _ => return Err(self.err("ingredients: expected a list of item ids", None)),
                };
                let mut ingredients = Vec::new();
                for item in list.items() {
                    let span = item.syntax().text_range();
                    let raw = str_of(self, &Entry::Val(item))?;
                    ingredients.push(qualify(self, &raw, &m.id, span.into())?);
                }
                if ingredients.is_empty() || ingredients.len() > 9 {
                    return Err(self.err("shapeless recipes need 1..9 ingredients", None));
                }
                let result_entry = req(self, &s, "result")?;
                let result = as_set(self, result_entry)?;
                check_keys(self, &result, &["id", "count"])?;
                let raw_id = get_str(self, &result, "id")?;
                let result_id = qualify(self, &raw_id, &m.id, None)?;
                let result_count = opt_int(self, &result, "count", 1)?;
                if !(1..=99).contains(&result_count) {
                    return Err(self.err("result.count must be 1..99", None));
                }
                m.recipes.insert(
                    name,
                    Recipe { ingredients, result_id, result_count },
                );
            }
        }

        if let Some(ev) = entries.get("events") {
            let s = as_set(self, ev)?;
            check_keys(self, &s, &["onUseBlock", "onUseItem"])?;
            if let Some(e) = s.get("onUseBlock") {
                m.on_use_block = Some(self.handler(e, EventKind::UseBlock, "onUseBlock")?);
            }
            if let Some(e) = s.get("onUseItem") {
                m.on_use_item = Some(self.handler(e, EventKind::UseItem, "onUseItem")?);
            }
        }

        Ok(m)
    }

    // ---------- handlers ----------

    fn handler(&mut self, e: &Entry, kind: EventKind, ctx: &str) -> Result<Handler, String> {
        let lam = match as_val(self, e)? {
            ast::Expr::Lambda(l) => l.clone(),
            _ => {
                return Err(self.err(
                    format!("{}: expected a lambda like `{{ world, player }}: [ ... ]`", ctx),
                    None,
                ))
            }
        };
        let pat = match lam
            .param()
            .ok_or_else(|| self.err(format!("{}: missing lambda parameter", ctx), lam.syntax().text_range().into()))?
        {
            ast::Param::Pattern(p) => p,
            ast::Param::IdentParam(_) => {
                return Err(self.err(format!("{}: use a pattern lambda `{{ world, player }}: ...`", ctx), lam.syntax().text_range().into()))
            }
        };
        if pat.at_token().is_some() || pat.pat_bind().is_some() {
            return Err(self.err(format!("{}: `@` pattern bindings are not supported in v0.1", ctx), pat.syntax().text_range().into()));
        }
        if pat.ellipsis_token().is_some() {
            return Err(self.err(format!("{}: `...` is not supported (params are a fixed set)", ctx), pat.syntax().text_range().into()));
        }
        let allowed: &[&str] = match kind {
            EventKind::UseBlock => &["player", "world", "hand", "hit", "pos"],
            EventKind::UseItem => &["player", "world", "hand", "stack"],
        };
        let mut params = BTreeSet::new();
        for entry in pat.pat_entries() {
            if entry.question_token().is_some() || entry.default().is_some() {
                return Err(self.err(format!("{}: parameter defaults (`?`) are not supported in v0.1", ctx), entry.syntax().text_range().into()));
            }
            let id = entry
                .ident()
                .ok_or_else(|| self.err(format!("{}: missing parameter name", ctx), entry.syntax().text_range().into()))?;
            let name = id.syntax().text().to_string();
            if !allowed.contains(&name.as_str()) {
                return Err(self.err(
                    format!("{}: unknown parameter `{}` (available: {})", ctx, name, allowed.join(", ")),
                    id.syntax().text_range().into(),
                ));
            }
            if !params.insert(name.clone()) {
                return Err(self.err(format!("{}: duplicate parameter `{}`", ctx, name), id.syntax().text_range().into()));
            }
        }
        let body_expr = lam
            .body()
            .ok_or_else(|| self.err(format!("{}: missing lambda body", ctx), lam.syntax().text_range().into()))?;
        let mut scope = params.clone();
        let body = self.lower_body(&body_expr, &mut scope, ctx)?;
        Ok(Handler { kind, params, body })
    }

    fn lower_body(&mut self, e: &ast::Expr, scope: &mut BTreeSet<String>, ctx: &str) -> Result<Body, String> {
        match e {
            ast::Expr::List(l) => {
                let items: Vec<ast::Expr> = l.items().collect();
                if items.is_empty() {
                    return Err(self.err(
                        format!("{}: empty handler body; end with \"success\" / \"pass\" / \"fail\" / \"consume\"", ctx),
                        l.syntax().text_range().into(),
                    ));
                }
                let mut stmts = Vec::new();
                for it in &items[..items.len() - 1] {
                    stmts.push(self.lower_stmt(it, scope, ctx)?);
                }
                let mut last = self.lower_tail(items.last().unwrap(), scope, ctx)?;
                stmts.append(&mut last.stmts);
                Ok(Body { stmts, tail: last.tail })
            }
            _ => self.lower_tail(e, scope, ctx),
        }
    }

    fn lower_tail(&mut self, e: &ast::Expr, scope: &mut BTreeSet<String>, ctx: &str) -> Result<Body, String> {
        match e {
            ast::Expr::Str(s) => {
                let text = str_of(self, &Entry::Val(ast::Expr::Str(s.clone())))?;
                let ret = match text.as_str() {
                    "success" => Ret::Success,
                    "pass" => Ret::Pass,
                    "fail" => Ret::Fail,
                    "consume" => Ret::Consume,
                    _ => {
                        return Err(self.err(
                            format!("{}: a handler must end with \"success\", \"pass\", \"fail\" or \"consume\" (got \"{}\")", ctx, text),
                            s.syntax().text_range().into(),
                        ))
                    }
                };
                Ok(Body { stmts: vec![], tail: Tail::Ret(ret) })
            }
            ast::Expr::IfElse(ie) => {
                let cond_e = ie
                    .condition()
                    .ok_or_else(|| self.err(format!("{}: if without condition", ctx), ie.syntax().text_range().into()))?;
                let cond = self.lower_expr(&cond_e, scope, ctx)?;
                let then_e = ie.body().ok_or_else(|| self.err(format!("{}: if without then-branch", ctx), ie.syntax().text_range().into()))?;
                let else_e = ie.else_body().ok_or_else(|| self.err(format!("{}: if without else-branch", ctx), ie.syntax().text_range().into()))?;
                let mut s1 = scope.clone();
                let mut s2 = scope.clone();
                let t = self.lower_body(&then_e, &mut s1, ctx)?;
                let f = self.lower_body(&else_e, &mut s2, ctx)?;
                Ok(Body { stmts: vec![], tail: Tail::If(cond, Box::new(t), Box::new(f)) })
            }
            ast::Expr::LetIn(li) => {
                let (lets, inner) = self.lower_let(li, scope, ctx)?;
                let mut b = self.lower_body(&inner, scope, ctx)?;
                let mut stmts = lets;
                stmts.append(&mut b.stmts);
                Ok(Body { stmts, tail: b.tail })
            }
            ast::Expr::Paren(p) => {
                let p_span = p.syntax().text_range();
                let inner = p.expr().ok_or_else(|| self.err(format!("{}: empty parentheses", ctx), p_span.into()))?;
                                self.lower_tail(&inner, scope, ctx)
            }
            _ => Err(self.err(
                format!("{}: handler body must be an effect list ending in a result string, an if/else, or let ... in", ctx),
                e.syntax().text_range().into(),
            )),
        }
    }

    fn lower_let(
        &mut self,
        li: &ast::LetIn,
        scope: &mut BTreeSet<String>,
        ctx: &str,
    ) -> Result<(Vec<Stmt>, ast::Expr), String> {
        if li.inherits().next().is_some() {
            return Err(self.err(format!("{}: `inherit` is not supported in v0.1", ctx), li.syntax().text_range().into()));
        }
        let mut stmts = Vec::new();
        for av in li.attrpath_values() {
            let ap = av
                .attrpath()
                .ok_or_else(|| self.err(format!("{}: missing let binding name", ctx), av.syntax().text_range().into()))?;
            let attrs: Vec<ast::Attr> = ap.attrs().collect();
            if attrs.len() != 1 {
                return Err(self.err(format!("{}: nested let paths are not supported in v0.1", ctx), ap.syntax().text_range().into()));
            }
            let name = attr_name(self, &attrs[0])?;
            if !valid_java_ident(&name) {
                return Err(self.err(format!("{}: let binding `{}` is not a valid Java local name", ctx, name), attrs[0].syntax().text_range().into()));
            }
            if scope.contains(&name) {
                return Err(self.err(
                    format!("{}: `let {}` shadows an existing binding (Java locals cannot shadow; rename it)", ctx, name),
                    attrs[0].syntax().text_range().into(),
                ));
            }
            let v = av
                .value()
                .ok_or_else(|| self.err(format!("{}: let binding `{}` needs a value", ctx, name), av.syntax().text_range().into()))?;
            let ex = self.lower_expr(&v, scope, ctx)?;
            scope.insert(name.clone());
            stmts.push(Stmt::Let(name, ex));
        }
        let body = li
            .body()
            .ok_or_else(|| self.err(format!("{}: let ... in is missing its body", ctx), li.syntax().text_range().into()))?;
        Ok((stmts, body))
    }

    fn lower_stmt(&mut self, e: &ast::Expr, scope: &BTreeSet<String>, ctx: &str) -> Result<Stmt, String> {
        match e {
            ast::Expr::Apply(_) => {
                let (head, args) = flatten(e);
                let name = head_name(&head).ok_or_else(|| {
                    self.err(format!("{}: effect statements must call a builtin like (setBlock pos \"stone\")", ctx), e.syntax().text_range().into())
                })?;
                if let Some(&(_, arity)) = EFFECTS.iter().find(|(n, _)| *n == name) {
                    if args.len() != arity {
                        return Err(self.err(
                            format!("{}: `{}` takes {} argument(s), got {}", ctx, name, arity, args.len()),
                            e.syntax().text_range().into(),
                        ));
                    }
                    let mut a = Vec::new();
                    for arg in &args {
                        a.push(self.lower_expr(arg, scope, ctx)?);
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
                    Err(self.err(
                        format!("{}: `{}` is a pure query — use it in a condition or interpolation, not as a statement", ctx, name),
                        e.syntax().text_range().into(),
                    ))
                } else {
                    Err(self.err(
                        format!("{}: unknown effect `{}` (effects: log, sendMessage, setBlock, breakBlock, giveItem, playSound)", ctx, name),
                        e.syntax().text_range().into(),
                    ))
                }
            }
            ast::Expr::Paren(p) => {
                let p_span = p.syntax().text_range();
                let inner = p.expr().ok_or_else(|| self.err(format!("{}: empty parentheses", ctx), p_span.into()))?;
                                self.lower_stmt(&inner, scope, ctx)
            }
            _ => Err(self.err(
                format!("{}: expected an effect call like (sendMessage player \"hi\"); handler lists run effects in order", ctx),
                e.syntax().text_range().into(),
            )),
        }
    }

    // ---------- pure expressions ----------

    fn lower_expr(&mut self, e: &ast::Expr, scope: &BTreeSet<String>, ctx: &str) -> Result<Expr, String> {
        match e {
            ast::Expr::Literal(l) => match l.kind() {
                ast::LiteralKind::Integer(i) => {
                    let v = i.value().map_err(|err| self.err(format!("invalid integer: {}", err), i.syntax().text_range().into()))?;
                    Ok(Expr::Int(i32::try_from(v).map_err(|_| {
                        self.err(format!("{} does not fit a JVM int (v0.1 ints are 32-bit)", v), i.syntax().text_range().into())
                    })?))
                }
                ast::LiteralKind::Float(f) => {
                    let v = f.value().map_err(|err| self.err(format!("invalid float: {}", err), f.syntax().text_range().into()))?;
                    let narrow = v as f32;
                    if !v.is_finite() || !narrow.is_finite() {
                        return Err(self.err(format!("{} does not fit a JVM float", v), f.syntax().text_range().into()));
                    }
                    Ok(Expr::Float(narrow))
                }
                _ => Err(self.err("only integer and float literals are supported here", l.syntax().text_range().into())),
            },
            ast::Expr::Str(s) => {
                let mut parts = Vec::new();
                for part in s.normalized_parts() {
                    match part {
                        InterpolPart::Literal(t) => parts.push(SPart::Lit(t)),
                        InterpolPart::Interpolation(ip) => {
                            let inner = ip
                                .expr()
                                .ok_or_else(|| self.err("empty interpolation", ip.syntax().text_range().into()))?;
                            parts.push(SPart::Interp(self.lower_expr(&inner, scope, ctx)?));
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
                    "null" => Err(self.err("`null` has no JVM mapping in v0.1", id.syntax().text_range().into())),
                    _ => {
                        if scope.contains(&name) {
                            Ok(Expr::Var(name))
                        } else if EFFECTS.iter().any(|(n, _)| *n == name) {
                            Err(self.err(format!("`{}` is an effect, not a value", name), id.syntax().text_range().into()))
                        } else if QUERIES.iter().any(|(n, _)| *n == name) {
                            Err(self.err(format!("query `{}` needs arguments, e.g. ({} world)", name, name), id.syntax().text_range().into()))
                        } else {
                            Err(self.err(
                                format!("unbound variable `{}` (in scope: {})", name, scope.iter().cloned().collect::<Vec<_>>().join(", ")),
                                id.syntax().text_range().into(),
                            ))
                        }
                    }
                }
            }
           ast::Expr::Paren(p) => {
               let inner = p
                   .expr()
                   .ok_or_else(|| self.err("empty parentheses", p.syntax().text_range().into()))?;
               self.lower_expr(&inner, scope, ctx)
           }
            ast::Expr::BinOp(b) => {
                let op = b.operator().ok_or_else(|| self.err("missing operator", b.syntax().text_range().into()))?;
                let lhs_e = b.lhs().ok_or_else(|| self.err("missing lhs", b.syntax().text_range().into()))?;
                let rhs_e = b.rhs().ok_or_else(|| self.err("missing rhs", b.syntax().text_range().into()))?;
                let lhs = self.lower_expr(&lhs_e, scope, ctx)?;
                let rhs = self.lower_expr(&rhs_e, scope, ctx)?;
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
                    Concat => return Err(self.err("`++` is not supported in v0.1", b.syntax().text_range().into())),
                    Update => return Err(self.err("`//` is not supported in v0.1", b.syntax().text_range().into())),
                })
            }
            ast::Expr::UnaryOp(u) => {
                let op = u.operator().ok_or_else(|| self.err("missing operator", u.syntax().text_range().into()))?;
                let operand = u
                    .expr()
                    .ok_or_else(|| self.err("missing operand", u.syntax().text_range().into()))?;
                let inner = self.lower_expr(&operand, scope, ctx)?;
                Ok(match op {
                    ast::UnaryOpKind::Invert => Expr::Unary("!", Box::new(inner)),
                    ast::UnaryOpKind::Negate => Expr::Unary("-", Box::new(inner)),
                })
            }
            ast::Expr::IfElse(ie) => {
                let c_e = ie
                    .condition()
                    .ok_or_else(|| self.err("if without condition", ie.syntax().text_range().into()))?;
                let t_e = ie
                    .body()
                    .ok_or_else(|| self.err("if without then-branch", ie.syntax().text_range().into()))?;
                let f_e = ie
                    .else_body()
                    .ok_or_else(|| self.err("if without else-branch", ie.syntax().text_range().into()))?;
                let c = self.lower_expr(&c_e, scope, ctx)?;
                let t = self.lower_expr(&t_e, scope, ctx)?;
                let f = self.lower_expr(&f_e, scope, ctx)?;
                Ok(Expr::If(Box::new(c), Box::new(t), Box::new(f)))
            }
            ast::Expr::Apply(_) => {
                let (head, args) = flatten(e);
                let name = head_name(&head).ok_or_else(|| {
                    self.err("only builtin queries can be called in value position", e.syntax().text_range().into())
                })?;
                if let Some(&(_, arity)) = QUERIES.iter().find(|(n, _)| *n == name) {
                    if args.len() != arity {
                        return Err(self.err(
                            format!("query `{}` takes {} argument(s), got {}", name, arity, args.len()),
                            e.syntax().text_range().into(),
                        ));
                    }
                    let mut a = Vec::new();
                    for arg in &args {
                        a.push(self.lower_expr(arg, scope, ctx)?);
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
                    Err(self.err(
                        format!("`{}` is a side effect — put it in the handler's effect list, not in a value", name),
                        e.syntax().text_range().into(),
                    ))
                } else {
                    Err(self.err(
                        format!("unknown function `{}` (queries: isClient, isSneaking, heldItem, getBlock)", name),
                        e.syntax().text_range().into(),
                    ))
                }
            }
            ast::Expr::List(_) => Err(self.err(
                "lists are effect sequences (handler bodies) or recipe ingredients, not values",
                e.syntax().text_range().into(),
            )),
            ast::Expr::AttrSet(_) => Err(self.err(
                "attribute sets describe mod content at the top level, not runtime values",
                e.syntax().text_range().into(),
            )),
            ast::Expr::LetIn(_) => Err(self.err(
                "`let ... in` is only allowed wrapping a handler body in v0.1",
                e.syntax().text_range().into(),
            )),
            ast::Expr::Lambda(_) => Err(self.err("lambdas are only allowed as event handlers", e.syntax().text_range().into())),
            ast::Expr::Select(_) | ast::Expr::HasAttr(_) => Err(self.err(
                "attribute selection (`.` / `?`) is not supported in v0.1",
                e.syntax().text_range().into(),
            )),
            ast::Expr::With(_) => Err(self.err("`with` is not supported (it hides effect scope)", e.syntax().text_range().into())),
            ast::Expr::Assert(_) => Err(self.err("`assert` is not supported in v0.1", e.syntax().text_range().into())),
            ast::Expr::LegacyLet(_) => Err(self.err("legacy `let {{ }}` is not supported", e.syntax().text_range().into())),
            ast::Expr::Path(_) => Err(self.err("path literals are not supported", e.syntax().text_range().into())),
            ast::Expr::Root(_) | ast::Expr::Error(_) => Err(self.err("unexpected syntax", e.syntax().text_range().into())),
        }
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
