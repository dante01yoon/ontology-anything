//! Integers past 2^53 (X, Discord and other Snowflake-style ids have 17 to 19 digits) keep
//! every digit on every input path and in every output format, so two neighbouring ids never
//! become one entity. A value no integer or number can hold is held with its reason, never
//! replaced by the nearest one. Offline, no API key.

use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

const FIRST_ID: u64 = 1_212_345_678_901_234_561;

const USERS_SCHEMA: &str = "entity_types:
  - name: User
    key: [user_id]
    properties:
      user_id: { type: integer, required: true }
      name: { type: string }
";

/// The output of a run in `dir` that did not fail (3 is a partial result).
fn run(dir: &Path, args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_ontology-anything"))
        .current_dir(dir)
        .env_remove("OPENROUTER_API_KEY")
        .env_remove("ONTOLOGY_CONFIG")
        .env_remove("ONTOLOGY_DEFAULT_STRATEGY")
        .env_remove("RUST_LOG")
        .arg("extract")
        .args(args)
        .arg("--offline")
        .output()
        .expect("binary runs");
    assert!(
        matches!(out.status.code(), Some(0 | 3)),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("UTF-8 output")
}

/// Writes `file` (and `schema`) in a new folder and reads it.
fn extract(file: &str, body: &str, schema: Option<&str>) -> Value {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(file), body).unwrap();
    let mut args = vec![file];
    if let Some(schema) = schema {
        std::fs::write(dir.path().join("schema.yaml"), schema).unwrap();
        args.extend(["--schema", "schema.yaml"]);
    }
    serde_json::from_str(&run(dir.path(), &args)).expect("stdout is JSON")
}

fn list<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v[key].as_array().map_or(&[], Vec::as_slice)
}

/// `(user_id, name)` of every entity, the id as the output writes it.
fn users(v: &Value) -> Vec<(String, String)> {
    list(v, "entities")
        .iter()
        .map(|e| {
            let p = &e["properties"];
            (
                p["user_id"].to_string(),
                p["name"].as_str().unwrap_or_default().to_string(),
            )
        })
        .collect()
}

fn props<'a>(v: &'a Value, name: &str) -> &'a Value {
    list(v, "entities")
        .iter()
        .find(|e| e["properties"]["name"] == name)
        .map(|e| &e["properties"])
        .unwrap_or_else(|| panic!("no entity {name}: {v}"))
}

/// The `detail` of the held value of `prop` on `name`.
fn held<'a>(v: &'a Value, name: &str, prop: &str) -> &'a Value {
    list(v, "held")
        .iter()
        .find(|h| h["name"] == name && h["detail"]["property"] == prop)
        .map(|h| &h["detail"])
        .unwrap_or_else(|| panic!("{name}.{prop} not held: {}", v["held"]))
}

fn warned(v: &Value, line: &str) -> bool {
    list(&v["meta"], "warnings").iter().any(|w| w == line)
}

#[test]
fn snowflake_keys_keep_every_row() {
    let want: Vec<(String, String)> = (0..1000)
        .map(|i| ((FIRST_ID + i).to_string(), format!("Member {i:04}")))
        .collect();
    let mut csv = String::from("user_id,name\n");
    for (id, name) in &want {
        csv.push_str(&format!("{id},{name}\n"));
    }
    let v = extract("users.csv", &csv, Some(USERS_SCHEMA));
    let mut got = users(&v);
    got.sort();
    assert_eq!(got.len(), 1000);
    assert_eq!(got, want);
    assert_eq!(list(&v, "held").len(), 0);
}

const ORDER_SCHEMA: &str = "entity_types:
  - name: Order
    key: [name]
    properties:
      name: { type: string, required: true }
      big: { type: integer }
      amount: { type: number }
";

