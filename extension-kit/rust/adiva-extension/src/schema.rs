//! The messages as a JSON schema, made from their types: what ADiva publishes
//! as `adiva-protocol.schema.json`.

use schemars::generate::SchemaSettings;
use schemars::{Schema, SchemaGenerator};
use serde_json::{Map, Value, json};

use crate::messages::{
    Cancel, CloseStream, Event, Frame, Id, OpenStream, Shutdown, StreamCredit, Tell, call_schemas,
    question_schemas,
};

/// The file it is published as, in the extension kit.
pub const FILE: &str = "schema/adiva-protocol.schema.json";

/// A schema that every message of the protocol matches, in either direction.
/// `$defs` names the directions: `from_adiva`, `from_program`.
pub fn schema() -> String {
    let mut types = SchemaSettings::draft2020_12().into_generator();
    let id = Value::from(types.subschema_for::<Id>());
    let notice = |method: &str, params: Value| {
        json!({
            "title": method,
            "type": "object",
            "required": ["jsonrpc", "method", "params"],
            "properties": {
                "jsonrpc": {"const": "2.0"},
                "method": {"const": method},
                "params": params,
            },
        })
    };
    // What a side asks, and what the other one answers.
    let asked = |calls: Vec<(&'static str, Schema, Schema)>| {
        let (mut requests, mut answers) = (Vec::new(), Vec::new());
        for (method, params, answer) in calls {
            let mut request = notice(method, params.into());
            request["required"] = json!(["jsonrpc", "id", "method", "params"]);
            request["properties"]["id"] = id.clone();
            requests.push(request);
            answers.push(json!({
                "title": format!("The answer to {method}"),
                "type": "object",
                "required": ["jsonrpc", "id", "result"],
                "properties": {
                    "jsonrpc": {"const": "2.0"}, "id": id, "result": Value::from(answer),
                },
            }));
        }
        answers.push(json!({
            "title": "The answer that says why it was not done",
            "type": "object",
            "required": ["jsonrpc", "id", "error"],
            "properties": {
                "jsonrpc": {"const": "2.0"},
                "id": id,
                "error": {
                    "type": "object",
                    "required": ["code", "message"],
                    "properties": {"code": {"type": "integer"}, "message": {"type": "string"}},
                },
            },
        }));
        (requests, answers)
    };
    let (mut from_adiva, answers) = asked(call_schemas(&mut types));
    let (mut from_program, answers_of_adiva) = asked(question_schemas(&mut types));
    let told = |messages: Vec<(&'static str, Schema)>| {
        messages.into_iter().map(|(method, params)| notice(method, params.into()))
    };
    from_adiva.extend(told(Event::schemas(&mut types)));
    let shutdown = types.subschema_for::<Shutdown>();
    from_adiva.extend(told(both(&mut types)));
    from_adiva.push(notice(Shutdown::METHOD, shutdown.into()));
    from_adiva.extend(answers_of_adiva);
    from_program.extend(told(Tell::schemas(&mut types)));
    let frame = types.subschema_for::<Frame>();
    from_program.push(notice(Frame::METHOD, frame.into()));
    from_program.extend(told(both(&mut types)));
    from_program.extend(answers);

    let mut defs: Map<String, Value> = types.take_definitions(true);
    defs.insert("from_adiva".into(), json!({"anyOf": from_adiva}));
    defs.insert("from_program".into(), json!({"anyOf": from_program}));
    let mut schema = json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "The protocol between ADiva and the program of an extension",
        "description": "One message, the JSON text of a packet without the header `Stream`. \
                        Version 1, a preview.",
        "anyOf": [{"$ref": "#/$defs/from_adiva"}, {"$ref": "#/$defs/from_program"}],
        "$defs": defs,
    });
    plain(&mut schema);
    format!("{schema:#}\n")
}

/// The messages that both sides send.
fn both(types: &mut SchemaGenerator) -> Vec<(&'static str, Schema)> {
    vec![
        (Cancel::METHOD, types.subschema_for::<Cancel>()),
        (OpenStream::METHOD, types.subschema_for::<OpenStream>()),
        (StreamCredit::METHOD, types.subschema_for::<StreamCredit>()),
        (CloseStream::METHOD, types.subschema_for::<CloseStream>()),
    ]
}

/// Takes the links of Rust's documentation out of the descriptions.
fn plain(schema: &mut Value) {
    match schema {
        Value::Object(map) => {
            for (key, value) in map {
                match value {
                    Value::String(text) if key == "description" => *text = without_links(text),
                    value => plain(value),
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(plain),
        _ => {}
    }
}

/// ``[`Log`](crate::Log)`` and ``[`Log`]`` become `` `Log` ``.
fn without_links(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("[`") {
        let Some((name, after)) = after.split_once("`]") else { break };
        out.push_str(before);
        out.push_str(&format!("`{name}`"));
        rest = match after.strip_prefix('(').and_then(|link| link.split_once(')')) {
            Some((_, after)) => after,
            None => after,
        };
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_of_the_documentation_is_its_name_alone() {
        let text = "More rows for a [`Log`](crate::Log), see [`SetState`].";
        assert_eq!(without_links(text), "More rows for a `Log`, see `SetState`.");
        assert_eq!(without_links("a list [`"), "a list [`");
    }
}
