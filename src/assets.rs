//! IR -> fabric.mod.json + asset/datapack JSON. All maps are BTreeMaps: byte-stable output.

use crate::emit::jq;
use crate::lower::{Mod, Recipe};
use std::collections::BTreeMap;

pub fn files(m: &Mod, java_src: &str) -> BTreeMap<String, String> {
    let mut f = BTreeMap::new();
    let ns = &m.id;
    f.insert(
        format!("src/main/java/{}/{}.java", m.package.replace('.', "/"), m.class),
        java_src.to_string(),
    );
    f.insert("src/main/resources/fabric.mod.json".into(), mod_json(m));

    let mut lang: BTreeMap<String, String> = BTreeMap::new();
    for (name, b) in &m.blocks {
        f.insert(
            format!("src/main/resources/assets/{ns}/blockstates/{name}.json"),
            format!("{{\n  \"variants\": {{ \"\": {{ \"model\": \"{ns}:block/{name}\" }} }}\n}}\n"),
        );
        f.insert(
            format!("src/main/resources/assets/{ns}/models/block/{name}.json"),
            format!(
                "{{\n  \"parent\": \"minecraft:block/cube_all\",\n  \"textures\": {{ \"all\": {} }}\n}}\n",
                jq(&b.texture)
            ),
        );
        lang.insert(format!("block.{ns}.{name}"), b.display.clone());
        if b.item {
            f.insert(
                format!("src/main/resources/assets/{ns}/models/item/{name}.json"),
                format!("{{\n  \"parent\": \"{ns}:block/{name}\"\n}}\n"),
            );
            f.insert(
                format!("src/main/resources/data/{ns}/loot_table/blocks/{name}.json"),
                loot(ns, name),
            );
        }
    }
    for (name, it) in &m.items {
        f.insert(
            format!("src/main/resources/assets/{ns}/models/item/{name}.json"),
            format!(
                "{{\n  \"parent\": \"minecraft:item/generated\",\n  \"textures\": {{ \"layer0\": {} }}\n}}\n",
                jq(&it.texture)
            ),
        );
        lang.insert(format!("item.{ns}.{name}"), it.display.clone());
    }
    for (name, r) in &m.recipes {
        f.insert(
            format!("src/main/resources/data/{ns}/recipe/{name}.json"),
            recipe_json(r),
        );
    }
    let entries: Vec<String> = lang
        .iter()
        .map(|(k, v)| format!("  {}: {}", jq(k), jq(v)))
        .collect();
    f.insert(
        format!("src/main/resources/assets/{ns}/lang/en_us.json"),
        format!("{{\n{}\n}}\n", entries.join(",\n")),
    );
    f
}

fn mod_json(m: &Mod) -> String {
    format!(
        concat!(
            "{{\n",
            "  \"schemaVersion\": 1,\n",
            "  \"id\": {},\n",
            "  \"version\": {},\n",
            "  \"name\": {},\n",
            "  \"description\": {},\n",
            "  \"license\": {},\n",
            "  \"environment\": \"*\",\n",
            "  \"entrypoints\": {{ \"main\": [\"{}.{}\"] }},\n",
            "  \"depends\": {{\n",
            "    \"fabricloader\": \">=0.16.0\",\n",
            "    \"minecraft\": \"~1.21.1\",\n",
            "    \"java\": \">=21\",\n",
            "    \"fabric-api\": \"*\"\n",
            "  }}\n",
            "}}\n"
        ),
        jq(&m.id),
        jq(&m.version),
        jq(&m.name),
        jq(&m.description),
        jq(&m.license),
        m.package,
        m.class
    )
}

fn loot(ns: &str, name: &str) -> String {
    format!(
        concat!(
            "{{\n",
            "  \"type\": \"minecraft:block\",\n",
            "  \"pools\": [\n",
            "    {{\n",
            "      \"rolls\": 1,\n",
            "      \"entries\": [{{ \"type\": \"minecraft:item\", \"name\": \"{ns}:{name}\" }}],\n",
            "      \"conditions\": [{{ \"condition\": \"minecraft:survives_explosion\" }}]\n",
            "    }}\n",
            "  ]\n",
            "}}\n"
        ),
        ns = ns,
        name = name
    )
}

fn recipe_json(r: &Recipe) -> String {
    let ingredients = r
        .ingredients
        .iter()
        .map(|i| jq(i))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        concat!(
            "{{\n",
            "  \"type\": \"minecraft:crafting_shapeless\",\n",
            "  \"category\": \"misc\",\n",
            "  \"ingredients\": [{}],\n",
            "  \"result\": {{ \"id\": {}, \"count\": {} }}\n",
            "}}\n"
        ),
        ingredients,
        jq(&r.result_id),
        r.result_count
    )
}