#[test]
fn values_no_integer_can_hold_are_held() {
    let csv = "name,big,amount
max_i64,9223372036854775807,1
past_i64,9223372036854775808,2
max_u64,18446744073709551615,9007199254740993
past_u64,18446744073709551616,0.10
below_i64,-9223372036854775809,5.10
min_i64,-9223372036854775808,3
long,12345678901234567890123,1234567890123456.78
cents,123456789012345678.99,6.022e23
zeros,9007199254740993.0,1e40
grouped,\"1,212,345,678,901,234,561\",1.5M
huge,7,1e400
scaled,8,1e308M
";
    let rows: Vec<Vec<String>> = csv
        .lines()
        .skip(1)
        .map(|l| {
            let (name, rest) = l.split_once(',').unwrap();
            let (big, amount) = rest.rsplit_once(',').unwrap();
            vec![name.into(), big.trim_matches('"').into(), amount.into()]
        })
        .collect();
    // JSON writes the plain numbers as numbers, not as text.
    let json = format!(
        "[{}]",
        rows.iter()
            .map(|r| {
                let lit = |t: &str| {
                    let plain = !t.contains(',') && !t.ends_with('M');
                    if plain {
                        t.to_string()
                    } else {
                        format!("\"{t}\"")
                    }
                };
                format!(
                    "{{\"name\":\"{}\",\"big\":{},\"amount\":{}}}",
                    r[0],
                    lit(&r[1]),
                    lit(&r[2])
                )
            })
            .collect::<Vec<_>>()
            .join(",\n")
    );
    let yaml: String = rows
        .iter()
        .map(|r| format!("- name: {}\n  big: {}\n  amount: {}\n", r[0], r[1], r[2]))
        .collect();
    let nested = format!("{{\"shop\": {{\"orders\": {json}}}}}");
    let xml: String = rows
        .iter()
        .map(|r| {
            format!(
                "<order id=\"{0}\"><name>{0}</name><big>{1}</big><amount>{2}</amount></order>",
                r[0], r[1], r[2]
            )
        })
        .collect();
    let xml = format!("<shop>{xml}</shop>");
    for (file, body) in [
        ("nested.json", nested.as_str()),
        ("nested.xml", &xml),
        ("orders.csv", csv),
        ("orders.json", &json),
        ("orders.yaml", &yaml),
    ] {
        let v = extract(file, body, Some(ORDER_SCHEMA));
        for (name, want) in [
            ("max_i64", "9223372036854775807"),
            ("past_i64", "9223372036854775808"),
            ("max_u64", "18446744073709551615"),
            ("min_i64", "-9223372036854775808"),
            ("zeros", "9007199254740993"),
            ("grouped", "1212345678901234561"),
        ] {
            assert_eq!(props(&v, name)["big"].to_string(), want, "{file} {name}");
        }
        for (name, why) in [
            ("past_u64", "out_of_range"),
            ("below_i64", "out_of_range"),
            ("long", "out_of_range"),
            ("cents", "not_integer"),
        ] {
            assert!(props(&v, name).get("big").is_none(), "{file} {name}");
            assert_eq!(held(&v, name, "big")["why"], why, "{file} {name}");
        }
        for name in ["huge", "scaled"] {
            assert!(props(&v, name).get("amount").is_none(), "{file} {name}");
            assert_eq!(held(&v, name, "amount")["why"], "out_of_range", "{file}");
        }
        assert_eq!(
            props(&v, "max_u64")["amount"].to_string(),
            "9007199254740993"
        );
        assert_eq!(
            props(&v, "cents")["amount"].as_f64(),
            Some(6.022e23),
            "{file}"
        );
        assert_eq!(props(&v, "zeros")["amount"].as_f64(), Some(1e40), "{file}");
        assert_eq!(
            props(&v, "grouped")["amount"].as_f64(),
            Some(1_500_000.0),
            "{file}"
        );
        assert_eq!(
            props(&v, "long")["amount"].as_f64(),
            Some(1_234_567_890_123_456.8)
        );
        for line in [
            "Order.big: 3 value(s) not read as integer (out_of_range)",
            "Order.big: 1 value(s) not read as integer (not_integer)",
            "Order.amount: 2 value(s) not read as number (out_of_range)",
        ] {
            assert!(warned(&v, line), "{file} {line}: {}", v["meta"]["warnings"]);
        }
        let rounded: Vec<&Value> = list(&v["meta"], "warnings")
            .iter()
            .filter(|w| {
                w.as_str()
                    .unwrap()
                    .contains("rounded to the nearest number")
            })
            .collect();
        assert_eq!(rounded.len(), 1, "{file}: {}", v["meta"]["warnings"]);
        assert!(rounded[0].as_str().unwrap().contains(": 1 "), "{rounded:?}");
    }
}

