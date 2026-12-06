//! A tiny JSON schema checker for the request bodies of the write operations of `multica.yaml`.
//! Errors name the field and the problem, never the value sent.

use serde_json::Value;

use crate::ids::{escape, is_uuid};

/// What a JSON value must look like.
pub(crate) enum Schema {
    /// A string with this many characters (inclusive bounds).
    Str(usize, usize),
    /// A lowercase UUID.
    Uuid,
    /// One of these strings.
    OneOf(&'static [&'static str]),
    /// Exactly this string.
    Is(&'static str),
    /// Exactly this integer.
    IsInt(i64),
    /// A string accepted by this check.
    Matches(fn(&str) -> bool),
    /// An array with at least `min` items, each following `items`.
    List { items: &'static Schema, min: usize },
    /// An object.
    Object(&'static ObjectSchema),
}

/// The shape of a JSON object.
pub(crate) struct ObjectSchema {
    /// Fields that must be present.
    pub(crate) required: &'static [&'static str],
    /// Known fields and what each must look like.
    pub(crate) fields: &'static [(&'static str, Schema)],
    /// Whether a field that is not listed is an error.
    pub(crate) closed: bool,
    /// The least number of fields.
    pub(crate) min_props: usize,
}

/// Checks `value` against `schema`; the error starts with `path`.
pub(crate) fn validate(value: &Value, schema: &Schema, path: &str) -> Result<(), String> {
    let bad = |what: &str| Err(format!("{path}: {what}"));
    match schema {
        Schema::Str(min, max) => match value.as_str() {
            Some(text) if (*min..=*max).contains(&text.chars().count()) => Ok(()),
            Some(_) => bad("wrong length"),
            None => bad("not a string"),
        },
        Schema::Uuid => match value.as_str() {
            Some(text) if is_uuid(text) => Ok(()),
            _ => bad("not a UUID"),
        },
        Schema::OneOf(allowed) => match value.as_str() {
            Some(text) if allowed.contains(&text) => Ok(()),
            _ => bad("not an allowed value"),
        },
        Schema::Is(want) => match value.as_str() {
            Some(text) if text == *want => Ok(()),
            _ => bad("not the required value"),
        },
        Schema::IsInt(want) => match value.as_i64() {
            Some(number) if number == *want => Ok(()),
            _ => bad("not the required number"),
        },
        Schema::Matches(check) => match value.as_str() {
            Some(text) if check(text) => Ok(()),
            _ => bad("not in the expected format"),
        },
        Schema::List { items, min } => {
            let Some(list) = value.as_array() else {
                return bad("not an array");
            };
            if list.len() < *min {
                return bad("too few items");
            }
            list.iter()
                .enumerate()
                .try_for_each(|(at, item)| validate(item, items, &format!("{path}[{at}]")))
        }
        Schema::Object(shape) => validate_object(value, shape, path),
    }
}

fn validate_object(value: &Value, shape: &ObjectSchema, path: &str) -> Result<(), String> {
    let Some(object) = value.as_object() else {
        return Err(format!("{path}: not an object"));
    };
    if let Some(key) = shape
        .required
        .iter()
        .find(|key| !object.contains_key(**key))
    {
        return Err(format!("{path}.{key}: missing"));
    }
    if object.len() < shape.min_props {
        return Err(format!("{path}: needs at least {} field", shape.min_props));
    }
    for (key, item) in object {
        match shape.fields.iter().find(|(name, _)| name == key) {
            Some((_, schema)) => validate(item, schema, &format!("{path}.{key}"))?,
            None if shape.closed => {
                return Err(format!("{path}.{}: unknown field", escape(key.as_bytes())));
            }
            None => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    static SHAPE: ObjectSchema = ObjectSchema {
        required: &["name"],
        fields: &[
            ("name", Schema::Str(1, 3)),
            ("kind", Schema::OneOf(&["a", "b"])),
            ("one", Schema::IsInt(1)),
            ("tag", Schema::Is("x")),
            ("id", Schema::Uuid),
            ("key", Schema::Matches(|text| text.starts_with('k'))),
            (
                "list",
                Schema::List {
                    items: &Schema::Str(0, 9),
                    min: 1,
                },
            ),
        ],
        closed: true,
        min_props: 1,
    };

    fn check(value: &Value) -> Result<(), String> {
        validate(value, &Schema::Object(&SHAPE), "body")
    }

    #[test]
    fn a_valid_object_passes() {
        let id = "00000000-0000-4000-8000-0000000000a1";
        let ok = json!({"name": "ab", "kind": "a", "one": 1, "tag": "x", "id": id, "key": "k1", "list": ["z"]});
        assert_eq!(check(&ok), Ok(()));
    }

    #[test]
    fn every_kind_of_problem_names_the_field() {
        let cases = [
            (json!([]), "body: not an object"),
            (json!({}), "body.name: missing"),
            (json!({"name": 1}), "body.name: not a string"),
            (json!({"name": "abcd"}), "body.name: wrong length"),
            (
                json!({"name": "a", "kind": "c"}),
                "body.kind: not an allowed value",
            ),
            (
                json!({"name": "a", "one": 2}),
                "body.one: not the required number",
            ),
            (
                json!({"name": "a", "tag": "y"}),
                "body.tag: not the required value",
            ),
            (json!({"name": "a", "id": "x"}), "body.id: not a UUID"),
            (
                json!({"name": "a", "key": "z"}),
                "body.key: not in the expected format",
            ),
            (json!({"name": "a", "list": "z"}), "body.list: not an array"),
            (json!({"name": "a", "list": []}), "body.list: too few items"),
            (
                json!({"name": "a", "list": [1]}),
                "body.list[0]: not a string",
            ),
            (
                json!({"name": "a", "x\ny": 1}),
                "body.x\\x0ay: unknown field",
            ),
        ];
        for (value, message) in cases {
            assert_eq!(check(&value), Err(message.to_owned()), "{value}");
        }
    }

    #[test]
    fn too_few_fields_are_refused() {
        static EMPTY_OK: ObjectSchema = ObjectSchema {
            required: &[],
            fields: &[],
            closed: false,
            min_props: 1,
        };
        let result = validate(&json!({}), &Schema::Object(&EMPTY_OK), "body");
        assert_eq!(result, Err("body: needs at least 1 field".to_owned()));
        assert_eq!(
            validate(&json!({"any": 1}), &Schema::Object(&EMPTY_OK), "b"),
            Ok(())
        );
    }
}
