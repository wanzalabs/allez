//! Decodes every valid example in protocol/examples/v0 with the generated Rust
//! types, re-encodes it, and checks the JSON is unchanged.
use allez_protocol::{check_result, roundtrip_definition, ClientMessage, Envelope, ErrorPayload, ServerMessage};
use serde_json::Value;
use std::path::PathBuf;

fn examples_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../protocol/examples/v0")
}

fn roundtrip(example: &Value) -> Result<(), String> {
    if let Some(name) = example.get("def").and_then(Value::as_str) {
        let input = example["value"].clone();
        let output = roundtrip_definition(name, input.clone()).map_err(|e| e.to_string())?;
        return same(&input, &output);
    }
    let env_in = example["envelope"].clone();
    let env: Envelope = serde_json::from_value(env_in.clone()).map_err(|e| format!("envelope: {e}"))?;
    same(&env_in, &serde_json::to_value(&env).unwrap())?;

    let t = env.t.as_str();
    let d = Value::Object(env.d.clone());
    match t {
        "error" => {
            let p: ErrorPayload = serde_json::from_value(d.clone()).map_err(|e| e.to_string())?;
            same(&d, &serde_json::to_value(p).unwrap())
        }
        "ok" | "pong" => {
            let req = example["reply_to_t"].as_str().ok_or("reply_to_t missing")?;
            check_result(req, d).map_err(|e| e.to_string())
        }
        _ => {
            let out = match ServerMessage::decode(t, d.clone()) {
                Ok(m) => {
                    assert_eq!(m.message_type(), t);
                    m.payload().unwrap()
                }
                Err(_) => {
                    let m = ClientMessage::decode(t, d.clone()).map_err(|e| e.to_string())?;
                    assert_eq!(m.message_type(), t);
                    m.payload().unwrap()
                }
            };
            same(&d, &out)
        }
    }
}

fn same(a: &Value, b: &Value) -> Result<(), String> {
    if numbers_equal(a, b) { Ok(()) } else { Err(format!("changed\n    in : {a}\n    out: {b}")) }
}

/// JSON equality where 24 == 24.0.
fn numbers_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| numbers_equal(p, q)),
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| numbers_equal(v, w)))
        }
        _ => a == b,
    }
}

#[test]
fn all_examples_roundtrip() {
    let mut files: Vec<_> = std::fs::read_dir(examples_dir()).unwrap().map(|e| e.unwrap().path()).collect();
    files.sort();
    let (mut checked, mut failures) = (0, Vec::new());
    for path in files.iter().filter(|p| p.extension().is_some_and(|e| e == "json")) {
        let examples: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        for ex in examples.iter().filter(|e| e.get("expect").and_then(Value::as_str) != Some("invalid")) {
            checked += 1;
            if let Err(e) = roundtrip(ex) {
                failures.push(format!("{} ({}): {e}", path.file_name().unwrap().to_string_lossy(), ex["name"]));
            }
        }
    }
    assert!(failures.is_empty(), "{} failures:\n  - {}", failures.len(), failures.join("\n  - "));
    println!("OK: {checked} examples round-trip through the generated Rust types");
}