/// Values a multiplier, a unit letter or a decimal comma once changed.
#[test]
fn multipliers_follow_the_column_and_a_spaced_b_is_held() {
    let schema = "entity_types:
  - name: Row
    key: [name]
    properties:
      name: { type: string, required: true }
      amount: { type: number }
      weight: { type: number, unit: kg }
";
    let csv = "name,amount,weight
half,\"2,5\",\"2,5 kg\"
plain,\"1,234\",\"1,234 kg\"
million,\"1,234M\",3 kg
grouped,\"1.234,5\",4 kg
";
    let v = extract("rows.csv", csv, Some(schema));
    for (name, amount, weight) in [
        ("half", 2.5, 2.5),
        ("plain", 1.234, 1.234),
        ("million", 1_234_000.0, 3.0),
        ("grouped", 1234.5, 4.0),
    ] {
        let p = props(&v, name);
        assert_eq!(p["amount"].as_f64(), Some(amount), "{name}");
        assert_eq!(p["weight"].as_f64(), Some(weight), "{name}");
    }
    let v = extract(
        "rows.csv",
        "name,amount\nglued,4B\nspaced,4 B\n",
        Some(schema),
    );
    for name in ["glued", "spaced"] {
        assert!(props(&v, name).get("amount").is_none(), "{name}");
        assert_eq!(held(&v, name, "amount")["why"], "not_a_number", "{name}");
    }
}

