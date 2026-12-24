//! The `--fields` option: `name:string,price:f64,notes:string?`.

use std::str::FromStr;

use anyhow::{Result, bail};

use crate::utils::KEYWORDS;

/// Accepted types, and the Rust type each one becomes.
const TYPES: &[(&str, &str)] = &[
    ("string", "String"),
    ("bool", "bool"),
    ("i32", "i32"),
    ("i64", "i64"),
    ("u32", "u32"),
    ("f64", "f64"),
];

/// A model field of a generated feature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    name: String,
    rust_type: &'static str,
    optional: bool,
}

impl FromStr for Field {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self> {
        let Some((name, kind)) = s.trim().split_once(':') else {
            bail!("write fields as name:type, for example price:f64");
        };
        let snake_case = name.starts_with(|c: char| c.is_ascii_lowercase())
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
        if !snake_case {
            bail!("invalid field name '{name}': use snake_case, for example unit_price");
        }
        if KEYWORDS.contains(&name) {
            bail!("invalid field name '{name}': it is a Rust keyword");
        }
        if name == "id" {
            bail!("every feature already has an id");
        }

        let (kind, optional) = match kind.strip_suffix('?') {
            Some(kind) => (kind, true),
            None => (kind, false),
        };
        let Some((_, rust_type)) = TYPES.iter().find(|(name, _)| *name == kind) else {
            let known: Vec<_> = TYPES.iter().map(|(name, _)| *name).collect();
            bail!(
                "unknown type '{kind}': use {}, with '?' at the end if optional",
                known.join(", ")
            );
        };
        Ok(Self {
            name: name.to_string(),
            rust_type,
            optional,
        })
    }
}

/// The field-dependent parts of the feature templates.
pub struct FieldCode {
    pub model: String,
    pub create: String,
    pub update: String,
    pub construct: String,
    pub assign: String,
}

impl FieldCode {
    /// Uses `name:string` as an example if there are no fields.
    pub fn new(fields: &[Field]) -> Result<Self> {
        for (i, field) in fields.iter().enumerate() {
            if fields[..i].iter().any(|other| other.name == field.name) {
                bail!("field '{}' is given twice", field.name);
            }
        }
        let example = ["name:string".parse()?];
        let fields = if fields.is_empty() { &example } else { fields };

        let join = |line: fn(&Field) -> String| fields.iter().map(line).collect::<String>();
        Ok(Self {
            model: join(|f| format!("    pub {}: {},\n", f.name, f.full_type())),
            create: join(|f| format!("{}    pub {}: {},\n", f.rules(), f.name, f.full_type())),
            update: join(Field::update_line),
            construct: join(|f| format!("        {0}: data.{0},\n", f.name)),
            assign: join(|f| {
                format!(
                    "    if let Some(value) = data.{0} {{\n        item.{0} = value;\n    }}\n",
                    f.name
                )
            }),
        })
    }
}

impl Field {
    fn full_type(&self) -> String {
        if self.optional {
            format!("Option<{}>", self.rust_type)
        } else {
            self.rust_type.to_string()
        }
    }

    /// Required text must not be empty.
    fn rules(&self) -> &'static str {
        if self.rust_type == "String" && !self.optional {
            "    #[validate(length(min = 1))]\n"
        } else {
            ""
        }
    }

    fn update_line(&self) -> String {
        // The outer `Option` is "was it sent", the inner one is the value.
        let nullable = if self.optional {
            "    #[serde(default, deserialize_with = \"cargo_smith::nullable\")]\n"
        } else {
            ""
        };
        format!(
            "{}{nullable}    pub {}: Option<{}>,\n",
            self.rules(),
            self.name,
            self.full_type()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_types_and_optional_fields() {
        let field: Field = "unit_price:f64?".parse().unwrap();
        assert_eq!(field.full_type(), "Option<f64>");
        assert_eq!("n:string".parse::<Field>().unwrap().full_type(), "String");
    }

    #[test]
    fn rejects_bad_fields() {
        for field in [
            "name",
            "name:text",
            "name:",
            ":string",
            "Name:string",
            "a-b:bool",
            "1a:bool",
            "type:string",
            "id:string",
            "_id:string",
            "a b:bool",
            "a:string??",
        ] {
            assert!(field.parse::<Field>().is_err(), "{field:?}");
        }
        let twice = ["a:bool".parse().unwrap(), "a:i32".parse().unwrap()];
        assert!(FieldCode::new(&twice).is_err());
    }
}