/// Two long numbers of one record each keep their own digits, whatever order their keys
/// sort in, and a text no JSON number holds stays text without a schema.
#[test]
fn long_numbers_of_one_record_are_not_mixed_up() {
    let body = "[{\"name\": \"x\", \"b\": 1212345678901234561.0, \"a\": 1212345678901234562.0, \"c\": 1.5},
{\"name\": \"y\", \"b\": 12345678901234567890123, \"a\": 12345678901234567890124, \"c\": 1e400}]";
    for file in ["rows.json", "rows.yaml"] {
        let v = extract(file, body, None);
        let (x, y) = (props(&v, "x"), props(&v, "y"));
        // One value past every number keeps its whole column as written.
        assert_eq!(x["b"], "1212345678901234561", "{file}");
        assert_eq!(x["a"], "1212345678901234562", "{file}");
        assert_eq!(y["b"], "12345678901234567890123", "{file}");
        assert_eq!(y["a"], "12345678901234567890124", "{file}");
        assert_eq!(y["c"], "1e400", "{file}");
    }
}

#[test]
fn tables_without_a_schema_keep_and_join_long_ids() {
    let ids: Vec<u64> = (FIRST_ID..FIRST_ID + 4).collect();
    let names = ["Mina Seo", "Theo Park", "Ivo Lind", "Ada Moss"];
    let mut users_csv = String::from("user_id,name\n");
    for (id, name) in ids.iter().zip(names) {
        users_csv.push_str(&format!("{id},{name}\n"));
    }
    let v = extract("users.csv", &users_csv, None);
    let mut got = users(&v);
    got.sort();
    let want: Vec<(String, String)> = ids
        .iter()
        .zip(names)
        .map(|(id, n)| (id.to_string(), n.to_string()))
        .collect();
    assert_eq!(got, want);

    let posts = [
        ("First light", 2),
        ("Second wind", 0),
        ("Third rail", 3),
        ("Fourth wall", 1),
        ("Fifth gear", 0),
    ];
    // Ids past u64 stay the source's text; both kinds join.
    for prefix in ["", "99999"] {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("data");
        std::fs::create_dir(&folder).unwrap();
        let mut users_csv = String::from("user_id,name\n");
        for (id, name) in ids.iter().zip(names) {
            users_csv.push_str(&format!("{prefix}{id},{name}\n"));
        }
        let mut posts_csv = String::from("post_id,user_id,title\n");
        for (n, (title, user)) in posts.iter().enumerate() {
            posts_csv.push_str(&format!("{},{prefix}{},{title}\n", n + 1, ids[*user]));
        }
        std::fs::write(folder.join("users.csv"), users_csv).unwrap();
        std::fs::write(folder.join("posts.csv"), posts_csv).unwrap();
        let v: Value = serde_json::from_str(&run(dir.path(), &["data", "--merge"])).unwrap();
        let label = |id: &Value| {
            let p = &list(&v, "entities")
                .iter()
                .find(|e| e["id"] == *id)
                .unwrap()["properties"];
            p["name"].as_str().unwrap().to_string()
        };
        let got: BTreeSet<(String, String)> = list(&v, "relations")
            .iter()
            .filter(|r| r["type"] == "HAS_USER")
            .map(|r| (label(&r["source_id"]), label(&r["target_id"])))
            .collect();
        let want: BTreeSet<(String, String)> = posts
            .iter()
            .map(|(t, u)| (t.to_string(), names[*u].to_string()))
            .collect();
        assert_eq!(got, want, "{prefix}");
        let written = &props(&v, "Theo Park")["user_id"];
        let digits = format!("{prefix}{}", ids[1]);
        if prefix.is_empty() {
            assert_eq!(written.to_string(), digits);
        } else {
            assert_eq!(*written, Value::from(digits));
        }
    }
}

#[test]
fn comparisons_tell_neighbouring_integers_apart() {
    let schema = "entity_types:
  - name: Row
    key: [name]
    properties:
      name: { type: string, required: true }
      n: { type: integer, maximum: 9007199254740992 }
";
    let csv = "name,n\nat,9007199254740992\nabove,9007199254740993\n";
    let v = extract("rows.csv", csv, Some(schema));
    assert_eq!(props(&v, "at")["n"].to_string(), "9007199254740992");
    assert!(props(&v, "above").get("n").is_none());
    assert_eq!(held(&v, "above", "n")["rule"], "range");

    let schema = "entity_types:
  - name: Row
    key: [name]
    properties:
      name: { type: string, required: true }
      ref: { type: integer }
";
    let merged = |a: &str, b: &str| -> Value {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("data");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("a.csv"), format!("name,ref\nPen,{a}\n")).unwrap();
        std::fs::write(folder.join("b.csv"), format!("name,ref\nPen,{b}\n")).unwrap();
        std::fs::write(dir.path().join("schema.yaml"), schema).unwrap();
        let args = ["data", "--merge", "--schema", "schema.yaml"];
        serde_json::from_str(&run(dir.path(), &args)).unwrap()
    };
    let v = merged("1212345678901234561", "1212345678901234562");
    let h = &list(&v, "held")[0];
    assert_eq!(h["reason"], "conflict", "{h}");
    assert_eq!(h["detail"]["kept"].to_string(), "1212345678901234561");
    assert_eq!(h["detail"]["dropped"].to_string(), "1212345678901234562");
    // The same integer, written two ways, is no conflict.
    let v = merged("1212345678901234561", "1212345678901234561.0");
    assert_eq!(list(&v, "held").len(), 0, "{}", v["held"]);
}

/// Every text format a record list is read from, holding `(id, name)` rows. A new input
/// path belongs in this list.
fn inputs(rows: &[(String, &str)]) -> Vec<(&'static str, String)> {
    let each = |f: &dyn Fn(&str, &str) -> String, sep: &str| {
        let v: Vec<String> = rows.iter().map(|(id, n)| f(id, n)).collect();
        v.join(sep)
    };
    let object = |id: &str, n: &str| format!("{{\"user_id\": {id}, \"name\": \"{n}\"}}");
    vec![
        (
            "users.csv",
            format!("user_id,name\n{}\n", each(&|i, n| format!("{i},{n}"), "\n")),
        ),
        ("users.json", format!("[{}]", each(&object, ", "))),
        ("users.jsonl", format!("{}\n", each(&object, "\n"))),
        (
            "nested.json",
            format!("{{\"export\": {{\"users\": [{}]}}}}", each(&object, ", ")),
        ),
        (
            "users.yaml",
            format!(
                "users:\n{}\n",
                each(&|i, n| format!("  - user_id: {i}\n    name: {n}"), "\n")
            ),
        ),
        (
            "users.xml",
            format!(
                "<users>{}</users>",
                each(
                    &|i, n| format!("<user><user_id>{i}</user_id><name>{n}</name></user>"),
                    ""
                )
            ),
        ),
        (
            "users.md",
            format!(
                "| user_id | name |\n|---|---|\n{}\n",
                each(&|i, n| format!("| {i} | {n} |"), "\n")
            ),
        ),
    ]
}

/// Every output format, and whether it writes properties. A diagram writes names only, so
/// there the id has to be the name.
const FORMATS: &[(&str, bool)] = &[
    ("property_graph", true),
    ("json_ld", true),
    ("auto_ontology_mcp", true),
    ("turtle", true),
    ("neo4j_csv", true),
    ("graphml", true),
    ("mermaid", false),
];

#[test]
fn every_input_and_format_writes_the_same_digits() {
    let all: BTreeSet<&str> = ontology_engine::schema::OutputFormat::ALL
        .iter()
        .map(|f| f.as_str())
        .collect();
    let listed: BTreeSet<&str> = FORMATS.iter().map(|(f, _)| *f).collect();
    assert_eq!(listed, all, "a new output format belongs in FORMATS");

    let ids: Vec<String> = (0..3).map(|i| (FIRST_ID + i).to_string()).collect();
    let rows: Vec<(String, &str)> = ids
        .iter()
        .cloned()
        .zip(["Mina Seo", "Theo Park", "Ivo Lind"])
        .collect();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("schema.yaml"), USERS_SCHEMA).unwrap();
    let id_only = "entity_types:
  - name: User
    key: [user_id]
    properties:
      user_id: { type: integer, required: true }
";
    std::fs::write(dir.path().join("id_only.yaml"), id_only).unwrap();
    for (file, body) in inputs(&rows) {
        std::fs::write(dir.path().join(file), &body).unwrap();
        for schema in [Some("schema.yaml"), None] {
            let mut args = vec![file];
            args.extend(schema.iter().flat_map(|s| ["--schema", *s]));
            let v: Value = serde_json::from_str(&run(dir.path(), &args)).unwrap();
            for (id, name) in &rows {
                assert_eq!(
                    props(&v, name)["user_id"].to_string(),
                    *id,
                    "{file} {schema:?}"
                );
            }
        }
        for (format, has_properties) in FORMATS {
            let mut args = vec![file, "--format", format, "--no-location", "--schema"];
            args.push("schema.yaml");
            if !has_properties {
                // Records without a name are called by their key.
                let nameless: String = inputs(&rows)
                    .into_iter()
                    .find(|(f, _)| *f == file)
                    .map(|(_, b)| b.replace("name", "note"))
                    .unwrap();
                std::fs::write(dir.path().join(file), nameless).unwrap();
                *args.last_mut().unwrap() = "id_only.yaml";
            }
            let out = run(dir.path(), &args);
            // Quotes of the source hold the digits whatever was read, so they do not count.
            let out: String = out
                .lines()
                .filter(|l| !l.contains("evidence") || l.starts_with('{'))
                .collect::<Vec<_>>()
                .join("\n");
            for id in &ids {
                let written = match *format {
                    "property_graph" => out.contains(&format!("\"user_id\":{id}")),
                    "turtle" => out.contains(&format!("oa:user_id \"{id}\"^^xsd:integer")),
                    "graphml" => out.contains(&format!(">{id}</data>")),
                    "mermaid" => out.contains(&format!("{id}<br/>")),
                    _ => out.contains(id),
                };
                assert!(written, "{file} {format} {id}: {out}");
            }
            let rounded = "1212345678901234688";
            assert!(!out.contains(rounded), "{file} {format}");
            assert!(
                !out.contains("e+18") && !out.contains("e18"),
                "{file} {format}"
            );
        }
    }
}
